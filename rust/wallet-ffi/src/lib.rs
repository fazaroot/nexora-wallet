//! Bridge NEXORA Wallet: sesi wallet di memori Rust + JSON command
//! untuk Capacitor plugin (JNI) dan C ABI.
//!
//! Aturan keras:
//! - Password/mnemonic tidak pernah di-log, tidak masuk pesan error.
//! - Mnemonic plaintext hanya dikembalikan sekali saat create_wallet.
//! - Signing hanya setelah password re-auth (send/swap), lokal.
//! - Seed sesi di-zeroize saat lock.

mod backup_wc;
mod chain_tokens;
mod features;
mod gasless;
mod mcp_exec;
mod net;
mod ops;

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use wallet_core::{AddressEntry, WalletError, WalletResult};
use wallet_storage::Storage;
use zeroize::Zeroizing;

struct Session {
    seed: Zeroizing<[u8; 64]>,
    wallet_id: i64,
}

pub struct App {
    pub storage: Storage,
    session: Mutex<Option<Session>>,
}

impl App {
    pub fn open(data_dir: &Path) -> WalletResult<Self> {
        std::fs::create_dir_all(data_dir)
            .map_err(|e| WalletError::Storage(format!("gagal membuat folder data: {e}")))?;
        let db_path: PathBuf = data_dir.join("nexora-wallet.db");
        Ok(App {
            storage: Storage::open(&db_path)?,
            session: Mutex::new(None),
        })
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        App {
            storage: Storage::open_in_memory().unwrap(),
            session: Mutex::new(None),
        }
    }

    pub fn is_unlocked(&self) -> bool {
        self.session.lock().unwrap().is_some()
    }

    fn set_session(&self, seed: Zeroizing<[u8; 64]>, wallet_id: i64) {
        *self.session.lock().unwrap() = Some(Session { seed, wallet_id });
    }

    pub fn lock(&self) {
        let mut guard = self.session.lock().unwrap();
        if let Some(mut session) = guard.take() {
            // Zeroizing menimpa saat drop; timpa eksplisit juga.
            session.seed.iter_mut().for_each(|b| *b = 0);
        }
    }

    /// Salinan seed sesi (untuk derivasi alamat/balance).
    pub fn session_seed(&self) -> WalletResult<Zeroizing<[u8; 64]>> {
        let guard = self.session.lock().unwrap();
        match &*guard {
            Some(session) => Ok(Zeroizing::new(*session.seed)),
            None => Err(WalletError::Locked),
        }
    }

    /// Id wallet sesi yang sedang terbuka.
    pub fn session_wallet_id(&self) -> WalletResult<i64> {
        let guard = self.session.lock().unwrap();
        match &*guard {
            Some(session) => Ok(session.wallet_id),
            None => Err(WalletError::Locked),
        }
    }

    /// Id wallet aktif terakhir (persisten, untuk unlock tanpa id dan
    /// polling alamat publik). None bila belum ada wallet.
    pub fn active_wallet_id(&self) -> WalletResult<Option<i64>> {
        self.storage.active_wallet_id()
    }

    /// Dekripsi wallet tertentu dengan password-nya; kembalikan seed.
    /// Password salah -> WrongPassword, sesi tidak berubah.
    pub fn seed_for_wallet(
        &self,
        wallet_id: i64,
        password: &str,
    ) -> WalletResult<Zeroizing<[u8; 64]>> {
        let blob = self
            .storage
            .wallet_blob(wallet_id)?
            .ok_or_else(|| WalletError::NotFound(format!("wallet id {wallet_id}")))?;
        let mnemonic = wallet_crypto::decrypt_vault(&blob, password)?;
        wallet_crypto::mnemonic_to_seed(&mnemonic)
    }

    /// Seed dari password re-auth: dekripsi wallet sesi dan pastikan
    /// cocok dengan sesi. Dipakai sebelum signing apa pun.
    pub fn seed_from_password(&self, password: &str) -> WalletResult<Zeroizing<[u8; 64]>> {
        let wallet_id = self.session_wallet_id()?;
        let seed = self.seed_for_wallet(wallet_id, password)?;
        let session = self.session_seed()?;
        if *seed != *session {
            return Err(WalletError::WrongPassword);
        }
        Ok(seed)
    }

    /// Daftar wallet untuk kontrak JSON: [{id,name,active,created_at}].
    pub fn wallets_json(&self) -> WalletResult<Value> {
        let active = self.storage.active_wallet_id()?;
        let wallets: Vec<Value> = self
            .storage
            .list_wallets()?
            .into_iter()
            .map(|w| {
                json!({
                    "id": w.id,
                    "name": w.name,
                    "active": Some(w.id) == active,
                    "created_at": w.created_at,
                })
            })
            .collect();
        Ok(json!(wallets))
    }

    /// Cache alamat publik (tanpa secret) wallet ini untuk polling
    /// notifikasi tanpa unlock.
    pub fn cache_public_addresses(
        &self,
        wallet_id: i64,
        addresses: &[AddressEntry],
    ) -> WalletResult<()> {
        let rows: Vec<(String, String, String)> = addresses
            .iter()
            .map(|a| (a.network_id.clone(), a.symbol.clone(), a.address.clone()))
            .collect();
        self.storage.replace_public_addresses(wallet_id, &rows)
    }

    /// Buka sesi untuk wallet yang seed-nya sudah terverifikasi:
    /// jadikan aktif, cache alamat publik, kembalikan alamat.
    fn open_session(
        &self,
        wallet_id: i64,
        seed: Zeroizing<[u8; 64]>,
    ) -> WalletResult<Vec<AddressEntry>> {
        let addresses = self.addresses_for_seed(&seed)?;
        self.storage.set_active_wallet(wallet_id, &net::now_iso())?;
        self.cache_public_addresses(wallet_id, &addresses)?;
        self.set_session(seed, wallet_id);
        Ok(addresses)
    }

    /// Custom token wallet sesi.
    pub fn session_custom_tokens(
        &self,
    ) -> WalletResult<Vec<wallet_token_manager::CustomToken>> {
        self.storage.list_custom_tokens(self.session_wallet_id()?)
    }

    /// Catat riwayat transaksi untuk wallet sesi.
    pub fn record_transaction(
        &self,
        network: &str,
        tx_hash: &str,
        direction: &str,
        amount: String,
        fee: String,
    ) -> WalletResult<()> {
        self.record_transaction_detailed(
            network, tx_hash, direction, amount, fee, "", "", "", "", None,
        )
    }

    /// Seperti record_transaction, dengan detail pengirim/penerima +
    /// jumlah raw untuk filter dust/spam riwayat.
    #[allow(clippy::too_many_arguments)]
    pub fn record_transaction_detailed(
        &self,
        network: &str,
        tx_hash: &str,
        direction: &str,
        amount: String,
        fee: String,
        from_address: &str,
        to_address: &str,
        amount_raw: &str,
        asset_symbol: &str,
        asset_decimals: Option<u8>,
    ) -> WalletResult<()> {
        self.storage.upsert_transaction(&wallet_storage::TransactionRecord {
            id: 0,
            wallet_id: Some(self.session_wallet_id()?),
            network: network.to_string(),
            tx_hash: tx_hash.to_string(),
            direction: direction.to_string(),
            amount,
            fee,
            status: "pending".to_string(),
            created_at: net::now_iso(),
            from_address: from_address.to_string(),
            to_address: to_address.to_string(),
            amount_raw: amount_raw.to_string(),
            asset_symbol: asset_symbol.to_string(),
            asset_decimals,
        })
    }

