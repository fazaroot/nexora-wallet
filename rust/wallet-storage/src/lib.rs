//! Penyimpanan lokal SQLite.
//!
//! Skema v1.1.0 (multi-wallet):
//! - `wallets`: satu baris per wallet (nama + blob vault terenkripsi).
//! - `vault`: tabel lama v1.0.x; dimigrasikan ke `wallets` dalam satu
//!   transaksi saat pertama dibuka, lalu dikosongkan agar wallet yang
//!   dihapus tidak "hidup lagi" dari baris lama.
//! - `settings`: key-value (relay URL, auto-lock, active_wallet_id, ...).
//! - `custom_tokens`/`transactions`/`drafts`/`contacts`/
//!   `approvals_recorded`/`portfolio_snapshots`: data per-wallet
//!   (`wallet_id`); data lama tanpa wallet_id ditempelkan ke wallet
//!   pertama hasil migrasi.
//! - `public_addresses`: cache alamat publik wallet (tanpa secret)
//!   untuk polling notifikasi tanpa unlock.
//! - `mcp_tokens`: hash token MCP saja, tidak pernah plaintext.
//!
//! Tidak ada kolom mnemonic/private key/password/seed plaintext di
//! tabel mana pun — ada unit test yang memeriksa nama kolom.

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;
use wallet_core::{WalletError, WalletResult};
use wallet_mcp::McpTokenRecord;
use wallet_token_manager::CustomToken;

/// Default relay MCP yang di-seed sebagai SETTING (bisa diubah dari
/// Settings aplikasi). Ini bukan hardcode di logika: semua kode membaca
/// setting `relay_url` dari database.
pub const DEFAULT_RELAY_URL: &str = "https://wallet.xcode.eu.org/mcp";
pub const DEFAULT_AUTO_LOCK_MINUTES: u32 = 5;
/// Project ID WalletConnect milik Astr (identifier publik, bukan rahasia).
/// Hanya seed default: bisa diubah via set_wc_project_id dan setting
/// pengguna yang sudah terisi tidak pernah ditimpa (INSERT OR IGNORE).
pub const DEFAULT_WC_PROJECT_ID: &str = "aca2201c867450561da0bef88fa3da49";
/// Nama wallet hasil migrasi dari vault tunggal v1.0.x.
pub const MIGRATED_WALLET_NAME: &str = "Wallet Utama";
/// Router QuickSwap SALAH yang pernah tercatat di v1.1.0. Hanya dipakai
/// untuk membersihkan catatan approval lama saat migrasi (case-insensitive)
/// dan menolak pencatatan ulang (mis. dari backup lama). Router yang
/// benar ada di wallet-networks DEX_CONFIGS.
pub const LEGACY_WRONG_QUICKSWAP_ROUTER: &str =
    "0xa5E0829CaCEd8fF1959a144Ba716BD959F9668b8";

pub struct Storage {
    conn: Mutex<Connection>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalletRecord {
    pub id: i64,
    pub name: String,
    pub created_at: String,
    pub last_used_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContactRecord {
    pub id: i64,
    pub wallet_id: i64,
    pub name: String,
    pub address: String,
    pub network: String,
    pub note: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRecord {
    pub id: i64,
    pub wallet_id: i64,
    pub network_id: String,
    pub token: String,
    pub token_symbol: String,
    pub spender: String,
    pub spender_label: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicAddressRecord {
    pub wallet_id: i64,
    pub network_id: String,
    pub symbol: String,
    pub address: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotRecord {
    pub t: i64,
    pub total_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftRecord {
    pub id: i64,
    pub wallet_id: Option<i64>,
    pub network_id: String,
    pub to: String,
    pub amount: String,
    pub symbol: String,
    pub note: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpLogRecord {
    pub tool: String,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransactionRecord {
    pub id: i64,
    pub wallet_id: Option<i64>,
    pub network: String,
    pub tx_hash: String,
    pub direction: String,
    pub amount: String,
    pub fee: String,
    pub status: String,
    pub created_at: String,
    /// Pengirim/penerima bila diketahui dari API riwayat atau kiriman
    /// aplikasi sendiri. Kosong = tidak diketahui (jangan dikarang);
    /// deteksi dust hanya berjalan bila from_address terisi.
    #[serde(default)]
    pub from_address: String,
    #[serde(default)]
    pub to_address: String,
    /// Jumlah mentah (satuan terkecil) + simbol/desimal aset, bila ada.
    #[serde(default)]
    pub amount_raw: String,
    #[serde(default)]
    pub asset_symbol: String,
    #[serde(default)]
    pub asset_decimals: Option<u8>,
}

impl Default for TransactionRecord {
    fn default() -> Self {
        TransactionRecord {
            id: 0,
            wallet_id: None,
            network: String::new(),
            tx_hash: String::new(),
            direction: String::new(),
            amount: String::new(),
            fee: String::new(),
            status: String::new(),
            created_at: String::new(),
            from_address: String::new(),
            to_address: String::new(),
            amount_raw: String::new(),
            asset_symbol: String::new(),
            asset_decimals: None,
        }
    }
}

/// Cache saldo token per wallet (mis. TRC-20) agar saat server TRON
/// membatasi permintaan (429) UI menampilkan saldo terakhir yang
/// jujur ditandai stale, bukan 0 palsu.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainTokenCacheRecord {
    pub wallet_id: i64,
    pub network: String,
    pub contract: String,
    pub symbol: String,
    pub name: String,
    pub decimals: u8,
    pub balance_raw: String,
    pub updated_at: String,
}

fn storage_err(e: rusqlite::Error) -> WalletError {
    WalletError::Storage(e.to_string())
}

fn table_columns(tx: &Transaction, table: &str) -> WalletResult<Vec<String>> {
    let mut stmt = tx
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(storage_err)?;
    let names = stmt
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(storage_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(storage_err)?;
    Ok(names)
}

fn add_column_if_missing(
    tx: &Transaction,
    table: &str,
    column: &str,
    definition: &str,
) -> WalletResult<()> {
    if !table_columns(tx, table)?.iter().any(|c| c == column) {
        tx.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {definition};"
        ))
        .map_err(storage_err)?;
    }
    Ok(())
}

fn table_sql(tx: &Transaction, table: &str) -> WalletResult<String> {
    Ok(tx
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1",
            params![table],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .map_err(storage_err)?
        .unwrap_or_default())
}

impl Storage {
    pub fn open(path: &Path) -> WalletResult<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    WalletError::Storage(format!("gagal membuat folder data: {e}"))
                })?;
            }
        }
        let conn = Connection::open(path).map_err(storage_err)?;
        let storage = Storage { conn: Mutex::new(conn) };
        storage.init_schema()?;
        Ok(storage)
    }

    pub fn open_in_memory() -> WalletResult<Self> {
        let conn = Connection::open_in_memory().map_err(storage_err)?;
        let storage = Storage { conn: Mutex::new(conn) };
        storage.init_schema()?;
        Ok(storage)
    }

    /// Buat skema + migrasi v1.0.x -> multi-wallet dalam SATU transaksi.
    /// Idempotent: membuka DB yang sudah termigrasi tidak mengubah apa pun.
    /// Bila transaksi gagal, DB lama utuh (rollback).
    fn init_schema(&self) -> WalletResult<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(storage_err)?;
        tx.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS vault (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                blob BLOB NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS wallets (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                blob BLOB NOT NULL,
                created_at TEXT NOT NULL,
                last_used_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS custom_tokens (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                network TEXT NOT NULL,
                contract_address TEXT NOT NULL,
                symbol TEXT,
                decimals INTEGER,
                favorite INTEGER NOT NULL DEFAULT 0,
                verified INTEGER NOT NULL DEFAULT 0,
                metadata_status TEXT NOT NULL DEFAULT 'unverified',
                UNIQUE(network, contract_address)
            );
            CREATE TABLE IF NOT EXISTS mcp_tokens (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                label TEXT NOT NULL,
                hash_hex TEXT NOT NULL,
                scopes TEXT NOT NULL,
                created_at TEXT NOT NULL,
                revoked INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS drafts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                network_id TEXT NOT NULL,
                to_address TEXT NOT NULL,
                amount TEXT NOT NULL,
                symbol TEXT NOT NULL,
                note TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL,
                dismissed INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS mcp_request_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                tool TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS transactions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                network TEXT NOT NULL,
                tx_hash TEXT NOT NULL,
                direction TEXT NOT NULL,
                amount TEXT NOT NULL,
                fee TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at TEXT NOT NULL,
                UNIQUE(network, tx_hash)
            );
            CREATE TABLE IF NOT EXISTS contacts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                wallet_id INTEGER,
                name TEXT NOT NULL,
                address TEXT NOT NULL,
                network TEXT NOT NULL,
                note TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS approvals_recorded (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                wallet_id INTEGER,
                network_id TEXT NOT NULL,
                token TEXT NOT NULL,
                token_symbol TEXT NOT NULL DEFAULT '',
                spender TEXT NOT NULL,
                spender_label TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS portfolio_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                wallet_id INTEGER,
                t INTEGER NOT NULL,
                total_usd REAL NOT NULL
            );
            CREATE TABLE IF NOT EXISTS public_addresses (
                wallet_id INTEGER NOT NULL,
                network_id TEXT NOT NULL,
                symbol TEXT NOT NULL,
                address TEXT NOT NULL,
                PRIMARY KEY (wallet_id, network_id)
            );
            CREATE TABLE IF NOT EXISTS chain_token_cache (
                wallet_id INTEGER NOT NULL,
                network TEXT NOT NULL,
                contract TEXT NOT NULL,
                symbol TEXT NOT NULL,
                name TEXT NOT NULL,
                decimals INTEGER NOT NULL,
                balance_raw TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                PRIMARY KEY (wallet_id, network, contract)
            );
            ",
        )
        .map_err(storage_err)?;

        // Kolom wallet_id pada tabel lama.
        for table in ["custom_tokens", "transactions", "drafts"] {
            add_column_if_missing(&tx, table, "wallet_id", "INTEGER")?;
        }
        // Kolom detail riwayat untuk filter dust/spam (v1.1.1).
        for (column, definition) in [
            ("from_address", "TEXT NOT NULL DEFAULT ''"),
            ("to_address", "TEXT NOT NULL DEFAULT ''"),
            ("amount_raw", "TEXT NOT NULL DEFAULT ''"),
            ("asset_symbol", "TEXT NOT NULL DEFAULT ''"),
            ("asset_decimals", "INTEGER"),
        ] {
            add_column_if_missing(&tx, "transactions", column, definition)?;
        }
        // Migrasi v1.1.1: catatan approval ke router QuickSwap yang
        // salah dibersihkan (case-insensitive). Approval on-chain ke
        // alamat itu, bila benar-benar ada, bukan hasil swap aplikasi
        // dan tidak boleh tampil sebagai router QuickSwap dikenal.
        tx.execute(
            "DELETE FROM approvals_recorded WHERE lower(spender) = lower(?1)",
            params![LEGACY_WRONG_QUICKSWAP_ROUTER],
        )
        .map_err(storage_err)?;

        // Migrasi vault tunggal -> wallet pertama (blob sama persis).
        let wallet_count: i64 = tx
            .query_row("SELECT COUNT(*) FROM wallets", [], |r| r.get(0))
            .map_err(storage_err)?;
        if wallet_count == 0 {
            let legacy: Option<(Vec<u8>, String)> = tx
                .query_row("SELECT blob, created_at FROM vault WHERE id = 1", [], |r| {
                    Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, String>(1)?))
                })
                .optional()
                .map_err(storage_err)?;
            if let Some((blob, created_at)) = legacy {
                tx.execute(
                    "INSERT INTO wallets(name, blob, created_at, last_used_at)
                     VALUES (?1, ?2, ?3, ?3)",
                    params![MIGRATED_WALLET_NAME, blob, created_at],
                )
                .map_err(storage_err)?;
            }
        }

