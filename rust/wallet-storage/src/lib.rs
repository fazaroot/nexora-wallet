//! Penyimpanan lokal SQLite.
//!
//! Skema Phase 1:
//! - `vault`: satu baris blob terenkripsi (ciphertext saja).
//! - `settings`: key-value (relay URL, auto-lock, ...).
//! - `custom_tokens`: registry token custom (metadata belum terverifikasi).
//! - `mcp_tokens`: hash token MCP saja, tidak pernah plaintext.
//! - `transactions`: skema riwayat (diisi Phase 2-3).
//!
//! Tidak ada kolom mnemonic/private key/password/seed plaintext di
//! tabel mana pun — ada unit test yang memeriksa nama kolom.

use rusqlite::{params, Connection, OptionalExtension};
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

pub struct Storage {
    conn: Mutex<Connection>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftRecord {
    pub id: i64,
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
    pub network: String,
    pub tx_hash: String,
    pub direction: String,
    pub amount: String,
    pub fee: String,
    pub status: String,
    pub created_at: String,
}

fn storage_err(e: rusqlite::Error) -> WalletError {
    WalletError::Storage(e.to_string())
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

    fn init_schema(&self) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS vault (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                blob BLOB NOT NULL,
                created_at TEXT NOT NULL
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
            ",
        )
        .map_err(storage_err)?;
        // Seed setting default hanya bila belum ada (tidak menimpa pilihan pengguna).
        conn.execute(
            "INSERT OR IGNORE INTO settings(key, value) VALUES ('relay_url', ?1)",
            params![DEFAULT_RELAY_URL],
        )
        .map_err(storage_err)?;
        conn.execute(
            "INSERT OR IGNORE INTO settings(key, value) VALUES ('auto_lock_minutes', ?1)",
            params![DEFAULT_AUTO_LOCK_MINUTES.to_string()],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    // ------------------------------------------------------------ vault
    pub fn vault_exists(&self) -> WalletResult<bool> {
        let conn = self.conn.lock().unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM vault WHERE id = 1", [], |r| r.get(0))
            .map_err(storage_err)?;
        Ok(count > 0)
    }

    pub fn save_vault(&self, blob: &[u8], created_at: &str) -> WalletResult<()> {
        if self.vault_exists()? {
            return Err(WalletError::VaultAlreadyExists);
        }
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO vault(id, blob, created_at) VALUES (1, ?1, ?2)",
            params![blob, created_at],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    pub fn load_vault(&self) -> WalletResult<Option<Vec<u8>>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT blob FROM vault WHERE id = 1", [], |r| {
            r.get::<_, Vec<u8>>(0)
        })
        .optional()
        .map_err(storage_err)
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
    pub fn add_custom_token(&self, network: &str, checksummed: &str) -> WalletResult<CustomToken> {
        let conn = self.conn.lock().unwrap();
        let result = conn.execute(
            "INSERT INTO custom_tokens(network, contract_address) VALUES (?1, ?2)",
            params![network, checksummed],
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

    pub fn list_custom_tokens(&self) -> WalletResult<Vec<CustomToken>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, network, contract_address, symbol, decimals, favorite, verified, metadata_status
                 FROM custom_tokens ORDER BY favorite DESC, id ASC",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(CustomToken {
                    id: r.get(0)?,
                    network: r.get(1)?,
                    contract_address: r.get(2)?,
                    symbol: r.get(3)?,
                    decimals: r.get::<_, Option<i64>>(4)?.map(|v| v as u8),
                    favorite: r.get::<_, i64>(5)? != 0,
                    verified: r.get::<_, i64>(6)? != 0,
                    metadata_status: r.get(7)?,
                })
            })
            .map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(storage_err)?);
        }
        Ok(out)
    }

    pub fn remove_custom_token(&self, id: i64) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        let changed = conn
            .execute("DELETE FROM custom_tokens WHERE id = ?1", params![id])
            .map_err(storage_err)?;
        if changed == 0 {
            return Err(WalletError::NotFound(format!("token id {id}")));
        }
        Ok(())
    }

    pub fn toggle_favorite_token(&self, id: i64) -> WalletResult<CustomToken> {
        {
            let conn = self.conn.lock().unwrap();
            let changed = conn
                .execute(
                    "UPDATE custom_tokens SET favorite = 1 - favorite WHERE id = ?1",
                    params![id],
                )
                .map_err(storage_err)?;
            if changed == 0 {
                return Err(WalletError::NotFound(format!("token id {id}")));
            }
        }
        self.list_custom_tokens()?
            .into_iter()
            .find(|t| t.id == id)
            .ok_or_else(|| WalletError::NotFound(format!("token id {id}")))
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
            .execute(
                "UPDATE mcp_tokens SET revoked = 1 WHERE id = ?1",
                params![id],
            )
            .map_err(storage_err)?;
        if changed == 0 {
            return Err(WalletError::NotFound(format!("token MCP id {id}")));
        }
        Ok(())
    }

    // ----------------------------------------------------- transactions
    pub fn insert_transaction(&self, tx: &TransactionRecord) -> WalletResult<i64> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO transactions(network, tx_hash, direction, amount, fee, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                tx.network, tx.tx_hash, tx.direction, tx.amount, tx.fee, tx.status, tx.created_at
            ],
        )
        .map_err(storage_err)?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_transactions(&self, limit: i64) -> WalletResult<Vec<TransactionRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, network, tx_hash, direction, amount, fee, status, created_at
                 FROM transactions ORDER BY id DESC LIMIT ?1",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![limit], |r| {
                Ok(TransactionRecord {
                    id: r.get(0)?,
                    network: r.get(1)?,
                    tx_hash: r.get(2)?,
                    direction: r.get(3)?,
                    amount: r.get(4)?,
                    fee: r.get(5)?,
                    status: r.get(6)?,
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


    // ------------------------------------------------------------ drafts
    pub fn insert_draft(&self, network_id: &str, to: &str, amount: &str, symbol: &str, note: &str, created_at: &str) -> WalletResult<i64> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO drafts(network_id, to_address, amount, symbol, note, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
            params![network_id, to, amount, symbol, note, created_at],
        ).map_err(storage_err)?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_drafts(&self) -> WalletResult<Vec<DraftRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, network_id, to_address, amount, symbol, note, created_at FROM drafts WHERE dismissed = 0 ORDER BY id DESC",
        ).map_err(storage_err)?;
        let rows = stmt.query_map([], |r| Ok(DraftRecord {
            id: r.get(0)?, network_id: r.get(1)?, to: r.get(2)?, amount: r.get(3)?,
            symbol: r.get(4)?, note: r.get(5)?, created_at: r.get(6)?,
        })).map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows { out.push(row.map_err(storage_err)?); }
        Ok(out)
    }

    pub fn dismiss_draft(&self, id: i64) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute("UPDATE drafts SET dismissed = 1 WHERE id = ?1", params![id]).map_err(storage_err)?;
        if changed == 0 { return Err(WalletError::NotFound(format!("draft id {id}"))); }
        Ok(())
    }

    // -------------------------------------------------------- mcp log
    pub fn log_mcp_request(&self, tool: &str, status: &str, created_at: &str) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO mcp_request_log(tool, status, created_at) VALUES (?1,?2,?3)",
            params![tool, status, created_at],
        ).map_err(storage_err)?;
        // Batasi log 200 baris terakhir.
        conn.execute(
            "DELETE FROM mcp_request_log WHERE id NOT IN (SELECT id FROM mcp_request_log ORDER BY id DESC LIMIT 200)",
            [],
        ).map_err(storage_err)?;
        Ok(())
    }

    pub fn list_mcp_log(&self, limit: i64) -> WalletResult<Vec<McpLogRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT tool, status, created_at FROM mcp_request_log ORDER BY id DESC LIMIT ?1",
        ).map_err(storage_err)?;
        let rows = stmt.query_map(params![limit], |r| Ok(McpLogRecord {
            tool: r.get(0)?, status: r.get(1)?, created_at: r.get(2)?,
        })).map_err(storage_err)?;
        let mut out = Vec::new();
        for row in rows { out.push(row.map_err(storage_err)?); }
        Ok(out)
    }

    /// Hash token MCP aktif dan yang sudah dicabut (untuk registrasi relay).
    pub fn mcp_hashes(&self) -> WalletResult<(Vec<String>, Vec<String>)> {
        let records = self.list_mcp_tokens()?;
        let mut active = Vec::new();
        let mut revoked = Vec::new();
        for record in records {
            if record.revoked { revoked.push(record.hash_hex); } else { active.push(record.hash_hex); }
        }
        Ok((active, revoked))
    }

    // ---------------------------------------------- token metadata / tx
    pub fn update_custom_token_metadata(&self, id: i64, symbol: Option<&str>, decimals: Option<u8>, verified: bool, metadata_status: &str) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE custom_tokens SET symbol = ?2, decimals = ?3, verified = ?4, metadata_status = ?5 WHERE id = ?1",
            params![id, symbol, decimals.map(|d| d as i64), verified as i64, metadata_status],
        ).map_err(storage_err)?;
        Ok(())
    }

    pub fn update_transaction_status(&self, network: &str, tx_hash: &str, status: &str) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE transactions SET status = ?3 WHERE network = ?1 AND tx_hash = ?2",
            params![network, tx_hash, status],
        ).map_err(storage_err)?;
        Ok(())
    }

    pub fn upsert_transaction(&self, tx: &TransactionRecord) -> WalletResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO transactions(network, tx_hash, direction, amount, fee, status, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(network, tx_hash) DO UPDATE SET status = excluded.status",
            params![tx.network, tx.tx_hash, tx.direction, tx.amount, tx.fee, tx.status, tx.created_at],
        ).map_err(storage_err)?;
        Ok(())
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

    #[test]
    fn vault_and_settings_crud() {
        let storage = Storage::open_in_memory().unwrap();
        assert!(!storage.vault_exists().unwrap());
        storage.save_vault(b"ciphertext-blob", "2026-12-28T00:00:00Z").unwrap();
        assert!(storage.vault_exists().unwrap());
        assert_eq!(storage.load_vault().unwrap().unwrap(), b"ciphertext-blob");
        // Vault kedua ditolak, tidak menimpa.
        assert!(matches!(
            storage.save_vault(b"blob-lain", "2026-12-28T00:00:00Z"),
            Err(WalletError::VaultAlreadyExists)
        ));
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
    fn custom_token_crud_and_duplicate() {
        let storage = Storage::open_in_memory().unwrap();
        let addr = "0x55d398326f99059fF775485246999027B3197955";
        let token = storage.add_custom_token("bnb", addr).unwrap();
        assert!(matches!(
            storage.add_custom_token("bnb", addr),
            Err(WalletError::DuplicateToken(_))
        ));
        assert!(storage.toggle_favorite_token(token.id).unwrap().favorite);
        assert_eq!(storage.list_custom_tokens().unwrap().len(), 1);
        storage.remove_custom_token(token.id).unwrap();
        assert!(storage.list_custom_tokens().unwrap().is_empty());
    }

    #[test]
    fn mcp_token_stores_hash_only_and_revokes() {
        let storage = Storage::open_in_memory().unwrap();
        let generated = wallet_mcp::generate_token();
        let scopes: Vec<String> = wallet_mcp::DEFAULT_SCOPES.iter().map(|s| s.to_string()).collect();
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
    fn transaction_schema_roundtrip() {
        let storage = Storage::open_in_memory().unwrap();
        let tx = TransactionRecord {
            id: 0,
            network: "bnb".into(),
            tx_hash: "0xabc".into(),
            direction: "out".into(),
            amount: "1000".into(),
            fee: "21".into(),
            status: "pending".into(),
            created_at: "2026-12-28T00:00:00Z".into(),
        };
        storage.insert_transaction(&tx).unwrap();
        let list = storage.list_transactions(10).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].status, "pending");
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
        // Hash token MCP memang ada, plaintext tidak.
        assert!(columns.iter().any(|c| c == "hash_hex"));
    }
}