    /// API key TronGrid lokal pengguna (kosong bila belum diatur).
    /// Hanya dikirim sebagai header ke base TRON terkonfigurasi /
    /// api.trongrid.io (lihat net::tron_*), tidak pernah di-log, dan
    /// TIDAK ikut backup (lihat backup_wc::BACKUP_EXCLUDED_SETTING_KEYS).
    pub fn trongrid_api_key(&self) -> String {
        self.storage
            .get_setting("trongrid_api_key")
            .ok()
            .flatten()
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    /// API key Pimlico lokal pengguna (kosong bila belum diatur).
    /// Hanya dikirim ke api.pimlico.io, tidak pernah di-log,
    /// tidak ditampilkan lagi, dan TIDAK ikut backup.
    pub fn pimlico_api_key(&self) -> String {
        self.storage
            .get_setting("pimlico_api_key")
            .ok()
            .flatten()
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    fn tron_api_key_option(&self) -> Option<String> {
        let key = self.trongrid_api_key();
        if key.is_empty() { None } else { Some(key) }
    }

    /// GET TronGrid dengan header API key + retry 429/5xx.
    pub fn tron_get_json(&self, path: &str) -> WalletResult<Value> {
        let bases = self.rpc_urls("tron")?;
        let key = self.tron_api_key_option();
        net::tron_get_json_path_urls(&bases, path, key.as_deref())
    }

    /// POST TronGrid dengan header API key + retry 429/5xx.
    pub fn tron_post_json(&self, path: &str, body: &Value) -> WalletResult<Value> {
        let bases = self.rpc_urls("tron")?;
        let key = self.tron_api_key_option();
        net::tron_post_json_path_urls(&bases, path, body, key.as_deref())
    }

    /// Broadcast TronGrid: header API key + retry hanya 429.
    pub fn tron_broadcast_json(&self, path: &str, body: &Value) -> WalletResult<Value> {
        let bases = self.rpc_urls("tron")?;
        let key = self.tron_api_key_option();
        net::tron_broadcast_json_path_urls(&bases, path, body, key.as_deref())
    }

    /// Aktivitas tidak biasa terakhir (saldo keluar besar tanpa tx
    /// lokal), atau Null bila tidak ada. Untuk banner UI.
    pub fn unusual_activity_json(&self) -> Value {
        self.storage
            .get_setting("unusual_activity")
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .unwrap_or(Value::Null)
    }

    /// Amati saldo satu aset (dari get_portfolio / polling notifikasi).
    /// Bila saldo keluar besar tanpa transaksi lokal keluar baru-baru
    /// ini di jaringan yang sama, catat unusual_activity untuk banner
    /// UI dan kembalikan catatannya. Observasi pertama / data tidak
    /// cukup tidak pernah mengarang peringatan.
    pub fn observe_balance(
        &self,
        wallet_id: i64,
        network_id: &str,
        symbol: &str,
        decimals: u8,
        balance_raw: &str,
        contract: Option<&str>,
    ) -> WalletResult<Option<Value>> {
        let balance_raw = balance_raw.trim();
        if balance_raw.is_empty() || !balance_raw.chars().all(|c| c.is_ascii_digit()) {
            return Ok(None);
        }
        let watch_key = format!("balance_watch_{wallet_id}");
        let mut watch: serde_json::Map<String, Value> = self
            .storage
            .get_setting(&watch_key)?
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default();
        let asset_key = format!(
            "{network_id}:{symbol}:{}",
            contract.unwrap_or_default().to_lowercase()
        );
        let now = net::now_unix();
        let previous = watch.get(&asset_key).cloned();
        let mut recorded: Option<Value> = None;
        if let Some(previous) = previous {
            let previous_raw = previous
                .get("balance_raw")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let previous_at = previous.get("at_unix").and_then(|v| v.as_u64());
            let age = previous_at.map(|at| now.saturating_sub(at));
            // Transaksi lokal keluar/swap/revoke di jaringan sama,
            // dari 2 jam sebelum observasi sebelumnya sampai sekarang,
            // menjelaskan penurunan saldo (kirim dari aplikasi sendiri).
            let window_start = previous_at.map(|at| at.saturating_sub(2 * 3600));
            let has_recent_local = self
                .storage
                .list_transactions(wallet_id, 100)
                .map(|txs| {
                    txs.iter().any(|tx| {
                        tx.network == network_id
                            && matches!(tx.direction.as_str(), "out" | "swap" | "revoke")
                            && match (window_start, net::unix_from_iso(&tx.created_at)) {
                                (Some(start), Some(created)) => {
                                    created >= start && created <= now + 300
                                }
                                _ => false,
                            }
                    })
                })
                .unwrap_or(false);
            if let Some(outflow) = wallet_security::activity::detect_unusual_outflow(
                symbol,
                decimals,
                previous_raw,
                balance_raw,
                age,
                has_recent_local,
            ) {
                let record = json!({
                    "wallet_id": wallet_id,
                    "network": network_id,
                    "symbol": symbol,
                    "delta": format!(
                        "-{}",
                        wallet_core::format_units(&outflow.delta_raw, decimals)
                    ),
                    "delta_display": format!(
                        "-{} {symbol}",
                        wallet_core::format_units(&outflow.delta_raw, decimals)
                    ),
                    "delta_raw": outflow.delta_raw,
                    "delta_percent": outflow.delta_percent,
                    "previous_balance_display": format!(
                        "{} {symbol}",
                        wallet_core::format_units(previous_raw, decimals)
                    ),
                    "current_balance_display": format!(
                        "{} {symbol}",
                        wallet_core::format_units(balance_raw, decimals)
                    ),
                    "at": net::now_iso(),
                });
                let _ = self
                    .storage
                    .set_setting("unusual_activity", &record.to_string());
                recorded = Some(record);
            }
        }
        watch.insert(
            asset_key,
            json!({
                "balance_raw": balance_raw,
                "at_unix": now,
                "at": net::now_iso(),
            }),
        );
        let _ = self
            .storage
            .set_setting(&watch_key, &Value::Object(watch).to_string());
        Ok(recorded)
    }

    pub fn testnets_enabled(&self) -> bool {
        self.storage
            .get_setting("testnets_enabled")
            .ok()
            .flatten()
            .map(|v| v == "1")
            .unwrap_or(false)
    }

    /// URL RPC/API utama efektif (setting pengguna > default).
    /// Setting yang persis sama dengan default lama v1.0.0 yang sudah
    /// mati dimigrasikan otomatis ke default baru dan disimpan, supaya
    /// install-over langsung sembuh tanpa utak-atik Pengaturan.
    pub fn rpc_url(&self, network_id: &str) -> WalletResult<String> {
        if let Some(custom) = self.storage.get_setting(&format!("rpc_{network_id}"))? {
            let custom = custom.trim();
            if !custom.is_empty() {
                if let Some(migrated) =
                    wallet_networks::migrated_rpc_url(network_id, custom)
                {
                    let _ = self
                        .storage
                        .set_setting(&format!("rpc_{network_id}"), migrated);
                    return Ok(migrated.to_string());
                }
                return Ok(custom.to_string());
            }
        }
        if let Some(base) = wallet_networks::utxo_api_base(network_id) {
            return Ok(base.to_string());
        }
        wallet_networks::network_by_id(network_id)
            .and_then(|n| n.default_rpc_url)
            .map(|s| s.to_string())
            .ok_or_else(|| {
                WalletError::InvalidInput(format!("tidak ada RPC default untuk {network_id}"))
            })
    }

    /// Daftar RPC untuk dicoba berurutan: utama (custom pengguna bila
    /// ada) lalu cadangan publik. Custom tetap dihormati sebagai utama.
    pub fn rpc_urls(&self, network_id: &str) -> WalletResult<Vec<String>> {
        let primary = self.rpc_url(network_id)?;
        let mut urls = vec![primary];
        for fallback in wallet_networks::fallback_rpc_urls(network_id) {
            if !urls.iter().any(|u| u == fallback) {
                urls.push(fallback.to_string());
            }
        }
        Ok(urls)
    }

    pub fn addresses_for_seed(&self, seed: &[u8; 64]) -> WalletResult<Vec<AddressEntry>> {
        let evm = wallet_evm::address_from_seed(seed)?;
        let mut out = vec![
            AddressEntry {
                network_id: "bitcoin".into(),
                network_name: "Bitcoin".into(),
                symbol: "BTC".into(),
                address: wallet_bitcoin::address_from_seed(seed)?,
                derivation_path: wallet_bitcoin::DERIVATION_PATH.into(),
            },
            AddressEntry {
                network_id: "litecoin".into(),
                network_name: "Litecoin".into(),
                symbol: "LTC".into(),
                address: wallet_litecoin::address_from_seed(seed)?,
                derivation_path: wallet_litecoin::DERIVATION_PATH.into(),
            },
            AddressEntry {
                network_id: "ethereum".into(),
                network_name: "Ethereum".into(),
                symbol: "ETH".into(),
                address: evm.clone(),
                derivation_path: wallet_evm::DERIVATION_PATH.into(),
            },
            AddressEntry {
                network_id: "bnb".into(),
                network_name: "BNB Smart Chain".into(),
                symbol: "BNB".into(),
                address: evm.clone(),
                derivation_path: wallet_evm::DERIVATION_PATH.into(),
            },
            AddressEntry {
                network_id: "polygon".into(),
                network_name: "Polygon".into(),
                symbol: "POL".into(),
                address: evm.clone(),
                derivation_path: wallet_evm::DERIVATION_PATH.into(),
            },
            AddressEntry {
                network_id: "solana".into(),
                network_name: "Solana".into(),
                symbol: "SOL".into(),
                address: wallet_solana::address_from_seed(seed)?,
                derivation_path: wallet_solana::DERIVATION_PATH.into(),
            },
            AddressEntry {
                network_id: "tron".into(),
                network_name: "TRON".into(),
                symbol: "TRX".into(),
                address: wallet_tron::address_from_seed(seed)?,
                derivation_path: wallet_tron::DERIVATION_PATH.into(),
            },
        ];
        if self.testnets_enabled() {
            out.push(AddressEntry {
                network_id: "sepolia".into(),
                network_name: "Sepolia Testnet".into(),
                symbol: "ETH".into(),
                address: evm.clone(),
                derivation_path: wallet_evm::DERIVATION_PATH.into(),
            });
            out.push(AddressEntry {
                network_id: "bsc-testnet".into(),
                network_name: "BSC Testnet".into(),
                symbol: "BNB".into(),
                address: evm,
                derivation_path: wallet_evm::DERIVATION_PATH.into(),
            });
        }
        Ok(out)
    }

    pub fn address_for_network(&self, seed: &[u8; 64], network_id: &str) -> WalletResult<String> {
        // Alamat EVM sama untuk semua jaringan EVM termasuk testnet,
        // walau testnet sedang tidak ditampilkan.
        if wallet_networks::is_evm_network(network_id) {
            return wallet_evm::address_from_seed(seed);
        }
        self.addresses_for_seed(seed)?
            .into_iter()
            .find(|a| a.network_id == network_id)
            .map(|a| a.address)
            .ok_or_else(|| WalletError::InvalidInput(format!("jaringan '{network_id}' tidak dikenal")))
    }

    fn status_json(&self) -> WalletResult<Value> {
        let active_id = self.storage.active_wallet_id()?;
        let active_name = match active_id {
            Some(id) => self
                .storage
                .wallet_by_id(id)?
                .map(|w| json!(w.name))
                .unwrap_or(Value::Null),
            None => Value::Null,
        };
        Ok(json!({
            "vault_exists": self.storage.vault_exists()?,
            "locked": !self.is_unlocked(),
            "relay_url": self.storage.relay_url()?,
            "auto_lock_minutes": self.storage.auto_lock_minutes()?,
            "testnets_enabled": self.testnets_enabled(),
            "version": wallet_core::APP_VERSION,
            "wallets": self.wallets_json()?,
            "active_wallet_id": active_id,
            "active_wallet_name": active_name,
            "unusual_activity": self.unusual_activity_json(),
        }))
    }

    pub fn bool_setting(&self, key: &str, default: bool) -> bool {
        self.storage
            .get_setting(key)
            .ok()
            .flatten()
            .map(|v| v == "1")
            .unwrap_or(default)
    }

    /// Data checklist Pusat Keamanan dari backend. Jumlah sesi
    /// WalletConnect tidak di Rust (frontend yang memegang sesi WC);
    /// biometrik aktif adalah flag yang disinkronkan frontend dari
    /// status native (null = belum pernah disinkronkan, tanya native).
    fn security_json(&self) -> WalletResult<Value> {
        let wallet_id = self
            .session_wallet_id()
            .ok()
            .or_else(|| self.storage.active_wallet_id().ok().flatten());
        let approval_recorded_count = match wallet_id {
            Some(id) => self.storage.list_recorded_approvals(id)?.len(),
            None => 0,
        };
        let biometric_enabled = self
            .storage
            .get_setting("biometric_enabled")?
            .map(|v| v == "1");
        Ok(json!({
            "approval_count": approval_recorded_count,
            "approval_recorded_count": approval_recorded_count,
            "approval_known_router_count": wallet_networks::DEX_CONFIGS.len(),
            "auto_lock_minutes": self.storage.auto_lock_minutes()?,
            "biometric_enabled": biometric_enabled,
            "notifications_enabled": self.bool_setting("notifications_enabled", true),
            "background_service_enabled": self.bool_setting("background_service_enabled", false),
            "testnets_enabled": self.testnets_enabled(),
            "trongrid_api_key_configured": !self.trongrid_api_key().is_empty(),
            "pimlico_api_key_configured": !self.pimlico_api_key().is_empty(),
            "unusual_activity": self.unusual_activity_json(),
        }))
    }

    fn settings_json(&self) -> WalletResult<Value> {
        let mut rpc_urls = serde_json::Map::new();
        for network in wallet_networks::NETWORKS {
            rpc_urls.insert(
                network.id.to_string(),
                Value::String(self.rpc_url(network.id).unwrap_or_default()),
            );
        }
        let security = self.security_json()?;
        Ok(json!({
            "relay_url": self.storage.relay_url()?,
            "auto_lock_minutes": self.storage.auto_lock_minutes()?,
            "rpc_urls": rpc_urls,
            "testnets_enabled": self.testnets_enabled(),
            "notifications_enabled": self.bool_setting("notifications_enabled", true),
            "background_service_enabled": self.bool_setting("background_service_enabled", false),
            "wc_project_id": self.storage.get_setting("wc_project_id")?
                .unwrap_or_else(|| wallet_storage::DEFAULT_WC_PROJECT_ID.to_string()),
            // API key TronGrid lokal; kosong bila belum diatur.
            // Tidak ikut backup (lihat backup_wc).
            "trongrid_api_key": self.trongrid_api_key(),
            // API key Pimlico tidak pernah ditampilkan lagi; status saja.
            "pimlico_api_key_configured": !self.pimlico_api_key().is_empty(),
            "approval_count": security["approval_count"].clone(),
            "biometric_enabled": security["biometric_enabled"].clone(),
            "unusual_activity": self.unusual_activity_json(),
            "security": security,
        }))
    }

    /// Titik masuk JSON command. Payload: {"cmd": "...", ...}.
    pub fn handle_command(&self, payload: &Value) -> WalletResult<Value> {
        let cmd = payload
            .get("cmd")
            .and_then(|v| v.as_str())
            .ok_or_else(|| WalletError::InvalidInput("field cmd wajib ada".into()))?;
        match cmd {
            "status" => self.status_json(),
            "create_wallet" => self.cmd_create_wallet(payload),
            "import_wallet" => self.cmd_import_wallet(payload),
            "unlock" => self.cmd_unlock(payload),
            "lock" => {
                self.lock();
                Ok(json!({}))
            }
            "get_addresses" => {
                let seed = self.session_seed()?;
                Ok(json!({ "addresses": self.addresses_for_seed(&seed)? }))
            }
            "get_settings" => self.settings_json(),
            "set_relay_url" => {
                self.session_seed()?;
                let url = require_str(payload, "url")?;
                self.storage.set_relay_url(url)?;
                Ok(json!({ "relay_url": self.storage.relay_url()? }))
            }
            "set_auto_lock" => {
                self.session_seed()?;
                let minutes = payload
                    .get("minutes")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| WalletError::InvalidInput("minutes wajib angka".into()))?;
                self.storage.set_auto_lock_minutes(minutes as u32)?;
                Ok(json!({ "auto_lock_minutes": minutes }))
            }
            "set_rpc_url" => {
                self.session_seed()?;
                let network_id = require_str(payload, "network_id")?;
                let url = require_str(payload, "url")?;
                if wallet_networks::network_by_id(network_id).is_none() {
                    return Err(WalletError::InvalidInput(format!(
                        "jaringan '{network_id}' tidak dikenal"
                    )));
                }
                if !(url.starts_with("https://")
                    || url.starts_with("http://localhost")
                    || url.starts_with("http://127.0.0.1"))
                {
                    return Err(WalletError::InvalidInput(
                        "RPC URL harus https:// (http hanya localhost)".into(),
                    ));
                }
                self.storage
                    .set_setting(&format!("rpc_{network_id}"), url.trim())?;
                Ok(json!({}))
            }
            "set_testnets" => {
                self.session_seed()?;
                let enabled = payload
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .ok_or_else(|| WalletError::InvalidInput("enabled wajib boolean".into()))?;
                self.storage
                    .set_setting("testnets_enabled", if enabled { "1" } else { "0" })?;
                Ok(json!({ "testnets_enabled": enabled }))
            }
            "get_portfolio" => ops::get_portfolio(self),
            "send_preview" => ops::send_preview(self, payload),
            "send_execute" => ops::send_execute(self, payload),
            "get_history" => ops::get_history(self, false),
            "refresh_history" => ops::get_history(self, true),
            "add_custom_token" => ops::add_custom_token(self, payload),
            "list_custom_tokens" => {
                Ok(json!({ "tokens": self.session_custom_tokens()? }))
            }
            "remove_custom_token" => {
                let wallet_id = self.session_wallet_id()?;
                self.storage.remove_custom_token(wallet_id, require_id(payload)?)?;
                Ok(json!({}))
            }
            "toggle_favorite_token" => {
                let wallet_id = self.session_wallet_id()?;
                let token = self.storage.toggle_favorite_token(wallet_id, require_id(payload)?)?;
                Ok(json!({ "token": token }))
            }
            "validate_contract_address" => {
                let network = payload
                    .get("network")
                    .or_else(|| payload.get("network_id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let address = payload.get("address").and_then(|v| v.as_str()).unwrap_or("");
                match wallet_token_manager::validate_custom_token(network, address) {
                    Ok(checksummed) => Ok(json!({ "valid": true, "checksummed": checksummed })),
                    Err(e) => Ok(json!({ "valid": false, "error": e.to_string() })),
                }
            }
            "inspect_token" => ops::inspect_token(self, payload),
            "swap_quote" => ops::swap_quote(self, payload),
            "swap_execute" => ops::swap_execute(self, payload),
            "generate_mcp_token" => {
                self.session_seed()?;
                let label = payload
                    .get("label")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Muse")
                    .trim();
                if label.is_empty() || label.len() > 64 {
                    return Err(WalletError::InvalidInput("label token 1-64 karakter".into()));
                }
                let generated = wallet_mcp::generate_token();
                let scopes: Vec<String> = wallet_mcp::DEFAULT_SCOPES
                    .iter()
                    .map(|s| s.to_string())
                    .collect();
                let id = self.storage.insert_mcp_token(
                    label,
                    &generated.hash_hex,
                    &scopes,
                    &net::now_iso(),
                )?;
                // Plaintext hanya di respons ini, sekali.
                Ok(json!({ "id": id, "token": generated.plaintext.as_str(), "scopes": scopes }))
            }
            "list_mcp_tokens" => {
                self.session_seed()?;
                let tokens: Vec<Value> = self
                    .storage
                    .list_mcp_tokens()?
                    .into_iter()
                    .map(|t| {
                        json!({
                            "id": t.id, "label": t.label, "scopes": t.scopes,
                            "created_at": t.created_at, "revoked": t.revoked,
                        })
                    })
                    .collect();
                Ok(json!({ "tokens": tokens }))
            }
            "revoke_mcp_token" => {
                self.session_seed()?;
                self.storage.revoke_mcp_token(require_id(payload)?)?;
                Ok(json!({}))
            }
            "mcp_registration" => {
                // Untuk plugin Kotlin mendaftarkan hash ke relay.
                // Hash saja, bukan plaintext.
                let (hashes, revoked_hashes) = self.storage.mcp_hashes()?;
                Ok(json!({ "hashes": hashes, "revoked_hashes": revoked_hashes }))
            }
            "mcp_handle" => {
                let inner = payload
                    .get("payload")
                    .cloned()
                    .ok_or_else(|| WalletError::InvalidInput("payload MCP kosong".into()))?;
                let result = mcp_exec::handle_mcp(self, &inner);
                Ok(json!({ "result": result }))
            }
            "mcp_status" => {
                self.session_seed()?;
                let log: Vec<Value> = self
                    .storage
                    .list_mcp_log(50)?
                    .into_iter()
                    .map(|entry| {
                        json!({ "ts": entry.created_at, "tool": entry.tool, "status": entry.status })
                    })
                    .collect();
                Ok(json!({ "request_log": log }))
            }
            "list_drafts" => {
                let wallet_id = self.session_wallet_id()?;
                Ok(json!({ "drafts": self.storage.list_drafts(wallet_id)? }))
            }
            "dismiss_draft" => {
                let wallet_id = self.session_wallet_id()?;
                self.storage.dismiss_draft(wallet_id, require_id(payload)?)?;
                Ok(json!({}))
            }
            // ---- v1.1.0 ----
            "list_wallets" => Ok(json!({
                "wallets": self.wallets_json()?,
                "active_wallet_id": self.storage.active_wallet_id()?,
            })),
            "switch_wallet" => self.cmd_switch_wallet(payload),
            "rename_wallet" => self.cmd_rename_wallet(payload),
            "delete_wallet" => self.cmd_delete_wallet(payload),
            "public_addresses" => self.cmd_public_addresses(),
            "list_contacts" => features::list_contacts(self),
            "add_contact" => features::add_contact(self, payload),
            "update_contact" => features::update_contact(self, payload),
            "delete_contact" => features::delete_contact(self, payload),
            "check_recipient" => features::check_recipient(self, payload),
            "list_approvals" => features::list_approvals(self),
            "check_approval" => features::check_approval(self, payload),
            "revoke_preview" => features::revoke_preview(self, payload),
            "revoke_execute" => features::revoke_execute(self, payload),
            "price_history" => features::price_history(self, payload),
            "portfolio_history" => features::portfolio_history(self),
            "spl_tokens" => chain_tokens::spl_tokens(self),
            "spl_send_preview" => chain_tokens::spl_send_preview(self, payload),
            "spl_send_execute" => chain_tokens::spl_send_execute(self, payload),
            "trc20_tokens" => chain_tokens::trc20_tokens(self),
            "trc20_send_preview" => chain_tokens::trc20_send_preview(self, payload),
            "trc20_send_execute" => chain_tokens::trc20_send_execute(self, payload),
            "backup_export" => backup_wc::backup_export(self, payload),
            "backup_preview" => backup_wc::backup_preview(self, payload),
            "backup_import" => backup_wc::backup_import(self, payload),
            "wc_personal_sign" => backup_wc::wc_personal_sign(self, payload),
            "wc_sign_typed_data" => backup_wc::wc_sign_typed_data(self, payload),
            "wc_send_transaction" => backup_wc::wc_send_transaction(self, payload),
            "set_notifications" => self.cmd_set_bool_setting(payload, "notifications_enabled"),
            "set_background_service" => {
                self.cmd_set_bool_setting(payload, "background_service_enabled")
            }
            "set_wc_project_id" => self.cmd_set_wc_project_id(payload),
            // ---- v1.1.1 ----
            "set_trongrid_api_key" => self.cmd_set_trongrid_api_key(payload),
            // ---- v1.2.0 gasless Pimlico ----
            "set_pimlico_api_key" => self.cmd_set_pimlico_api_key(payload),
            "gasless_status" => gasless::gasless_status(self),
            "gasless_preview" => gasless::gasless_preview(self, payload),
            "gasless_execute" => gasless::gasless_execute(self, payload),
            "gasless_revoke_delegation" => gasless::gasless_revoke_delegation(self, payload),
            "analyze_signing" => backup_wc::analyze_signing(self, payload),
            "record_wc_approval" => backup_wc::record_wc_approval(self, payload),
            "observe_balance" => self.cmd_observe_balance(payload),
            "dismiss_unusual_activity" => {
                self.session_seed()?;
                self.storage.set_setting("unusual_activity", "")?;
                Ok(json!({ "unusual_activity": Value::Null }))
            }
            "set_biometric_enabled" => {
                self.cmd_set_bool_setting(payload, "biometric_enabled")
            }
            other => Err(WalletError::InvalidInput(format!(
                "command '{other}' tidak dikenal"
            ))),
        }
    }

    /// Nama wallet dari payload atau default "Wallet N" yang belum dipakai.
    fn wallet_name_from_payload(&self, payload: &Value) -> WalletResult<String> {
        if let Some(name) = payload.get("name").and_then(|v| v.as_str()) {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                return validate_wallet_name(trimmed);
            }
        }
        let existing = self.storage.list_wallets()?;
        let mut n = existing.len() + 1;
        loop {
            let candidate = format!("Wallet {n}");
            if !existing.iter().any(|w| w.name == candidate) {
                return Ok(candidate);
            }
            n += 1;
        }
    }

    fn cmd_create_wallet(&self, payload: &Value) -> WalletResult<Value> {
        // Multi-wallet: boleh membuat wallet tambahan walau sudah ada.
        let password = require_str(payload, "password")?;
        wallet_core::validate_password(password)?;
        let word_count = payload
            .get("word_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(12) as usize;
        let name = self.wallet_name_from_payload(payload)?;
        let mnemonic = wallet_crypto::generate_mnemonic(word_count)?;
        let blob = wallet_crypto::encrypt_vault(&mnemonic, password)?;
        let wallet_id = self.storage.insert_wallet(&name, &blob, &net::now_iso())?;
        let seed = wallet_crypto::mnemonic_to_seed(&mnemonic)?;
        let addresses = self.open_session(wallet_id, seed)?;
        // Mnemonic dikembalikan SEKALI untuk backup offline pengguna.
        Ok(json!({
            "mnemonic": mnemonic.as_str(),
            "addresses": addresses,
            "wallet_id": wallet_id,
            "wallets": self.wallets_json()?,
        }))
    }

    fn cmd_import_wallet(&self, payload: &Value) -> WalletResult<Value> {
        // Multi-wallet: impor tambahan diperbolehkan, wallet lama utuh.
        let password = require_str(payload, "password")?;
        wallet_core::validate_password(password)?;
        let mnemonic_input = require_str(payload, "mnemonic")?;
        let mnemonic = wallet_crypto::validate_mnemonic(mnemonic_input)?;
        let name = self.wallet_name_from_payload(payload)?;
        let blob = wallet_crypto::encrypt_vault(&mnemonic, password)?;
        let wallet_id = self.storage.insert_wallet(&name, &blob, &net::now_iso())?;
        let seed = wallet_crypto::mnemonic_to_seed(&mnemonic)?;
        let addresses = self.open_session(wallet_id, seed)?;
        Ok(json!({
            "addresses": addresses,
            "wallet_id": wallet_id,
            "wallets": self.wallets_json()?,
        }))
    }

    fn cmd_unlock(&self, payload: &Value) -> WalletResult<Value> {
        let password = require_str(payload, "password")?;
        // Tanpa wallet_id = wallet aktif terakhir (biometric unlock lama
        // memanggil persis bentuk ini).
        let wallet_id = match payload.get("wallet_id").and_then(|v| v.as_i64()) {
            Some(id) => id,
            None => self
                .storage
                .active_wallet_id()?
                .ok_or(WalletError::VaultNotFound)?,
        };
        let seed = self.seed_for_wallet(wallet_id, password)?;
        let addresses = self.open_session(wallet_id, seed)?;
        Ok(json!({
            "addresses": addresses,
            "wallet_id": wallet_id,
            "wallets": self.wallets_json()?,
        }))
    }

    fn cmd_switch_wallet(&self, payload: &Value) -> WalletResult<Value> {
        let wallet_id = payload
            .get("wallet_id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| WalletError::InvalidInput("field 'wallet_id' wajib angka".into()))?;
        let password = require_str(payload, "password")?;
        // Password wallet tujuan; sesi lama hanya berganti bila cocok.
        let seed = self.seed_for_wallet(wallet_id, password)?;
        let addresses = self.open_session(wallet_id, seed)?;
        Ok(json!({
            "addresses": addresses,
            "wallet_id": wallet_id,
            "wallets": self.wallets_json()?,
        }))
    }

    fn cmd_rename_wallet(&self, payload: &Value) -> WalletResult<Value> {
        self.session_seed()?; // wajib unlocked
        let id = require_id(payload)?;
        let name = validate_wallet_name(require_str(payload, "name")?.trim())?;
        self.storage.rename_wallet(id, &name)?;
        Ok(json!({ "wallets": self.wallets_json()? }))
    }

    fn cmd_delete_wallet(&self, payload: &Value) -> WalletResult<Value> {
        let id = require_id(payload)?;
        let password = require_str(payload, "password")?;
        // Password harus cocok dengan wallet yang dihapus.
        let _seed = self.seed_for_wallet(id, password)?;
        let was_active = self.storage.active_wallet_id()? == Some(id);
        let was_session = self.session_wallet_id().ok() == Some(id);
        self.storage.delete_wallet(id)?;
        if was_session {
            self.lock();
        }
        if was_active {
            // Aktif pindah ke wallet lain bila ada; sesi tetap terkunci
            // bila wallet sesi yang dihapus (wajib unlock wallet baru).
            match self.storage.list_wallets()?.first() {
                Some(next) => {
                    let next_id = next.id;
                    self.storage.set_active_wallet(next_id, &net::now_iso())?;
                }
                None => self.storage.clear_active_wallet()?,
            }
        }
        Ok(json!({
            "wallets": self.wallets_json()?,
            "active_wallet_id": self.storage.active_wallet_id()?,
        }))
    }

    fn cmd_public_addresses(&self) -> WalletResult<Value> {
        // TANPA unlock: hanya cache alamat publik wallet aktif.
        let Some(active_id) = self.storage.active_wallet_id()? else {
            return Ok(json!({ "wallet_name": Value::Null, "addresses": [] }));
        };
        let wallet = self.storage.wallet_by_id(active_id)?;
        let addresses: Vec<Value> = self
            .storage
            .list_public_addresses(active_id)?
            .into_iter()
            .map(|a| {
                json!({
                    "network_id": a.network_id,
                    "symbol": a.symbol,
                    "address": a.address,
                })
            })
            .collect();
        Ok(json!({
            "wallet_name": wallet.map(|w| w.name),
            "addresses": addresses,
        }))
    }

    fn cmd_set_trongrid_api_key(&self, payload: &Value) -> WalletResult<Value> {
        self.session_seed()?; // wajib unlocked
        let api_key = require_str(payload, "api_key")?.trim();
        if api_key.is_empty() {
            // Kosong = hapus API key.
            self.storage.set_setting("trongrid_api_key", "")?;
            return Ok(json!({ "trongrid_api_key": "", "configured": false }));
        }
        if api_key.len() < 8
            || api_key.len() > 256
            || !api_key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(WalletError::InvalidInput(
                "API key TronGrid tidak wajar: 8-256 karakter huruf/angka/-/_/. tanpa spasi"
                    .into(),
            ));
        }
        self.storage.set_setting("trongrid_api_key", api_key)?;
        Ok(json!({ "trongrid_api_key": api_key, "configured": true }))
    }

    fn cmd_set_pimlico_api_key(&self, payload: &Value) -> WalletResult<Value> {
        self.session_seed()?; // wajib unlocked
        let api_key = require_str(payload, "api_key")?.trim();
        if api_key.is_empty() {
            self.storage.set_setting("pimlico_api_key", "")?;
            return Ok(json!({ "configured": false }));
        }
        if api_key.len() < 8
            || api_key.len() > 256
            || !api_key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(WalletError::InvalidInput(
                "API key Pimlico tidak wajar: 8-256 karakter huruf/angka/-/_/. tanpa spasi"
                    .into(),
            ));
        }
        self.storage.set_setting("pimlico_api_key", api_key)?;
        // Key tidak pernah dikembalikan/ditampilkan lagi.
        Ok(json!({ "configured": true }))
    }

    /// Observasi saldo dari polling notifikasi/frontend. Tanpa unlock
    /// memakai wallet aktif (hanya alamat/saldo publik yang diamati).
    fn cmd_observe_balance(&self, payload: &Value) -> WalletResult<Value> {
        let network_id = payload
            .get("network_id")
            .or_else(|| payload.get("network"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| WalletError::InvalidInput("network_id wajib ada".into()))?;
        let network = wallet_networks::network_by_id(network_id).ok_or_else(|| {
            WalletError::InvalidInput(format!("jaringan '{network_id}' tidak dikenal"))
        })?;
        let symbol = payload
            .get("symbol")
            .and_then(|v| v.as_str())
            .unwrap_or(network.symbol);
        let decimals = payload
            .get("decimals")
            .and_then(|v| v.as_u64())
            .map(|d| d as u8)
            .unwrap_or_else(|| {
                wallet_networks::KNOWN_TOKENS
                    .iter()
                    .find(|t| t.network_id == network_id && t.symbol == symbol)
                    .map(|t| t.decimals)
                    .unwrap_or(network.decimals)
            });
        let balance_raw = payload
            .get("balance_raw")
            .and_then(|v| {
                v.as_str()
                    .map(|s| s.to_string())
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            })
            .ok_or_else(|| WalletError::InvalidInput("balance_raw wajib ada".into()))?;
        let contract = payload.get("contract_address").and_then(|v| v.as_str());
        let wallet_id = self
            .session_wallet_id()
            .ok()
            .or_else(|| self.storage.active_wallet_id().ok().flatten())
            .ok_or(WalletError::VaultNotFound)?;
        let recorded = self.observe_balance(
            wallet_id,
            network_id,
            symbol,
            decimals,
            &balance_raw,
            contract,
        )?;
        Ok(json!({
            "recorded": recorded.is_some(),
            "unusual_activity": recorded.unwrap_or_else(|| self.unusual_activity_json()),
        }))
    }

    fn cmd_set_bool_setting(&self, payload: &Value, key: &str) -> WalletResult<Value> {
        self.session_seed()?; // wajib unlocked
        let enabled = payload
            .get("enabled")
            .and_then(|v| v.as_bool())
            .ok_or_else(|| WalletError::InvalidInput("enabled wajib boolean".into()))?;
        self.storage.set_setting(key, if enabled { "1" } else { "0" })?;
        Ok(json!({ key: enabled }))
    }

    fn cmd_set_wc_project_id(&self, payload: &Value) -> WalletResult<Value> {
        self.session_seed()?; // wajib unlocked
        let project_id = require_str(payload, "project_id")?.trim();
        if project_id.len() > 128
            || !project_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(WalletError::InvalidInput(
                "project id WalletConnect hanya boleh huruf/angka/-/_ (maks 128)".into(),
            ));
        }
        self.storage.set_setting("wc_project_id", project_id)?;
        Ok(json!({ "wc_project_id": project_id }))
    }
}

pub fn require_str<'a>(payload: &'a Value, field: &str) -> WalletResult<&'a str> {
    payload
        .get(field)
        .and_then(|v| v.as_str())
        .ok_or_else(|| WalletError::InvalidInput(format!("field '{field}' wajib teks")))
}