        // Data lama tanpa wallet_id -> wallet pertama.
        let first_wallet: Option<i64> = tx
            .query_row("SELECT MIN(id) FROM wallets", [], |r| {
                r.get::<_, Option<i64>>(0)
            })
            .map_err(storage_err)?;
        if let Some(first_id) = first_wallet {
            for table in [
                "custom_tokens",
                "transactions",
                "drafts",
                "contacts",
                "approvals_recorded",
                "portfolio_snapshots",
            ] {
                tx.execute(
                    &format!("UPDATE {table} SET wallet_id = ?1 WHERE wallet_id IS NULL"),
                    params![first_id],
                )
                .map_err(storage_err)?;
            }
        }

        // UNIQUE lama global -> per-wallet (rebuild tabel bila perlu).
        if !table_sql(&tx, "custom_tokens")?.contains("UNIQUE(wallet_id") {
            tx.execute_batch(
                "
                CREATE TABLE custom_tokens_new (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    wallet_id INTEGER,
                    network TEXT NOT NULL,
                    contract_address TEXT NOT NULL,
                    symbol TEXT,
                    decimals INTEGER,
                    favorite INTEGER NOT NULL DEFAULT 0,
                    verified INTEGER NOT NULL DEFAULT 0,
                    metadata_status TEXT NOT NULL DEFAULT 'unverified',
                    UNIQUE(wallet_id, network, contract_address)
                );
                INSERT INTO custom_tokens_new
                    (id, wallet_id, network, contract_address, symbol, decimals,
                     favorite, verified, metadata_status)
                SELECT id, wallet_id, network, contract_address, symbol, decimals,
                       favorite, verified, metadata_status FROM custom_tokens;
                DROP TABLE custom_tokens;
                ALTER TABLE custom_tokens_new RENAME TO custom_tokens;
                ",
            )
            .map_err(storage_err)?;
        }
        if !table_sql(&tx, "transactions")?.contains("UNIQUE(wallet_id") {
            tx.execute_batch(
                "
                CREATE TABLE transactions_new (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    wallet_id INTEGER,
                    network TEXT NOT NULL,
                    tx_hash TEXT NOT NULL,
                    direction TEXT NOT NULL,
                    amount TEXT NOT NULL,
                    fee TEXT NOT NULL,
                    status TEXT NOT NULL,
                    created_at TEXT NOT NULL,
                    from_address TEXT NOT NULL DEFAULT '',
                    to_address TEXT NOT NULL DEFAULT '',
                    amount_raw TEXT NOT NULL DEFAULT '',
                    asset_symbol TEXT NOT NULL DEFAULT '',
                    asset_decimals INTEGER,
                    UNIQUE(wallet_id, network, tx_hash)
                );
                INSERT INTO transactions_new
                    (id, wallet_id, network, tx_hash, direction, amount, fee, status, created_at,
                     from_address, to_address, amount_raw, asset_symbol, asset_decimals)
                SELECT id, wallet_id, network, tx_hash, direction, amount, fee, status, created_at,
                       from_address, to_address, amount_raw, asset_symbol, asset_decimals
                FROM transactions;
                DROP TABLE transactions;
                ALTER TABLE transactions_new RENAME TO transactions;
                ",
            )
            .map_err(storage_err)?;
        }

