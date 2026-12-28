//! Bridge NEXORA Wallet: sesi wallet di memori Rust + JSON command
//! untuk Capacitor plugin (JNI) dan C ABI.
//!
//! Aturan keras:
//! - Password/mnemonic tidak pernah di-log, tidak masuk pesan error.
//! - Mnemonic plaintext hanya dikembalikan sekali saat create_wallet.
//! - Signing hanya setelah password re-auth (send/swap), lokal.
//! - Seed sesi di-zeroize saat lock.

mod mcp_exec;
mod net;
mod ops;

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use wallet_core::{AddressEntry, WalletError, WalletResult};
use wallet_storage::Storage;
use zeroize::Zeroizing;

pub struct App {
    pub storage: Storage,
    session_seed: Mutex<Option<Zeroizing<[u8; 64]>>>,
}

impl App {
    pub fn open(data_dir: &Path) -> WalletResult<Self> {
        std::fs::create_dir_all(data_dir)
            .map_err(|e| WalletError::Storage(format!("gagal membuat folder data: {e}")))?;
        let db_path: PathBuf = data_dir.join("nexora-wallet.db");
        Ok(App {
            storage: Storage::open(&db_path)?,
            session_seed: Mutex::new(None),
        })
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        App {
            storage: Storage::open_in_memory().unwrap(),
            session_seed: Mutex::new(None),
        }
    }

    pub fn is_unlocked(&self) -> bool {
        self.session_seed.lock().unwrap().is_some()
    }

    fn set_session(&self, seed: Zeroizing<[u8; 64]>) {
        *self.session_seed.lock().unwrap() = Some(seed);
    }

    pub fn lock(&self) {
        let mut guard = self.session_seed.lock().unwrap();
        if let Some(mut seed) = guard.take() {
            // Zeroizing menimpa saat drop; timpa eksplisit juga.
            seed.iter_mut().for_each(|b| *b = 0);
        }
    }

    /// Salinan seed sesi (untuk derivasi alamat/balance).
    pub fn session_seed(&self) -> WalletResult<Zeroizing<[u8; 64]>> {
        let guard = self.session_seed.lock().unwrap();
        match &*guard {
            Some(seed) => Ok(Zeroizing::new(**seed)),
            None => Err(WalletError::Locked),
        }
    }

    /// Seed dari password re-auth: dekripsi vault dan pastikan cocok
    /// dengan sesi. Dipakai sebelum signing apa pun.
    pub fn seed_from_password(&self, password: &str) -> WalletResult<Zeroizing<[u8; 64]>> {
        let blob = self
            .storage
            .load_vault()?
            .ok_or(WalletError::VaultNotFound)?;
        let mnemonic = wallet_crypto::decrypt_vault(&blob, password)?;
        let seed = wallet_crypto::mnemonic_to_seed(&mnemonic)?;
        let session = self.session_seed()?;
        if *seed != *session {
            return Err(WalletError::WrongPassword);
        }
        Ok(seed)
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
        Ok(json!({
            "vault_exists": self.storage.vault_exists()?,
            "locked": !self.is_unlocked(),
            "relay_url": self.storage.relay_url()?,
            "auto_lock_minutes": self.storage.auto_lock_minutes()?,
            "testnets_enabled": self.testnets_enabled(),
            "version": wallet_core::APP_VERSION,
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
        Ok(json!({
            "relay_url": self.storage.relay_url()?,
            "auto_lock_minutes": self.storage.auto_lock_minutes()?,
            "rpc_urls": rpc_urls,
            "testnets_enabled": self.testnets_enabled(),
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
                self.session_seed()?;
                Ok(json!({ "tokens": self.storage.list_custom_tokens()? }))
            }
            "remove_custom_token" => {
                self.session_seed()?;
                self.storage.remove_custom_token(require_id(payload)?)?;
                Ok(json!({}))
            }
            "toggle_favorite_token" => {
                self.session_seed()?;
                let token = self.storage.toggle_favorite_token(require_id(payload)?)?;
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
                self.session_seed()?;
                Ok(json!({ "drafts": self.storage.list_drafts()? }))
            }
            "dismiss_draft" => {
                self.session_seed()?;
                self.storage.dismiss_draft(require_id(payload)?)?;
                Ok(json!({}))
            }
            other => Err(WalletError::InvalidInput(format!(
                "command '{other}' tidak dikenal"
            ))),
        }
    }

    fn cmd_create_wallet(&self, payload: &Value) -> WalletResult<Value> {
        if self.storage.vault_exists()? {
            return Err(WalletError::VaultAlreadyExists);
        }
        let password = require_str(payload, "password")?;
        wallet_core::validate_password(password)?;
        let word_count = payload
            .get("word_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(12) as usize;
        let mnemonic = wallet_crypto::generate_mnemonic(word_count)?;
        let blob = wallet_crypto::encrypt_vault(&mnemonic, password)?;
        self.storage.save_vault(&blob, &net::now_iso())?;
        let seed = wallet_crypto::mnemonic_to_seed(&mnemonic)?;
        let addresses = self.addresses_for_seed(&seed)?;
        self.set_session(seed);
        // Mnemonic dikembalikan SEKALI untuk backup offline pengguna.
        Ok(json!({ "mnemonic": mnemonic.as_str(), "addresses": addresses }))
    }

    fn cmd_import_wallet(&self, payload: &Value) -> WalletResult<Value> {
        if self.storage.vault_exists()? {
            return Err(WalletError::VaultAlreadyExists);
        }
        let password = require_str(payload, "password")?;
        wallet_core::validate_password(password)?;
        let mnemonic_input = require_str(payload, "mnemonic")?;
        let mnemonic = wallet_crypto::validate_mnemonic(mnemonic_input)?;
        let blob = wallet_crypto::encrypt_vault(&mnemonic, password)?;
        self.storage.save_vault(&blob, &net::now_iso())?;
        let seed = wallet_crypto::mnemonic_to_seed(&mnemonic)?;
        let addresses = self.addresses_for_seed(&seed)?;
        self.set_session(seed);
        Ok(json!({ "addresses": addresses }))
    }

    fn cmd_unlock(&self, payload: &Value) -> WalletResult<Value> {
        let password = require_str(payload, "password")?;
        let blob = self
            .storage
            .load_vault()?
            .ok_or(WalletError::VaultNotFound)?;
        let mnemonic = wallet_crypto::decrypt_vault(&blob, password)?;
        let seed = wallet_crypto::mnemonic_to_seed(&mnemonic)?;
        let addresses = self.addresses_for_seed(&seed)?;
        self.set_session(seed);
        Ok(json!({ "addresses": addresses }))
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

        // Impor kedua ditolak (vault tidak tertimpa).
        assert!(app
            .handle_command(&json!({
                "cmd": "import_wallet",
                "mnemonic": TEST_MNEMONIC,
                "password": "password-uji-123",
            }))
            .is_err());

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
    fn create_wallet_returns_mnemonic_once_and_rejects_second() {
        let app = App::in_memory();
        let created = app
            .handle_command(&json!({
                "cmd": "create_wallet", "password": "password-uji-123", "word_count": 12,
            }))
            .unwrap();
        assert_eq!(created["mnemonic"].as_str().unwrap().split_whitespace().count(), 12);
        assert!(app
            .handle_command(&json!({
                "cmd": "create_wallet", "password": "password-uji-123", "word_count": 12,
            }))
            .is_err());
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