pub fn require_id(payload: &Value) -> WalletResult<i64> {
    payload
        .get("id")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| WalletError::InvalidInput("field 'id' wajib angka".into()))
}

pub fn validate_wallet_name(name: &str) -> WalletResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 64 {
        return Err(WalletError::InvalidInput(
            "nama wallet wajib 1-64 karakter".into(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Bungkus hasil command jadi JSON reply bridge.
pub fn reply_json(result: WalletResult<Value>) -> String {
    match result {
        Ok(mut value) => {
            if let Some(obj) = value.as_object_mut() {
                obj.insert("ok".to_string(), Value::Bool(true));
            }
            value.to_string()
        }
        Err(e) => json!({ "ok": false, "error": e.to_string() }).to_string(),
    }
}

// ------------------------------------------------------------- global/JNI

static APP: OnceLock<App> = OnceLock::new();

pub fn init_app(data_dir: &str) -> String {
    if APP.get().is_some() {
        return reply_json(Ok(json!({})));
    }
    match App::open(Path::new(data_dir)) {
        Ok(app) => {
            let _ = APP.set(app);
            reply_json(Ok(json!({})))
        }
        Err(e) => reply_json(Err(e)),
    }
}

pub fn command_json(payload_text: &str) -> String {
    let Some(app) = APP.get() else {
        return reply_json(Err(WalletError::Storage(
            "native belum diinisialisasi".into(),
        )));
    };
    let payload: Value = match serde_json::from_str(payload_text) {
        Ok(v) => v,
        Err(_) => {
            return reply_json(Err(WalletError::InvalidInput(
                "payload bukan JSON valid".into(),
            )))
        }
    };
    reply_json(app.handle_command(&payload))
}

use jni::objects::{JClass, JString};
use jni::sys::jstring;
use jni::JNIEnv;

fn to_jstring(env: &mut JNIEnv, text: &str) -> jstring {
    env.new_string(text)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn from_jstring(env: &mut JNIEnv, text: &JString) -> String {
    env.get_string(text)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_com_fazax_nexora_wallet_WalletNative_nativeInit(
    mut env: JNIEnv,
    _class: JClass,
    data_dir: JString,
) -> jstring {
    let dir = from_jstring(&mut env, &data_dir);
    to_jstring(&mut env, &init_app(&dir))
}

#[no_mangle]
pub extern "system" fn Java_com_fazax_nexora_wallet_WalletNative_nativeCommand(
    mut env: JNIEnv,
    _class: JClass,
    payload: JString,
) -> jstring {
    let text = from_jstring(&mut env, &payload);
    to_jstring(&mut env, &command_json(&text))
}

/// C ABI sederhana: kembalikan string JSON yang harus dibebaskan
/// dengan `nexora_free_string`.
#[no_mangle]
pub extern "C" fn nexora_command(payload: *const std::os::raw::c_char) -> *mut std::os::raw::c_char {
    if payload.is_null() {
        return std::ptr::null_mut();
    }
    let text = unsafe { std::ffi::CStr::from_ptr(payload) }
        .to_string_lossy()
        .into_owned();
    match std::ffi::CString::new(command_json(&text)) {
        Ok(cstring) => cstring.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn nexora_free_string(ptr: *mut std::os::raw::c_char) {
    if !ptr.is_null() {
        unsafe {
            let _ = std::ffi::CString::from_raw(ptr);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_MNEMONIC: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn import_unlock_lock_flow() {
        let app = App::in_memory();
        let status = app.handle_command(&json!({"cmd": "status"})).unwrap();
        assert_eq!(status["vault_exists"], false);

        let imported = app
            .handle_command(&json!({
                "cmd": "import_wallet",
                "mnemonic": TEST_MNEMONIC,
                "password": "password-uji-123",
            }))
            .unwrap();
        let addresses = imported["addresses"].as_array().unwrap();
        assert_eq!(addresses.len(), 7);
        assert_eq!(addresses[0]["address"], "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu");
        assert_eq!(addresses[2]["address"], "0x9858EfFD232B4033E47d90003D41EC34EcaEda94");

        // Impor kedua = wallet tambahan (multi-wallet), yang pertama utuh.
        let second = app
            .handle_command(&json!({
                "cmd": "import_wallet",
                "mnemonic": TEST_MNEMONIC,
                "password": "password-kedua-456",
                "name": "Wallet Kedua",
            }))
            .unwrap();
        assert_eq!(second["wallets"].as_array().unwrap().len(), 2);
        let first_id = imported["wallet_id"].as_i64().unwrap();
        let second_id = second["wallet_id"].as_i64().unwrap();
        assert_ne!(first_id, second_id);
        // Kembali ke wallet pertama untuk sisa alur unlock di bawah.
        app.handle_command(&json!({
            "cmd": "switch_wallet", "wallet_id": first_id, "password": "password-uji-123",
        }))
        .unwrap();

        app.handle_command(&json!({"cmd": "lock"})).unwrap();
        assert!(app.handle_command(&json!({"cmd": "get_addresses"})).is_err());
        assert!(app
            .handle_command(&json!({"cmd": "unlock", "password": "salah-password"}))
            .is_err());
        let unlocked = app
            .handle_command(&json!({"cmd": "unlock", "password": "password-uji-123"}))
            .unwrap();
        assert_eq!(unlocked["addresses"].as_array().unwrap().len(), 7);
    }

    #[test]
    fn create_wallet_returns_mnemonic_and_allows_additional() {
        let app = App::in_memory();
        let created = app
            .handle_command(&json!({
                "cmd": "create_wallet", "password": "password-uji-123", "word_count": 12,
            }))
            .unwrap();
        assert_eq!(created["mnemonic"].as_str().unwrap().split_whitespace().count(), 12);
        assert_eq!(created["wallets"][0]["name"], "Wallet 1");
        assert_eq!(created["wallets"][0]["active"], true);
        // Wallet tambahan boleh dibuat; nama default berikutnya.
        let second = app
            .handle_command(&json!({
                "cmd": "create_wallet", "password": "password-uji-456", "word_count": 12,
            }))
            .unwrap();
        assert_eq!(second["wallets"].as_array().unwrap().len(), 2);
        assert_eq!(second["wallets"][1]["name"], "Wallet 2");
        assert_eq!(second["wallets"][1]["active"], true);
    }

    const TEST_MNEMONIC_2: &str =
        "legal winner thank year wave sausage worth useful legal winner thank yellow";

    #[test]
    fn multi_wallet_switch_rename_delete_and_active_unlock() {
        let app = App::in_memory();
        let first = app
            .handle_command(&json!({
                "cmd": "import_wallet", "mnemonic": TEST_MNEMONIC,
                "password": "password-pertama-1", "name": "Utama",
            }))
            .unwrap();
        let first_id = first["wallet_id"].as_i64().unwrap();
        let second = app
            .handle_command(&json!({
                "cmd": "import_wallet", "mnemonic": TEST_MNEMONIC_2,
                "password": "password-kedua-2", "name": "Cadangan",
            }))
            .unwrap();
        let second_id = second["wallet_id"].as_i64().unwrap();
        // Alamat kedua wallet berbeda.
        assert_ne!(
            first["addresses"][2]["address"], second["addresses"][2]["address"]
        );
        // Status memuat daftar + aktif.
        let status = app.handle_command(&json!({"cmd": "status"})).unwrap();
        assert_eq!(status["wallets"].as_array().unwrap().len(), 2);
        assert_eq!(status["active_wallet_id"], second_id);
        assert_eq!(status["active_wallet_name"], "Cadangan");

        // Switch dengan password salah ditolak, sesi tidak berubah.
        assert!(app
            .handle_command(&json!({
                "cmd": "switch_wallet", "wallet_id": first_id, "password": "password-kedua-2",
            }))
            .is_err());
        assert_eq!(app.session_wallet_id().unwrap(), second_id);
        // Switch benar.
        let switched = app
            .handle_command(&json!({
                "cmd": "switch_wallet", "wallet_id": first_id, "password": "password-pertama-1",
            }))
            .unwrap();
        assert_eq!(switched["addresses"][2]["address"], "0x9858EfFD232B4033E47d90003D41EC34EcaEda94");

        // Rename wajib unlocked.
        let renamed = app
            .handle_command(&json!({"cmd": "rename_wallet", "id": second_id, "name": "Tabungan"}))
            .unwrap();
        assert_eq!(renamed["wallets"][1]["name"], "Tabungan");
        app.handle_command(&json!({"cmd": "lock"})).unwrap();
        assert!(app
            .handle_command(&json!({"cmd": "rename_wallet", "id": second_id, "name": "X"}))
            .is_err());

        // Unlock tanpa wallet_id membuka wallet aktif terakhir (pertama),
        // seperti biometric unlock lama.
        let unlocked = app
            .handle_command(&json!({"cmd": "unlock", "password": "password-pertama-1"}))
            .unwrap();
        assert_eq!(unlocked["wallet_id"], first_id);
        // Password wallet lain tidak membuka wallet aktif.
        app.handle_command(&json!({"cmd": "lock"})).unwrap();
        assert!(app
            .handle_command(&json!({"cmd": "unlock", "password": "password-kedua-2"}))
            .is_err());
        // Unlock eksplisit ke wallet kedua.
        let unlocked2 = app
            .handle_command(&json!({
                "cmd": "unlock", "wallet_id": second_id, "password": "password-kedua-2",
            }))
            .unwrap();
        assert_eq!(unlocked2["wallet_id"], second_id);

        // Hapus dengan password salah ditolak.
        assert!(app
            .handle_command(&json!({
                "cmd": "delete_wallet", "id": second_id, "password": "password-pertama-1",
            }))
            .is_err());
        assert_eq!(
            app.handle_command(&json!({"cmd": "list_wallets"})).unwrap()["wallets"]
                .as_array().unwrap().len(),
            2
        );
        // Hapus wallet aktif/sesi: sesi terkunci, aktif pindah ke pertama.
        let deleted = app
            .handle_command(&json!({
                "cmd": "delete_wallet", "id": second_id, "password": "password-kedua-2",
            }))
            .unwrap();
        assert_eq!(deleted["wallets"].as_array().unwrap().len(), 1);
        assert_eq!(deleted["active_wallet_id"], first_id);
        assert!(!app.is_unlocked());
        // Wallet pertama masih bisa dibuka dengan password-nya.
        let again = app
            .handle_command(&json!({"cmd": "unlock", "password": "password-pertama-1"}))
            .unwrap();
        assert_eq!(again["wallet_id"], first_id);
    }

    #[test]
    fn public_addresses_and_new_settings() {
        let app = App::in_memory();
        // Belum ada wallet: kosong, bukan error.
        let empty = app.handle_command(&json!({"cmd": "public_addresses"})).unwrap();
        assert_eq!(empty["addresses"].as_array().unwrap().len(), 0);
        app.handle_command(&json!({
            "cmd": "import_wallet", "mnemonic": TEST_MNEMONIC,
            "password": "password-uji-123", "name": "Utama",
        }))
        .unwrap();
        app.handle_command(&json!({"cmd": "lock"})).unwrap();
        // Tanpa unlock tetap terbaca dari cache.
        let public = app.handle_command(&json!({"cmd": "public_addresses"})).unwrap();
        assert_eq!(public["wallet_name"], "Utama");
        let addresses = public["addresses"].as_array().unwrap();
        assert_eq!(addresses.len(), 7);
        assert!(addresses.iter().any(|a| {
            a["network_id"] == "bnb"
                && a["address"] == "0x9858EfFD232B4033E47d90003D41EC34EcaEda94"
        }));
        // Setting baru wajib unlocked.
        assert!(app
            .handle_command(&json!({"cmd": "set_notifications", "enabled": false}))
            .is_err());
        app.handle_command(&json!({"cmd": "unlock", "password": "password-uji-123"}))
            .unwrap();
        let settings = app.handle_command(&json!({"cmd": "get_settings"})).unwrap();
        assert_eq!(settings["notifications_enabled"], true);
        assert_eq!(settings["background_service_enabled"], false);
        assert_eq!(settings["wc_project_id"], "aca2201c867450561da0bef88fa3da49");
        app.handle_command(&json!({"cmd": "set_notifications", "enabled": false})).unwrap();
        app.handle_command(&json!({"cmd": "set_background_service", "enabled": true})).unwrap();
        app.handle_command(&json!({"cmd": "set_wc_project_id", "project_id": "abc123XYZ"})).unwrap();
        assert!(app
            .handle_command(&json!({"cmd": "set_wc_project_id", "project_id": "tidak valid!"}))
            .is_err());
        let settings = app.handle_command(&json!({"cmd": "get_settings"})).unwrap();
        assert_eq!(settings["notifications_enabled"], false);
        assert_eq!(settings["background_service_enabled"], true);
        assert_eq!(settings["wc_project_id"], "abc123XYZ");
    }

    #[test]
    fn migrated_v102_wallet_unlocks_without_wallet_id() {
        // Simulasikan install-over: folder data berisi DB skema lama
        // dengan vault asli terenkripsi password pengguna.
        let dir = std::env::temp_dir().join(format!(
            "nexora-ffi-migration-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let blob = wallet_crypto::encrypt_vault(TEST_MNEMONIC, "password-lama-123").unwrap();
        {
            let conn = rusqlite::Connection::open(dir.join("nexora-wallet.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE vault (id INTEGER PRIMARY KEY CHECK (id = 1), blob BLOB NOT NULL, created_at TEXT NOT NULL);
                 CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 INSERT INTO settings(key, value) VALUES ('relay_url', 'https://wallet.xcode.eu.org/mcp');",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO vault(id, blob, created_at) VALUES (1, ?1, '2026-12-28T10:00:00Z')",
                rusqlite::params![blob],
            )
            .unwrap();
        }
        let app = App::open(&dir).unwrap();
        let status = app.handle_command(&json!({"cmd": "status"})).unwrap();
        assert_eq!(status["vault_exists"], true);
        assert_eq!(status["wallets"][0]["name"], "Wallet Utama");
        assert_eq!(status["active_wallet_name"], "Wallet Utama");
        // Unlock bentuk lama (tanpa wallet_id, seperti biometric).
        let unlocked = app
            .handle_command(&json!({"cmd": "unlock", "password": "password-lama-123"}))
            .unwrap();
        assert_eq!(
            unlocked["addresses"][2]["address"],
            "0x9858EfFD232B4033E47d90003D41EC34EcaEda94"
        );
        // Alamat publik kini ter-cache untuk polling tanpa unlock.
        app.handle_command(&json!({"cmd": "lock"})).unwrap();
        let public = app.handle_command(&json!({"cmd": "public_addresses"})).unwrap();
        assert_eq!(public["addresses"].as_array().unwrap().len(), 7);
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mcp_token_lifecycle_and_registration_hashes() {
        let app = App::in_memory();
        app.handle_command(&json!({
            "cmd": "import_wallet", "mnemonic": TEST_MNEMONIC, "password": "password-uji-123",
        }))
        .unwrap();
        let generated = app
            .handle_command(&json!({"cmd": "generate_mcp_token", "label": "Muse"}))
            .unwrap();
        let token = generated["token"].as_str().unwrap();
        assert!(token.starts_with("nxw_mcp_"));
        let listed = app.handle_command(&json!({"cmd": "list_mcp_tokens"})).unwrap();
        assert!(!listed.to_string().contains(token), "plaintext tidak boleh muncul di list");
        let registration = app.handle_command(&json!({"cmd": "mcp_registration"})).unwrap();
        assert_eq!(registration["hashes"].as_array().unwrap().len(), 1);
        assert!(!registration.to_string().contains(token));
        let id = generated["id"].as_i64().unwrap();
        app.handle_command(&json!({"cmd": "revoke_mcp_token", "id": id})).unwrap();
        let registration = app.handle_command(&json!({"cmd": "mcp_registration"})).unwrap();
        assert_eq!(registration["hashes"].as_array().unwrap().len(), 0);
        assert_eq!(registration["revoked_hashes"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn settings_relay_and_rpc_configurable() {
        let app = App::in_memory();
        app.handle_command(&json!({
            "cmd": "import_wallet", "mnemonic": TEST_MNEMONIC, "password": "password-uji-123",
        }))
        .unwrap();
        let settings = app.handle_command(&json!({"cmd": "get_settings"})).unwrap();
        assert_eq!(settings["relay_url"], "https://wallet.xcode.eu.org/mcp");
        app.handle_command(&json!({"cmd": "set_relay_url", "url": "https://relay.example.com/mcp"}))
            .unwrap();
        let settings = app.handle_command(&json!({"cmd": "get_settings"})).unwrap();
        assert_eq!(settings["relay_url"], "https://relay.example.com/mcp");
        assert!(app
            .handle_command(&json!({"cmd": "set_rpc_url", "network_id": "bnb", "url": "http://jahat.example.com"}))
            .is_err());
    }

    #[test]
    fn settings_trongrid_security_and_unusual_activity() {
        let app = App::in_memory();
        app.handle_command(&json!({
            "cmd": "import_wallet", "mnemonic": TEST_MNEMONIC,
            "password": "password-uji-123",
        }))
        .unwrap();
        let settings = app.handle_command(&json!({"cmd": "get_settings"})).unwrap();
        assert_eq!(settings["trongrid_api_key"], "");
        assert_eq!(settings["approval_count"], 0);
        assert_eq!(settings["security"]["approval_known_router_count"], 3);
        assert!(settings["unusual_activity"].is_null());
        assert!(settings["biometric_enabled"].is_null());
        app.handle_command(&json!({"cmd": "set_biometric_enabled", "enabled": true}))
            .unwrap();
        let settings = app.handle_command(&json!({"cmd": "get_settings"})).unwrap();
        assert_eq!(settings["biometric_enabled"], true);
        assert_eq!(settings["security"]["biometric_enabled"], true);

        // Observasi pertama tidak mengarang; turun 90% tanpa tx lokal
        // tercatat sebagai aktivitas tidak biasa.
        let first = app
            .handle_command(&json!({
                "cmd": "observe_balance", "network_id": "tron", "symbol": "USDT",
                "decimals": 6, "balance_raw": "100000000",
            }))
            .unwrap();
        assert_eq!(first["recorded"], false);
        let dropped = app
            .handle_command(&json!({
                "cmd": "observe_balance", "network_id": "tron", "symbol": "USDT",
                "decimals": 6, "balance_raw": "10000000",
            }))
            .unwrap();
        assert_eq!(dropped["recorded"], true);
        assert_eq!(dropped["unusual_activity"]["network"], "tron");
        assert_eq!(dropped["unusual_activity"]["symbol"], "USDT");
        assert_eq!(dropped["unusual_activity"]["delta"], "-90");
        let status = app.handle_command(&json!({"cmd": "status"})).unwrap();
        assert_eq!(status["unusual_activity"]["delta_display"], "-90 USDT");
        app.handle_command(&json!({"cmd": "dismiss_unusual_activity"})).unwrap();
        let status = app.handle_command(&json!({"cmd": "status"})).unwrap();
        assert!(status["unusual_activity"].is_null());

        // Penurunan yang dijelaskan tx lokal keluar tidak dicatat.
        app.handle_command(&json!({
            "cmd": "observe_balance", "network_id": "tron", "symbol": "USDT",
            "decimals": 6, "balance_raw": "100000000",
        }))
        .unwrap();
        app.record_transaction(
            "tron", "tx-lokal-1", "out", "90 USDT".into(), "1 TRX".into(),
        )
        .unwrap();
        let explained = app
            .handle_command(&json!({
                "cmd": "observe_balance", "network_id": "tron", "symbol": "USDT",
                "decimals": 6, "balance_raw": "10000000",
            }))
            .unwrap();
        assert_eq!(explained["recorded"], false);
        assert!(explained["unusual_activity"].is_null());
    }
}

#[cfg(test)]
mod rpc_migration_tests {
    use super::*;

    #[test]
    fn dead_default_setting_migrates_on_read() {
        let app = App::in_memory();
        app.storage
            .set_setting("rpc_ethereum", "https://eth.llamarpc.com")
            .unwrap();
        app.storage
            .set_setting("rpc_polygon", "https://polygon-rpc.com")
            .unwrap();
        assert_eq!(
            app.rpc_url("ethereum").unwrap(),
            "https://ethereum-rpc.publicnode.com"
        );
        assert_eq!(
            app.rpc_url("polygon").unwrap(),
            "https://polygon-bor-rpc.publicnode.com"
        );
        // Migrasi tersimpan, bukan hanya di memori.
        assert_eq!(
            app.storage.get_setting("rpc_ethereum").unwrap().as_deref(),
            Some("https://ethereum-rpc.publicnode.com")
        );
    }

    #[test]
    fn custom_rpc_kept_and_first_with_fallbacks() {
        let app = App::in_memory();
        app.storage
            .set_setting("rpc_ethereum", "https://rpc.saya.example")
            .unwrap();
        let urls = app.rpc_urls("ethereum").unwrap();
        assert_eq!(urls[0], "https://rpc.saya.example");
        assert!(urls.len() >= 2, "fallback publik tetap disiapkan");
        let polygon = app.rpc_urls("polygon").unwrap();
        assert_eq!(polygon[0], "https://polygon-bor-rpc.publicnode.com");
        assert_eq!(polygon[1], "https://polygon.drpc.org");
    }
}