        // Wallet aktif: setting lama tidak ada di v1.0.x -> wallet pertama
        // hasil migrasi (atau yang terakhir dipakai).
        let active_setting: Option<String> = tx
            .query_row(
                "SELECT value FROM settings WHERE key = 'active_wallet_id'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(storage_err)?;
        let active_valid = match active_setting
            .as_deref()
            .and_then(|v| v.parse::<i64>().ok())
        {
            Some(id) => {
                let count: i64 = tx
                    .query_row("SELECT COUNT(*) FROM wallets WHERE id = ?1", params![id], |r| {
                        r.get(0)
                    })
                    .map_err(storage_err)?;
                count > 0
            }
            None => false,
        };
        if !active_valid {
            let fallback: Option<i64> = tx
                .query_row(
                    "SELECT id FROM wallets ORDER BY last_used_at DESC, id ASC LIMIT 1",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .optional()
                .map_err(storage_err)?;
            match fallback {
                Some(id) => {
                    tx.execute(
                        "INSERT INTO settings(key, value) VALUES ('active_wallet_id', ?1)
                         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                        params![id.to_string()],
                    )
                    .map_err(storage_err)?;
                }
                None => {
                    tx.execute("DELETE FROM settings WHERE key = 'active_wallet_id'", [])
                        .map_err(storage_err)?;
                }
            }
        }

        // Vault lama dikosongkan SETELAH migrasi sukses di transaksi yang
        // sama: blob kini hidup di `wallets`, dan wallet yang nanti
        // dihapus tidak bisa bangkit lagi dari baris lama.
        tx.execute("DELETE FROM vault", []).map_err(storage_err)?;

        // Seed setting default hanya bila belum ada.
        tx.execute(
            "INSERT OR IGNORE INTO settings(key, value) VALUES ('relay_url', ?1)",
            params![DEFAULT_RELAY_URL],
        )
        .map_err(storage_err)?;
        tx.execute(
            "INSERT OR IGNORE INTO settings(key, value) VALUES ('auto_lock_minutes', ?1)",
            params![DEFAULT_AUTO_LOCK_MINUTES.to_string()],
        )
        .map_err(storage_err)?;
        tx.execute(
            "INSERT OR IGNORE INTO settings(key, value) VALUES ('wc_project_id', ?1)",
            params![DEFAULT_WC_PROJECT_ID],
        )
        .map_err(storage_err)?;
        tx.commit().map_err(storage_err)?;
        Ok(())
    }

    // ------------------------------------------------------------ wallets
    pub fn list_wallets(&self) -> WalletResult<Vec<WalletRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, name, created_at, last_used_at FROM wallets ORDER BY id ASC",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(WalletRecord {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    created_at: r.get(2)?,
                    last_used_at: r.get(3)?,
                })
            })
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    pub fn wallet_by_id(&self, id: i64) -> WalletResult<Option<WalletRecord>> {
        Ok(self.list_wallets()?.into_iter().find(|w| w.id == id))
    }

    pub fn insert_wallet(&self, name: &str, blob: &[u8], created_at: &str) -> WalletResult<i64> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO wallets(name, blob, created_at, last_used_at) VALUES (?1, ?2, ?3, ?3)",
            params![name, blob, created_at],
        )
        .map_err(storage_err)?;
        Ok(conn.last_insert_rowid())
    }

    pub fn wallet_blob(&self, id: i64) -> WalletResult<Option<Vec<u8>>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT blob FROM wallets WHERE id = ?1", params![id], |r| {
            r.get::<_, Vec<u8>>(0)
        })
        .optional()
        .map_err(storage_err)
    }

    /// Semua wallet + blob terenkripsinya (untuk backup; blob tetap
    /// ciphertext vault, bukan secret plaintext).
    pub fn all_wallet_blobs(&self) -> WalletResult<Vec<(WalletRecord, Vec<u8>)>> {
        let mut out = Vec::new();
        for wallet in self.list_wallets()? {
            if let Some(blob) = self.wallet_blob(wallet.id)? {
                out.push((wallet, blob));
            }
        }
        Ok(out)
    }

    pub fn rename_wallet(&self, id: i64, name: &str) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        let changed = conn
            .execute("UPDATE wallets SET name = ?2 WHERE id = ?1", params![id, name])
            .map_err(storage_err)?;
        if changed == 0 {
            return Err(WalletError::NotFound(format!("wallet id {id}")));
        }
        Ok(())
    }

    /// Hapus wallet + seluruh data per-wallet-nya. Setting aktif yang
    /// menunjuk wallet ini dibersihkan; pemanggil memilih aktif baru.
    pub fn delete_wallet(&self, id: i64) -> WalletResult<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(storage_err)?;
        for table in [
            "custom_tokens",
            "transactions",
            "drafts",
            "contacts",
            "approvals_recorded",
            "portfolio_snapshots",
            "public_addresses",
            "chain_token_cache",
        ] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE wallet_id = ?1"),
                params![id],
            )
            .map_err(storage_err)?;
        }
        let changed = tx
            .execute("DELETE FROM wallets WHERE id = ?1", params![id])
            .map_err(storage_err)?;
        if changed == 0 {
            return Err(WalletError::NotFound(format!("wallet id {id}")));
        }
        tx.execute(
            "DELETE FROM settings WHERE key = 'active_wallet_id' AND value = ?1",
            params![id.to_string()],
        )
        .map_err(storage_err)?;
        tx.commit().map_err(storage_err)?;
        Ok(())
    }

    /// Hapus semua wallet + data terkait (backup import mode replace).
    /// Setting dan token MCP perangkat TIDAK ikut dihapus di sini.
    pub fn delete_all_wallet_data(&self) -> WalletResult<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(storage_err)?;
        tx.execute_batch(
            "
            DELETE FROM custom_tokens;
            DELETE FROM transactions;
            DELETE FROM drafts;
            DELETE FROM contacts;
            DELETE FROM approvals_recorded;
            DELETE FROM portfolio_snapshots;
            DELETE FROM public_addresses;
            DELETE FROM chain_token_cache;
            DELETE FROM wallets;
            DELETE FROM vault;
            DELETE FROM settings WHERE key = 'active_wallet_id';
            ",
        )
        .map_err(storage_err)?;
        tx.commit().map_err(storage_err)?;
        Ok(())
    }

    pub fn active_wallet_id(&self) -> WalletResult<Option<i64>> {
        let wallets = self.list_wallets()?;
        if wallets.is_empty() {
            return Ok(None);
        }
        if let Some(id) = self
            .get_setting("active_wallet_id")?
            .and_then(|v| v.parse::<i64>().ok())
        {
            if wallets.iter().any(|w| w.id == id) {
                return Ok(Some(id));
            }
        }
        // Fallback: terakhir dipakai.
        Ok(wallets
            .iter()
            .max_by(|a, b| {
                a.last_used_at
                    .cmp(&b.last_used_at)
                    .then(b.id.cmp(&a.id))
            })
            .map(|w| w.id))
    }

    pub fn set_active_wallet(&self, id: i64, last_used_at: &str) -> WalletResult<()> {
        {
            let conn = self.conn.lock().unwrap();
            let changed = conn
                .execute(
                    "UPDATE wallets SET last_used_at = ?2 WHERE id = ?1",
                    params![id, last_used_at],
                )
                .map_err(storage_err)?;
            if changed == 0 {
                return Err(WalletError::NotFound(format!("wallet id {id}")));
            }
        }
        self.set_setting("active_wallet_id", &id.to_string())
    }

    pub fn clear_active_wallet(&self) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM settings WHERE key = 'active_wallet_id'", [])
            .map_err(storage_err)?;
        Ok(())
    }

    // ------------------------------------------- kompatibilitas vault lama
    pub fn vault_exists(&self) -> WalletResult<bool> {
        Ok(!self.list_wallets()?.is_empty())
    }

    /// Jalur lama: simpan vault pertama saja. Multi-wallet memakai
    /// `insert_wallet`.
    pub fn save_vault(&self, blob: &[u8], created_at: &str) -> WalletResult<()> {
        if self.vault_exists()? {
            return Err(WalletError::VaultAlreadyExists);
        }
        let id = self.insert_wallet(MIGRATED_WALLET_NAME, blob, created_at)?;
        self.set_active_wallet(id, created_at)
    }

    /// Blob wallet aktif (kompatibilitas pemanggil lama).
    pub fn load_vault(&self) -> WalletResult<Option<Vec<u8>>> {
        match self.active_wallet_id()? {
            Some(id) => self.wallet_blob(id),
            None => Ok(None),
        }
    }

    // --------------------------------------------------------- settings
    pub fn get_setting(&self, key: &str) -> WalletResult<Option<String>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| {
            r.get::<_, String>(0)
        })
        .optional()
        .map_err(storage_err)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO settings(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    pub fn all_settings(&self) -> WalletResult<Vec<(String, String)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT key, value FROM settings ORDER BY key ASC")
            .map_err(storage_err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    pub fn relay_url(&self) -> WalletResult<String> {
        Ok(self
            .get_setting("relay_url")?
            .unwrap_or_else(|| DEFAULT_RELAY_URL.to_string()))
    }

    pub fn set_relay_url(&self, url: &str) -> WalletResult<()> {
        let trimmed = url.trim();
        if !(trimmed.starts_with("https://") || trimmed.starts_with("http://localhost")
            || trimmed.starts_with("http://127.0.0.1"))
        {
            return Err(WalletError::InvalidInput(
                "relay URL harus https:// (http hanya untuk localhost saat pengembangan)".into(),
            ));
        }
        self.set_setting("relay_url", trimmed)
    }

    pub fn auto_lock_minutes(&self) -> WalletResult<u32> {
        Ok(self
            .get_setting("auto_lock_minutes")?
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_AUTO_LOCK_MINUTES))
    }

    pub fn set_auto_lock_minutes(&self, minutes: u32) -> WalletResult<()> {
        if minutes > 120 {
            return Err(WalletError::InvalidInput(
                "auto-lock maksimal 120 menit".into(),
            ));
        }
        self.set_setting("auto_lock_minutes", &minutes.to_string())
    }

    // ---------------------------------------------------- custom tokens
    pub fn add_custom_token(
        &self,
        wallet_id: i64,
        network: &str,
        checksummed: &str,
    ) -> WalletResult<CustomToken> {
        // Duplikat case-insensitive per wallet (UNIQUE biner saja tidak cukup).
        if self
            .list_custom_tokens(wallet_id)?
            .iter()
            .any(|t| t.network == network && t.contract_address.eq_ignore_ascii_case(checksummed))
        {
            return Err(WalletError::DuplicateToken(format!(
                "{checksummed} di jaringan {network}"
            )));
        }
        let conn = self.conn.lock().unwrap();
        let result = conn.execute(
            "INSERT INTO custom_tokens(wallet_id, network, contract_address) VALUES (?1, ?2, ?3)",
            params![wallet_id, network, checksummed],
        );
        match result {
            Ok(_) => Ok(CustomToken {
                id: conn.last_insert_rowid(),
                network: network.to_string(),
                contract_address: checksummed.to_string(),
                symbol: None,
                decimals: None,
                favorite: false,
                verified: false,
                metadata_status: "unverified".to_string(),
            }),
            Err(rusqlite::Error::SqliteFailure(ref e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Err(WalletError::DuplicateToken(format!(
                    "{checksummed} di jaringan {network}"
                )))
            }
            Err(e) => Err(storage_err(e)),
        }
    }

    /// Sisipkan token lengkap (restore backup).
    pub fn insert_custom_token_full(
        &self,
        wallet_id: i64,
        token: &CustomToken,
    ) -> WalletResult<i64> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO custom_tokens
                (wallet_id, network, contract_address, symbol, decimals, favorite, verified, metadata_status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                wallet_id,
                token.network,
                token.contract_address,
                token.symbol,
                token.decimals.map(|d| d as i64),
                token.favorite as i64,
                token.verified as i64,
                token.metadata_status,
            ],
        )
        .map_err(storage_err)?;
        Ok(conn.last_insert_rowid())
    }

    fn custom_token_row(r: &rusqlite::Row) -> rusqlite::Result<(i64, CustomToken)> {
        Ok((
            r.get::<_, Option<i64>>(0)?.unwrap_or(0),
            CustomToken {
                id: r.get(1)?,
                network: r.get(2)?,
                contract_address: r.get(3)?,
                symbol: r.get(4)?,
                decimals: r.get::<_, Option<i64>>(5)?.map(|v| v as u8),
                favorite: r.get::<_, i64>(6)? != 0,
                verified: r.get::<_, i64>(7)? != 0,
                metadata_status: r.get(8)?,
            },
        ))
    }

    pub fn list_custom_tokens(&self, wallet_id: i64) -> WalletResult<Vec<CustomToken>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT wallet_id, id, network, contract_address, symbol, decimals, favorite, verified, metadata_status
                 FROM custom_tokens WHERE wallet_id = ?1 ORDER BY favorite DESC, id ASC",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![wallet_id], Self::custom_token_row)
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?.1);
        }
        Ok(out)
    }

    pub fn all_custom_tokens(&self) -> WalletResult<Vec<(i64, CustomToken)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT wallet_id, id, network, contract_address, symbol, decimals, favorite, verified, metadata_status
                 FROM custom_tokens ORDER BY wallet_id ASC, id ASC",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map([], Self::custom_token_row)
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    pub fn remove_custom_token(&self, wallet_id: i64, id: i64) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        let changed = conn
            .execute(
                "DELETE FROM custom_tokens WHERE id = ?1 AND wallet_id = ?2",
                params![id, wallet_id],
            )
            .map_err(storage_err)?;
        if changed == 0 {
            return Err(WalletError::NotFound(format!("token id {id}")));
        }
        Ok(())
    }

    pub fn toggle_favorite_token(&self, wallet_id: i64, id: i64) -> WalletResult<CustomToken> {
        {
            let conn = self.conn.lock().unwrap();
            let changed = conn
                .execute(
                    "UPDATE custom_tokens SET favorite = 1 - favorite WHERE id = ?1 AND wallet_id = ?2",
                    params![id, wallet_id],
                )
                .map_err(storage_err)?;
            if changed == 0 {
                return Err(WalletError::NotFound(format!("token id {id}")));
            }
        }
        self.list_custom_tokens(wallet_id)?
            .into_iter()
            .find(|t| t.id == id)
            .ok_or_else(|| WalletError::NotFound(format!("token id {id}")))
    }

    pub fn update_custom_token_metadata(
        &self,
        id: i64,
        symbol: Option<&str>,
        decimals: Option<u8>,
        verified: bool,
        metadata_status: &str,
    ) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE custom_tokens SET symbol = ?2, decimals = ?3, verified = ?4, metadata_status = ?5 WHERE id = ?1",
            params![id, symbol, decimals.map(|d| d as i64), verified as i64, metadata_status],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    // ------------------------------------------------------- mcp tokens
    pub fn insert_mcp_token(
        &self,
        label: &str,
        hash_hex: &str,
        scopes: &[String],
        created_at: &str,
    ) -> WalletResult<i64> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO mcp_tokens(label, hash_hex, scopes, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![label, hash_hex, scopes.join(","), created_at],
        )
        .map_err(storage_err)?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_mcp_tokens(&self) -> WalletResult<Vec<McpTokenRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, label, hash_hex, scopes, created_at, revoked
                 FROM mcp_tokens ORDER BY id ASC",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map([], |r| {
                let scopes_text: String = r.get(3)?;
                Ok(McpTokenRecord {
                    id: r.get(0)?,
                    label: r.get(1)?,
                    hash_hex: r.get(2)?,
                    scopes: scopes_text
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_string())
                        .collect(),
                    created_at: r.get(4)?,
                    revoked: r.get::<_, i64>(5)? != 0,
                })
            })
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    pub fn revoke_mcp_token(&self, id: i64) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        let changed = conn
            .execute("UPDATE mcp_tokens SET revoked = 1 WHERE id = ?1", params![id])
            .map_err(storage_err)?;
        if changed == 0 {
            return Err(WalletError::NotFound(format!("token MCP id {id}")));
        }
        Ok(())
    }

    pub fn log_mcp_request(&self, tool: &str, status: &str, created_at: &str) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO mcp_request_log(tool, status, created_at) VALUES (?1,?2,?3)",
            params![tool, status, created_at],
        )
        .map_err(storage_err)?;
        conn.execute(
            "DELETE FROM mcp_request_log WHERE id NOT IN (SELECT id FROM mcp_request_log ORDER BY id DESC LIMIT 200)",
            [],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    pub fn list_mcp_log(&self, limit: i64) -> WalletResult<Vec<McpLogRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT tool, status, created_at FROM mcp_request_log ORDER BY id DESC LIMIT ?1",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![limit], |r| {
                Ok(McpLogRecord {
                    tool: r.get(0)?,
                    status: r.get(1)?,
                    created_at: r.get(2)?,
                })
            })
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    /// Hash token MCP aktif dan yang sudah dicabut (untuk registrasi relay).
    pub fn mcp_hashes(&self) -> WalletResult<(Vec<String>, Vec<String>)> {
        let records = self.list_mcp_tokens()?;
        let mut active = Vec::new();
        let mut revoked = Vec::new();
        for record in records {
            if record.revoked {
                revoked.push(record.hash_hex);
            } else {
                active.push(record.hash_hex);
            }
        }
        Ok((active, revoked))
    }

    // ----------------------------------------------------- transactions
    pub fn insert_transaction(&self, tx: &TransactionRecord) -> WalletResult<i64> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO transactions(wallet_id, network, tx_hash, direction, amount, fee, status, created_at,
                from_address, to_address, amount_raw, asset_symbol, asset_decimals)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                tx.wallet_id, tx.network, tx.tx_hash, tx.direction, tx.amount, tx.fee,
                tx.status, tx.created_at, tx.from_address, tx.to_address, tx.amount_raw,
                tx.asset_symbol, tx.asset_decimals.map(|d| d as i64)
            ],
        )
        .map_err(storage_err)?;
        Ok(conn.last_insert_rowid())
    }

    pub fn upsert_transaction(&self, tx: &TransactionRecord) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO transactions(wallet_id, network, tx_hash, direction, amount, fee, status, created_at,
                from_address, to_address, amount_raw, asset_symbol, asset_decimals)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(wallet_id, network, tx_hash) DO UPDATE SET
                status = excluded.status,
                direction = CASE WHEN transactions.direction IN ('chain','')
                    THEN excluded.direction ELSE transactions.direction END,
                amount = CASE WHEN transactions.amount LIKE 'lihat explorer%'
                    THEN excluded.amount ELSE transactions.amount END,
                from_address = COALESCE(NULLIF(excluded.from_address,''), transactions.from_address),
                to_address = COALESCE(NULLIF(excluded.to_address,''), transactions.to_address),
                amount_raw = COALESCE(NULLIF(excluded.amount_raw,''), transactions.amount_raw),
                asset_symbol = COALESCE(NULLIF(excluded.asset_symbol,''), transactions.asset_symbol),
                asset_decimals = COALESCE(excluded.asset_decimals, transactions.asset_decimals)",
            params![
                tx.wallet_id, tx.network, tx.tx_hash, tx.direction, tx.amount, tx.fee,
                tx.status, tx.created_at, tx.from_address, tx.to_address, tx.amount_raw,
                tx.asset_symbol, tx.asset_decimals.map(|d| d as i64)
            ],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    pub fn list_transactions(
        &self,
        wallet_id: i64,
        limit: i64,
    ) -> WalletResult<Vec<TransactionRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, wallet_id, network, tx_hash, direction, amount, fee, status, created_at,
                        from_address, to_address, amount_raw, asset_symbol, asset_decimals
                 FROM transactions WHERE wallet_id = ?1 ORDER BY id DESC LIMIT ?2",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![wallet_id, limit], |r| {
                Ok(TransactionRecord {
                    id: r.get(0)?,
                    wallet_id: r.get(1)?,
                    network: r.get(2)?,
                    tx_hash: r.get(3)?,
                    direction: r.get(4)?,
                    amount: r.get(5)?,
                    fee: r.get(6)?,
                    status: r.get(7)?,
                    created_at: r.get(8)?,
                    from_address: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
                    to_address: r.get::<_, Option<String>>(10)?.unwrap_or_default(),
                    amount_raw: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
                    asset_symbol: r.get::<_, Option<String>>(12)?.unwrap_or_default(),
                    asset_decimals: r.get::<_, Option<i64>>(13)?.map(|v| v as u8),
                })
            })
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    // ------------------------------------------- cache saldo token chain
    /// Ganti seluruh cache token satu jaringan untuk wallet ini dalam
    /// satu transaksi (dipakai setelah daftar token berhasil dibaca
    /// segar, agar token yang sudah tidak dimiliki tidak bangkit lagi
    /// sebagai saldo stale).
    pub fn replace_chain_token_cache(
        &self,
        wallet_id: i64,
        network: &str,
        records: &[ChainTokenCacheRecord],
    ) -> WalletResult<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(storage_err)?;
        tx.execute(
            "DELETE FROM chain_token_cache WHERE wallet_id = ?1 AND network = ?2",
            params![wallet_id, network],
        )
        .map_err(storage_err)?;
        for record in records {
            tx.execute(
                "INSERT INTO chain_token_cache
                    (wallet_id, network, contract, symbol, name, decimals, balance_raw, updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    wallet_id, network, record.contract, record.symbol, record.name,
                    record.decimals as i64, record.balance_raw, record.updated_at
                ],
            )
            .map_err(storage_err)?;
        }
        tx.commit().map_err(storage_err)?;
        Ok(())
    }

    pub fn upsert_chain_token_cache(
        &self,
        record: &ChainTokenCacheRecord,
    ) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO chain_token_cache
                (wallet_id, network, contract, symbol, name, decimals, balance_raw, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(wallet_id, network, contract) DO UPDATE SET
                symbol = excluded.symbol, name = excluded.name,
                decimals = excluded.decimals, balance_raw = excluded.balance_raw,
                updated_at = excluded.updated_at",
            params![
                record.wallet_id, record.network, record.contract, record.symbol,
                record.name, record.decimals as i64, record.balance_raw, record.updated_at
            ],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    pub fn list_chain_token_cache(
        &self,
        wallet_id: i64,
        network: &str,
    ) -> WalletResult<Vec<ChainTokenCacheRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT wallet_id, network, contract, symbol, name, decimals, balance_raw, updated_at
                 FROM chain_token_cache WHERE wallet_id = ?1 AND network = ?2
                 ORDER BY contract ASC",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![wallet_id, network], |r| {
                Ok(ChainTokenCacheRecord {
                    wallet_id: r.get(0)?,
                    network: r.get(1)?,
                    contract: r.get(2)?,
                    symbol: r.get(3)?,
                    name: r.get(4)?,
                    decimals: r.get::<_, i64>(5)? as u8,
                    balance_raw: r.get(6)?,
                    updated_at: r.get(7)?,
                })
            })
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    pub fn update_transaction_status(
        &self,
        wallet_id: i64,
        network: &str,
        tx_hash: &str,
        status: &str,
    ) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE transactions SET status = ?4
             WHERE wallet_id = ?1 AND network = ?2 AND tx_hash = ?3",
            params![wallet_id, network, tx_hash, status],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    // ------------------------------------------------------------ drafts
    pub fn insert_draft(
        &self,
        wallet_id: i64,
        network_id: &str,
        to: &str,
        amount: &str,
        symbol: &str,
        note: &str,
        created_at: &str,
    ) -> WalletResult<i64> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO drafts(wallet_id, network_id, to_address, amount, symbol, note, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![wallet_id, network_id, to, amount, symbol, note, created_at],
        )
        .map_err(storage_err)?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_drafts(&self, wallet_id: i64) -> WalletResult<Vec<DraftRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, wallet_id, network_id, to_address, amount, symbol, note, created_at
                 FROM drafts WHERE dismissed = 0 AND wallet_id = ?1 ORDER BY id DESC",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![wallet_id], |r| {
                Ok(DraftRecord {
                    id: r.get(0)?,
                    wallet_id: r.get(1)?,
                    network_id: r.get(2)?,
                    to: r.get(3)?,
                    amount: r.get(4)?,
                    symbol: r.get(5)?,
                    note: r.get(6)?,
                    created_at: r.get(7)?,
                })
            })
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    pub fn dismiss_draft(&self, wallet_id: i64, id: i64) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        let changed = conn
            .execute(
                "UPDATE drafts SET dismissed = 1 WHERE id = ?1 AND wallet_id = ?2",
                params![id, wallet_id],
            )
            .map_err(storage_err)?;
        if changed == 0 {
            return Err(WalletError::NotFound(format!("draft id {id}")));
        }
        Ok(())
    }

    // ------------------------------------------------------------ contacts
    fn contact_row(r: &rusqlite::Row) -> rusqlite::Result<ContactRecord> {
        Ok(ContactRecord {
            id: r.get(0)?,
            wallet_id: r.get::<_, Option<i64>>(1)?.unwrap_or(0),
            name: r.get(2)?,
            address: r.get(3)?,
            network: r.get(4)?,
            note: r.get(5)?,
            created_at: r.get(6)?,
        })
    }

    pub fn insert_contact(
        &self,
        wallet_id: i64,
        name: &str,
        address: &str,
        network: &str,
        note: &str,
        created_at: &str,
    ) -> WalletResult<ContactRecord> {
        let id = {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO contacts(wallet_id, name, address, network, note, created_at)
                 VALUES (?1,?2,?3,?4,?5,?6)",
                params![wallet_id, name, address, network, note, created_at],
            )
            .map_err(storage_err)?;
            conn.last_insert_rowid()
        };
        Ok(ContactRecord {
            id,
            wallet_id,
            name: name.to_string(),
            address: address.to_string(),
            network: network.to_string(),
            note: note.to_string(),
            created_at: created_at.to_string(),
        })
    }

    pub fn list_contacts(&self, wallet_id: i64) -> WalletResult<Vec<ContactRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, wallet_id, name, address, network, note, created_at
                 FROM contacts WHERE wallet_id = ?1 ORDER BY name COLLATE NOCASE ASC, id ASC",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![wallet_id], Self::contact_row)
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    pub fn all_contacts(&self) -> WalletResult<Vec<ContactRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, wallet_id, name, address, network, note, created_at
                 FROM contacts ORDER BY wallet_id ASC, id ASC",
            )
            .map_err(storage_err)?;
        let rows = stmt.query_map([], Self::contact_row).map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    pub fn update_contact(
        &self,
        wallet_id: i64,
        id: i64,
        name: &str,
        address: &str,
        network: &str,
        note: &str,
    ) -> WalletResult<ContactRecord> {
        {
            let conn = self.conn.lock().unwrap();
            let changed = conn
                .execute(
                    "UPDATE contacts SET name = ?3, address = ?4, network = ?5, note = ?6
                     WHERE id = ?1 AND wallet_id = ?2",
                    params![id, wallet_id, name, address, network, note],
                )
                .map_err(storage_err)?;
            if changed == 0 {
                return Err(WalletError::NotFound(format!("kontak id {id}")));
            }
        }
        self.list_contacts(wallet_id)?
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| WalletError::NotFound(format!("kontak id {id}")))
    }

    pub fn delete_contact(&self, wallet_id: i64, id: i64) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        let changed = conn
            .execute(
                "DELETE FROM contacts WHERE id = ?1 AND wallet_id = ?2",
                params![id, wallet_id],
            )
            .map_err(storage_err)?;
        if changed == 0 {
            return Err(WalletError::NotFound(format!("kontak id {id}")));
        }
        Ok(())
    }

    // ------------------------------------------------- approvals tercatat
    fn approval_row(r: &rusqlite::Row) -> rusqlite::Result<ApprovalRecord> {
        Ok(ApprovalRecord {
            id: r.get(0)?,
            wallet_id: r.get::<_, Option<i64>>(1)?.unwrap_or(0),
            network_id: r.get(2)?,
            token: r.get(3)?,
            token_symbol: r.get(4)?,
            spender: r.get(5)?,
            spender_label: r.get(6)?,
            created_at: r.get(7)?,
        })
    }

    /// Catat approval yang dibuat aplikasi (swap/revoke). Pasangan
    /// (token, spender) yang sama diperbarui, bukan diduplikasi.
    pub fn record_approval(
        &self,
        wallet_id: i64,
        network_id: &str,
        token: &str,
        token_symbol: &str,
        spender: &str,
        spender_label: &str,
        created_at: &str,
    ) -> WalletResult<i64> {
        // Jangan pernah mencatat ulang router QuickSwap lama yang salah
        // (mis. backup lama yang diimpor setelah migrasi pembersihan).
        if spender.eq_ignore_ascii_case(LEGACY_WRONG_QUICKSWAP_ROUTER) {
            return Ok(0);
        }
        let existing = self
            .list_recorded_approvals(wallet_id)?
            .into_iter()
            .find(|a| {
                a.network_id == network_id
                    && a.token.eq_ignore_ascii_case(token)
                    && a.spender.eq_ignore_ascii_case(spender)
            });
        let conn = self.conn.lock().unwrap();
        if let Some(found) = existing {
            conn.execute(
                "UPDATE approvals_recorded
                 SET token = ?2, token_symbol = ?3, spender = ?4, spender_label = ?5, created_at = ?6
                 WHERE id = ?1",
                params![found.id, token, token_symbol, spender, spender_label, created_at],
            )
            .map_err(storage_err)?;
            return Ok(found.id);
        }
        conn.execute(
            "INSERT INTO approvals_recorded
                (wallet_id, network_id, token, token_symbol, spender, spender_label, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                wallet_id, network_id, token, token_symbol, spender, spender_label, created_at
            ],
        )
        .map_err(storage_err)?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_recorded_approvals(&self, wallet_id: i64) -> WalletResult<Vec<ApprovalRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, wallet_id, network_id, token, token_symbol, spender, spender_label, created_at
                 FROM approvals_recorded WHERE wallet_id = ?1 ORDER BY id ASC",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![wallet_id], Self::approval_row)
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    pub fn all_recorded_approvals(&self) -> WalletResult<Vec<ApprovalRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, wallet_id, network_id, token, token_symbol, spender, spender_label, created_at
                 FROM approvals_recorded ORDER BY wallet_id ASC, id ASC",
            )
            .map_err(storage_err)?;
        let rows = stmt.query_map([], Self::approval_row).map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    // ------------------------------------------------- snapshot portfolio
    /// Simpan snapshot total USD; maksimal 1 per 5 menit per wallet,
    /// simpan 500 terakhir. Mengembalikan true bila benar-benar disimpan.
    pub fn record_snapshot(&self, wallet_id: i64, t: i64, total_usd: f64) -> WalletResult<bool> {
        let conn = self.conn.lock().unwrap();
        let last_t: Option<i64> = conn
            .query_row(
                "SELECT MAX(t) FROM portfolio_snapshots WHERE wallet_id = ?1",
                params![wallet_id],
                |r| r.get::<_, Option<i64>>(0),
            )
            .map_err(storage_err)?;
        if let Some(last) = last_t {
            if t - last < 300 {
                return Ok(false);
            }
        }
        conn.execute(
            "INSERT INTO portfolio_snapshots(wallet_id, t, total_usd) VALUES (?1, ?2, ?3)",
            params![wallet_id, t, total_usd],
        )
        .map_err(storage_err)?;
        conn.execute(
            "DELETE FROM portfolio_snapshots
             WHERE wallet_id = ?1 AND id NOT IN
               (SELECT id FROM portfolio_snapshots WHERE wallet_id = ?1 ORDER BY t DESC, id DESC LIMIT 500)",
            params![wallet_id],
        )
        .map_err(storage_err)?;
        Ok(true)
    }

    pub fn list_snapshots(&self, wallet_id: i64) -> WalletResult<Vec<SnapshotRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT t, total_usd FROM portfolio_snapshots
                 WHERE wallet_id = ?1 ORDER BY t ASC, id ASC",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![wallet_id], |r| {
                Ok(SnapshotRecord { t: r.get(0)?, total_usd: r.get(1)? })
            })
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    // ------------------------------------------------- alamat publik cache
    pub fn replace_public_addresses(
        &self,
        wallet_id: i64,
        addresses: &[(String, String, String)],
    ) -> WalletResult<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(storage_err)?;
        tx.execute(
            "DELETE FROM public_addresses WHERE wallet_id = ?1",
            params![wallet_id],
        )
        .map_err(storage_err)?;
        for (network_id, symbol, address) in addresses {
            tx.execute(
                "INSERT INTO public_addresses(wallet_id, network_id, symbol, address)
                 VALUES (?1, ?2, ?3, ?4)",
                params![wallet_id, network_id, symbol, address],
            )
            .map_err(storage_err)?;
        }
        tx.commit().map_err(storage_err)?;
        Ok(())
    }

    pub fn list_public_addresses(
        &self,
        wallet_id: i64,
    ) -> WalletResult<Vec<PublicAddressRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT wallet_id, network_id, symbol, address FROM public_addresses
                 WHERE wallet_id = ?1 ORDER BY network_id ASC",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![wallet_id], |r| {
                Ok(PublicAddressRecord {
                    wallet_id: r.get(0)?,
                    network_id: r.get(1)?,
                    symbol: r.get(2)?,
                    address: r.get(3)?,
                })
            })
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    /// Nama semua kolom semua tabel (untuk audit test secret plaintext).
    pub fn all_column_names(&self) -> WalletResult<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .map_err(storage_err)?;
        let tables: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(storage_err)?
            .collect::<Result<_, _>>()
            .map_err(storage_err)?;
        let mut columns = Vec::new();
        for table in tables {
            let mut pragma = conn
                .prepare(&format!("PRAGMA table_info({table})"))
                .map_err(storage_err)?;
            let names: Vec<String> = pragma
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(storage_err)?
                .collect::<Result<_, _>>()
                .map_err(storage_err)?;
            columns.extend(names);
        }
        Ok(columns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db_path(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "nexora-storage-test-{}-{}.db",
            std::process::id(),
            name
        ));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn vault_and_settings_crud() {
        let storage = Storage::open_in_memory().unwrap();
        assert!(!storage.vault_exists().unwrap());
        storage.save_vault(b"ciphertext-blob", "2026-12-28T00:00:00Z").unwrap();
        assert!(storage.vault_exists().unwrap());
        assert_eq!(storage.load_vault().unwrap().unwrap(), b"ciphertext-blob");
        // Vault kedua lewat jalur lama ditolak, tidak menimpa.
        assert!(matches!(
            storage.save_vault(b"blob-lain", "2026-12-28T00:00:00Z"),
            Err(WalletError::VaultAlreadyExists)
        ));
        // Tapi wallet tambahan lewat jalur multi-wallet boleh.
        let second = storage
            .insert_wallet("Wallet 2", b"blob-kedua", "2026-12-29T00:00:00Z")
            .unwrap();
        assert_eq!(storage.list_wallets().unwrap().len(), 2);
        storage.set_active_wallet(second, "2026-12-29T01:00:00Z").unwrap();
        assert_eq!(storage.active_wallet_id().unwrap(), Some(second));
        assert_eq!(storage.load_vault().unwrap().unwrap(), b"blob-kedua");
    }

    #[test]
    fn relay_url_default_seeded_and_configurable() {
        let storage = Storage::open_in_memory().unwrap();
        assert_eq!(storage.relay_url().unwrap(), "https://wallet.xcode.eu.org/mcp");
        storage.set_relay_url("https://relay.example.com/mcp").unwrap();
        assert_eq!(storage.relay_url().unwrap(), "https://relay.example.com/mcp");
        assert!(storage.set_relay_url("http://tidak-aman.example.com/mcp").is_err());
        assert!(storage.set_relay_url("bukan-url").is_err());
    }

    #[test]
    fn auto_lock_setting() {
        let storage = Storage::open_in_memory().unwrap();
        assert_eq!(storage.auto_lock_minutes().unwrap(), 5);
        storage.set_auto_lock_minutes(15).unwrap();
        assert_eq!(storage.auto_lock_minutes().unwrap(), 15);
        assert!(storage.set_auto_lock_minutes(999).is_err());
    }

    #[test]
    fn custom_token_crud_scoped_per_wallet() {
        let storage = Storage::open_in_memory().unwrap();
        let w1 = storage.insert_wallet("Wallet 1", b"blob1", "2026-12-28T00:00:00Z").unwrap();
        let w2 = storage.insert_wallet("Wallet 2", b"blob2", "2026-12-28T00:00:00Z").unwrap();
        let addr = "0x55d398326f99059fF775485246999027B3197955";
        let token = storage.add_custom_token(w1, "bnb", addr).unwrap();
        assert!(matches!(
            storage.add_custom_token(w1, "bnb", &addr.to_lowercase()),
            Err(WalletError::DuplicateToken(_))
        ));
        // Token yang sama di wallet lain bukan duplikat.
        assert!(storage.add_custom_token(w2, "bnb", addr).is_ok());
        assert!(storage.toggle_favorite_token(w1, token.id).unwrap().favorite);
        assert_eq!(storage.list_custom_tokens(w1).unwrap().len(), 1);
        // Hapus lewat wallet yang salah ditolak.
        assert!(storage.remove_custom_token(w2, token.id).is_err());
        storage.remove_custom_token(w1, token.id).unwrap();
        assert!(storage.list_custom_tokens(w1).unwrap().is_empty());
        assert_eq!(storage.list_custom_tokens(w2).unwrap().len(), 1);
    }

    #[test]
    fn mcp_token_stores_hash_only_and_revokes() {
        let storage = Storage::open_in_memory().unwrap();
        let generated = wallet_mcp::generate_token();
        let scopes: Vec<String> =
            wallet_mcp::DEFAULT_SCOPES.iter().map(|s| s.to_string()).collect();
        let id = storage
            .insert_mcp_token("Muse", &generated.hash_hex, &scopes, "2026-12-28T00:00:00Z")
            .unwrap();
        let records = storage.list_mcp_tokens().unwrap();
        assert_eq!(records.len(), 1);
        assert_ne!(records[0].hash_hex, *generated.plaintext);
        assert!(wallet_mcp::verify_token(&generated.plaintext, &records[0]));
        storage.revoke_mcp_token(id).unwrap();
        let records = storage.list_mcp_tokens().unwrap();
        assert!(records[0].revoked);
        assert!(!wallet_mcp::verify_token(&generated.plaintext, &records[0]));
    }

    #[test]
    fn transaction_schema_roundtrip_scoped() {
        let storage = Storage::open_in_memory().unwrap();
        let w1 = storage.insert_wallet("Wallet 1", b"blob1", "2026-12-28T00:00:00Z").unwrap();
        let w2 = storage.insert_wallet("Wallet 2", b"blob2", "2026-12-28T00:00:00Z").unwrap();
        let tx = TransactionRecord {
            id: 0,
            wallet_id: Some(w1),
            network: "bnb".into(),
            tx_hash: "0xabc".into(),
            direction: "out".into(),
            amount: "1000".into(),
            fee: "21".into(),
            status: "pending".into(),
            created_at: "2026-12-28T00:00:00Z".into(),
            ..Default::default()
        };
        storage.insert_transaction(&tx).unwrap();
        // Hash yang sama boleh ada di wallet lain.
        let mut tx2 = tx.clone();
        tx2.wallet_id = Some(w2);
        storage.upsert_transaction(&tx2).unwrap();
        assert_eq!(storage.list_transactions(w1, 10).unwrap().len(), 1);
        assert_eq!(storage.list_transactions(w2, 10).unwrap().len(), 1);
        storage.update_transaction_status(w1, "bnb", "0xabc", "confirmed").unwrap();
        assert_eq!(storage.list_transactions(w1, 10).unwrap()[0].status, "confirmed");
        assert_eq!(storage.list_transactions(w2, 10).unwrap()[0].status, "pending");
    }

    #[test]
    fn contacts_approvals_snapshots_public_addresses() {
        let storage = Storage::open_in_memory().unwrap();
        let w1 = storage.insert_wallet("Wallet 1", b"blob1", "2026-12-28T00:00:00Z").unwrap();
        let contact = storage
            .insert_contact(w1, "Budi", "0x9858EfFD232B4033E47d90003D41EC34EcaEda94", "bnb", "", "2026-12-28T00:00:00Z")
            .unwrap();
        assert_eq!(storage.list_contacts(w1).unwrap().len(), 1);
        let updated = storage
            .update_contact(w1, contact.id, "Budi Baru", &contact.address, "bnb", "catatan")
            .unwrap();
        assert_eq!(updated.name, "Budi Baru");
        storage.delete_contact(w1, contact.id).unwrap();
        assert!(storage.list_contacts(w1).unwrap().is_empty());

        let approval_id = storage
            .record_approval(
                w1, "bnb",
                "0x55d398326f99059fF775485246999027B3197955", "USDT",
                "0x10ED43C718714eb63d5aA57B78B54704E256024E", "PancakeSwap V2 Router",
                "2026-12-28T00:00:00Z",
            )
            .unwrap();
        // Catat ulang pasangan yang sama: update, bukan duplikat.
        let again = storage
            .record_approval(
                w1, "bnb",
                "0x55d398326f99059fF775485246999027b3197955", "USDT",
                "0x10ed43c718714eb63d5aa57b78b54704e256024e", "PancakeSwap V2 Router",
                "2026-12-29T00:00:00Z",
            )
            .unwrap();
        assert_eq!(approval_id, again);
        assert_eq!(storage.list_recorded_approvals(w1).unwrap().len(), 1);

        assert!(storage.record_snapshot(w1, 1_000_000, 10.5).unwrap());
        // Kurang dari 5 menit: dilewati.
        assert!(!storage.record_snapshot(w1, 1_000_100, 11.0).unwrap());
        assert!(storage.record_snapshot(w1, 1_000_400, 11.0).unwrap());
        assert_eq!(storage.list_snapshots(w1).unwrap().len(), 2);

        storage
            .replace_public_addresses(
                w1,
                &[("bnb".into(), "BNB".into(), "0x9858EfFD232B4033E47d90003D41EC34EcaEda94".into())],
            )
            .unwrap();
        assert_eq!(storage.list_public_addresses(w1).unwrap().len(), 1);

        // Hapus wallet membersihkan semua data per-wallet.
        storage.delete_wallet(w1).unwrap();
        assert!(storage.list_contacts(w1).unwrap().is_empty());
        assert!(storage.list_recorded_approvals(w1).unwrap().is_empty());
        assert!(storage.list_snapshots(w1).unwrap().is_empty());
        assert!(storage.list_public_addresses(w1).unwrap().is_empty());
        assert_eq!(storage.active_wallet_id().unwrap(), None);
    }

    /// Migrasi skema v1.0.2: DB lama dibuat manual persis seperti
    /// init_schema lama, lalu dibuka Storage baru. Wallet lama dan
    /// semua data lama harus utuh dan terhubung ke wallet pertama.
    #[test]
    fn migration_from_v102_schema_preserves_everything() {
        let path = temp_db_path("migration");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "
                CREATE TABLE vault (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    blob BLOB NOT NULL,
                    created_at TEXT NOT NULL
                );
                CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                CREATE TABLE custom_tokens (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    network TEXT NOT NULL,
                    contract_address TEXT NOT NULL,
                    symbol TEXT,
                    decimals INTEGER,
                    favorite INTEGER NOT NULL DEFAULT 0,
                    verified INTEGER NOT NULL DEFAULT 0,
                    metadata_status TEXT NOT NULL DEFAULT 'unverified',
                    UNIQUE(network, contract_address)
                );
                CREATE TABLE mcp_tokens (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    label TEXT NOT NULL,
                    hash_hex TEXT NOT NULL,
                    scopes TEXT NOT NULL,
                    created_at TEXT NOT NULL,
                    revoked INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE drafts (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    network_id TEXT NOT NULL,
                    to_address TEXT NOT NULL,
                    amount TEXT NOT NULL,
                    symbol TEXT NOT NULL,
                    note TEXT NOT NULL DEFAULT '',
                    created_at TEXT NOT NULL,
                    dismissed INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE mcp_request_log (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    tool TEXT NOT NULL,
                    status TEXT NOT NULL,
                    created_at TEXT NOT NULL
                );
                CREATE TABLE transactions (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    network TEXT NOT NULL,
                    tx_hash TEXT NOT NULL,
                    direction TEXT NOT NULL,
                    amount TEXT NOT NULL,
                    fee TEXT NOT NULL,
                    status TEXT NOT NULL,
                    created_at TEXT NOT NULL,
                    UNIQUE(network, tx_hash)
                );
                INSERT INTO vault(id, blob, created_at)
                    VALUES (1, X'7661756c742d6c616d612d626c6f62', '2026-12-28T10:00:00Z');
                INSERT INTO settings(key, value) VALUES ('relay_url', 'https://relay.saya.example/mcp');
                INSERT INTO settings(key, value) VALUES ('auto_lock_minutes', '15');
                INSERT INTO settings(key, value) VALUES ('testnets_enabled', '1');
                INSERT INTO custom_tokens(network, contract_address, symbol, decimals, favorite, verified, metadata_status)
                    VALUES ('bnb', '0x55d398326f99059fF775485246999027B3197955', 'USDT', 18, 1, 0, 'onchain-metadata');
                INSERT INTO mcp_tokens(label, hash_hex, scopes, created_at, revoked)
                    VALUES ('Muse', 'abcd1234', 'wallet.read', '2026-12-28T10:00:00Z', 0);
                INSERT INTO drafts(network_id, to_address, amount, symbol, note, created_at, dismissed)
                    VALUES ('bnb', '0x9858EfFD232B4033E47d90003D41EC34EcaEda94', '1.5', 'USDT', 'uji', '2026-12-28T10:00:00Z', 0);
                INSERT INTO transactions(network, tx_hash, direction, amount, fee, status, created_at)
                    VALUES ('bnb', '0xdeadbeef', 'out', '0.21 USDT', '0.0001 BNB', 'confirmed', '2026-12-28T10:00:00Z');
                ",
            )
            .unwrap();
        }

        let storage = Storage::open(&path).unwrap();
        let wallets = storage.list_wallets().unwrap();
        assert_eq!(wallets.len(), 1);
        assert_eq!(wallets[0].name, MIGRATED_WALLET_NAME);
        assert_eq!(wallets[0].created_at, "2026-12-28T10:00:00Z");
        // Blob sama persis dengan vault lama.
        assert_eq!(storage.wallet_blob(wallets[0].id).unwrap().unwrap(), b"vault-lama-blob");
        assert_eq!(storage.active_wallet_id().unwrap(), Some(wallets[0].id));
        // Setting lama utuh.
        assert_eq!(storage.relay_url().unwrap(), "https://relay.saya.example/mcp");
        assert_eq!(storage.auto_lock_minutes().unwrap(), 15);
        assert_eq!(storage.get_setting("testnets_enabled").unwrap().as_deref(), Some("1"));
        // Data lama terhubung ke wallet pertama.
        let tokens = storage.list_custom_tokens(wallets[0].id).unwrap();
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].symbol.as_deref(), Some("USDT"));
        assert!(tokens[0].favorite);
        assert_eq!(storage.list_transactions(wallets[0].id, 10).unwrap().len(), 1);
        assert_eq!(storage.list_drafts(wallets[0].id).unwrap().len(), 1);
        assert_eq!(storage.list_mcp_tokens().unwrap().len(), 1);
        drop(storage);

        // Buka lagi: idempotent, tidak ada wallet duplikat, vault lama kosong.
        let storage = Storage::open(&path).unwrap();
        assert_eq!(storage.list_wallets().unwrap().len(), 1);
        assert_eq!(storage.load_vault().unwrap().unwrap(), b"vault-lama-blob");
        drop(storage);
        {
            let conn = Connection::open(&path).unwrap();
            let vault_rows: i64 =
                conn.query_row("SELECT COUNT(*) FROM vault", [], |r| r.get(0)).unwrap();
            assert_eq!(vault_rows, 0, "vault lama harus kosong setelah migrasi");
        }
        let _ = std::fs::remove_file(&path);
    }


    #[test]
    fn legacy_wrong_quickswap_approval_cleaned_on_open() {
        let path = temp_db_path("legacy-approval");
        let wallet_id = {
            let storage = Storage::open(&path).unwrap();
            storage
                .insert_wallet("Wallet 1", b"blob1", "2026-12-28T00:00:00Z")
                .unwrap()
        };
        // Sisipkan catatan lama langsung (seperti DB v1.1.0): router
        // salah dalam dua kapitalisasi + satu approval sah.
        {
            let conn = Connection::open(&path).unwrap();
            for spender in [
                LEGACY_WRONG_QUICKSWAP_ROUTER,
                "0xa5e0829caced8ff1959a144ba716bd959f9668b8",
                "0x10ED43C718714eb63d5aA57B78B54704E256024E",
            ] {
                conn.execute(
                    "INSERT INTO approvals_recorded
                        (wallet_id, network_id, token, token_symbol, spender, spender_label, created_at)
                     VALUES (?1, 'polygon', '0xc2132D05D31c914a87C6611C10748AEb04B58e8F',
                             'USDT', ?2, 'QuickSwap V2 Router', '2026-12-28T00:00:00Z')",
                    params![wallet_id, spender],
                )
                .unwrap();
            }
        }
        let storage = Storage::open(&path).unwrap();
        let approvals = storage.list_recorded_approvals(wallet_id).unwrap();
        assert_eq!(approvals.len(), 1, "router salah harus dibersihkan: {approvals:?}");
        assert_eq!(approvals[0].spender, "0x10ED43C718714eb63d5aA57B78B54704E256024E");
        // Pencatatan ulang (mis. impor backup lama) juga ditolak diam-diam.
        let id = storage
            .record_approval(
                wallet_id, "polygon",
                "0xc2132D05D31c914a87C6611C10748AEb04B58e8F", "USDT",
                &LEGACY_WRONG_QUICKSWAP_ROUTER.to_lowercase(),
                "QuickSwap V2 Router", "2026-12-29T00:00:00Z",
            )
            .unwrap();
        assert_eq!(id, 0);
        assert_eq!(storage.list_recorded_approvals(wallet_id).unwrap().len(), 1);
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn chain_token_cache_scoped_replace_and_wallet_delete() {
        let storage = Storage::open_in_memory().unwrap();
        let w1 = storage.insert_wallet("Wallet 1", b"blob1", "2026-12-28T00:00:00Z").unwrap();
        let w2 = storage.insert_wallet("Wallet 2", b"blob2", "2026-12-28T00:00:00Z").unwrap();
        let record = |wallet_id: i64, contract: &str, balance: &str| ChainTokenCacheRecord {
            wallet_id,
            network: "tron".into(),
            contract: contract.into(),
            symbol: "USDT".into(),
            name: "Tether USD (TRC-20)".into(),
            decimals: 6,
            balance_raw: balance.into(),
            updated_at: "2026-12-29T00:00:00Z".into(),
        };
        storage
            .replace_chain_token_cache(w1, "tron", &[record(w1, "TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t", "5000000")])
            .unwrap();
        storage.upsert_chain_token_cache(&record(w2, "TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t", "7000000")).unwrap();
        assert_eq!(storage.list_chain_token_cache(w1, "tron").unwrap()[0].balance_raw, "5000000");
        assert_eq!(storage.list_chain_token_cache(w2, "tron").unwrap()[0].balance_raw, "7000000");
        // Replace dengan daftar kosong = token tidak dimiliki lagi.
        storage.replace_chain_token_cache(w1, "tron", &[]).unwrap();
        assert!(storage.list_chain_token_cache(w1, "tron").unwrap().is_empty());
        assert_eq!(storage.list_chain_token_cache(w2, "tron").unwrap().len(), 1);
        storage.delete_wallet(w2).unwrap();
        assert!(storage.list_chain_token_cache(w2, "tron").unwrap().is_empty());
    }

    #[test]
    fn transaction_detail_fields_roundtrip_and_upsert_merge() {
        let storage = Storage::open_in_memory().unwrap();
        let w1 = storage.insert_wallet("Wallet 1", b"blob1", "2026-12-28T00:00:00Z").unwrap();
        let mut tx = TransactionRecord {
            wallet_id: Some(w1),
            network: "tron".into(),
            tx_hash: "abc123".into(),
            direction: "chain".into(),
            amount: "lihat explorer (TRX)".into(),
            fee: "-".into(),
            status: "confirmed".into(),
            created_at: "2026-12-28T00:00:00Z".into(),
            ..Default::default()
        };
        storage.upsert_transaction(&tx).unwrap();
        // Refresh riwayat berikutnya membawa from+amount: terisi, bukan hilang.
        tx.direction = "in".into();
        tx.amount = "0.001 TRX".into();
        tx.from_address = "TPengirimTakDikenal".into();
        tx.amount_raw = "1000".into();
        tx.asset_symbol = "TRX".into();
        tx.asset_decimals = Some(6);
        storage.upsert_transaction(&tx).unwrap();
        let listed = storage.list_transactions(w1, 10).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].direction, "in");
        assert_eq!(listed[0].from_address, "TPengirimTakDikenal");
        assert_eq!(listed[0].amount_raw, "1000");
        assert_eq!(listed[0].asset_decimals, Some(6));
    }

    #[test]
    fn no_plaintext_secret_columns() {
        let storage = Storage::open_in_memory().unwrap();
        let columns = storage.all_column_names().unwrap();
        for forbidden in ["mnemonic", "private_key", "password", "seed", "secret", "token_plaintext"] {
            assert!(
                !columns.iter().any(|c| c.to_lowercase().contains(forbidden)),
                "kolom terlarang ditemukan: {forbidden} di {columns:?}"
            );
        }
        assert!(columns.iter().any(|c| c == "hash_hex"));
    }
}
