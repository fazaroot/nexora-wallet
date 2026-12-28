//! Autentikasi dan izin MCP Phase 1 (logika lokal; server MCP dan
//! relay Cloudflare adalah Phase 6-7).
//!
//! - Token dibuat sendiri oleh NEXORA: 32 byte CSPRNG (256-bit),
//!   prefix `nxw_mcp_`, encoding base64url tanpa padding.
//! - Yang disimpan hanya hash SHA-256 token, bukan plaintext.
//! - Token BUKAN private key/mnemonic dan tidak bisa dipakai signing.
//! - Izin default read-only; signing/kirim/akses secret selalu ditolak,
//!   bahkan bila scope diminta.

use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use wallet_core::{WalletError, WalletResult};
use zeroize::Zeroizing;

pub const TOKEN_PREFIX: &str = "nxw_mcp_";

/// Tools MCP yang direncanakan (semua read-only / draft).
pub const MCP_TOOLS: &[&str] = &[
    "wallet.get_balance",
    "wallet.get_assets",
    "wallet.get_transactions",
    "wallet.get_address",
    "token.inspect",
    "token.verify_contract",
    "network.get_fee",
    "transaction.explain",
    "transaction.create_draft",
    "wallet.get_networks",
];

/// Scope default token baru: read-only.
pub const DEFAULT_SCOPES: &[&str] = &[
    "wallet:read",
    "token:inspect",
    "network:read",
    "transaction:explain",
    "transaction:draft",
];

/// Aksi yang tidak akan pernah diberikan ke AI/MCP.
const FORBIDDEN_ACTIONS: &[&str] = &[
    "sign",
    "signing",
    "send",
    "broadcast",
    "private_key",
    "mnemonic",
    "recovery_phrase",
    "seed",
    "security_config",
    "export",
];

fn base64url_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let n = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[n as usize & 63] as char);
        }
    }
    out
}

/// Hasil generate token: plaintext hanya ada di sini, sekali,
/// untuk ditampilkan ke pengguna. Simpan `hash_hex` saja.
pub struct GeneratedToken {
    pub plaintext: Zeroizing<String>,
    pub hash_hex: String,
}

pub fn generate_token() -> GeneratedToken {
    let mut bytes = Zeroizing::new([0u8; 32]);
    OsRng.fill_bytes(&mut *bytes);
    let plaintext = Zeroizing::new(format!("{TOKEN_PREFIX}{}", base64url_encode(&*bytes)));
    let hash_hex = hash_token(&plaintext);
    GeneratedToken { plaintext, hash_hex }
}

pub fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Perbandingan waktu-konstan untuk hash (panjang sama).
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Record token tersimpan (hash saja).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpTokenRecord {
    pub id: i64,
    pub label: String,
    pub hash_hex: String,
    pub scopes: Vec<String>,
    pub created_at: String,
    pub revoked: bool,
}

/// Verifikasi token plaintext terhadap record tersimpan.
/// Token revoked selalu gagal.
pub fn verify_token(plaintext: &str, record: &McpTokenRecord) -> bool {
    if record.revoked {
        return false;
    }
    if !plaintext.starts_with(TOKEN_PREFIX) {
        return false;
    }
    constant_time_eq(hash_token(plaintext).as_bytes(), record.hash_hex.as_bytes())
}

/// Scope yang dibutuhkan sebuah tool, bila tool dikenal.
fn required_scope(tool: &str) -> Option<&'static str> {
    match tool {
        "wallet.get_balance" | "wallet.get_assets" | "wallet.get_transactions"
        | "wallet.get_address" => Some("wallet:read"),
        "token.inspect" | "token.verify_contract" => Some("token:inspect"),
        "network.get_fee" | "wallet.get_networks" => Some("network:read"),
        "transaction.explain" => Some("transaction:explain"),
        "transaction.create_draft" => Some("transaction:draft"),
        _ => None,
    }
}

/// Cek izin menjalankan tool. Semua input dari AI/MCP adalah data
/// tidak tepercaya: tool tak dikenal dan aksi terlarang ditolak.
pub fn authorize_tool(scopes: &[String], tool: &str) -> WalletResult<()> {
    let lowered = tool.to_lowercase();
    for forbidden in FORBIDDEN_ACTIONS {
        if lowered.contains(forbidden) {
            return Err(WalletError::PermissionDenied(format!(
                "'{tool}' dilarang untuk AI: signing, pengiriman, dan akses secret hanya lewat konfirmasi manual di aplikasi"
            )));
        }
    }
    let required = required_scope(tool).ok_or_else(|| {
        WalletError::PermissionDenied(format!("tool '{tool}' tidak dikenal"))
    })?;
    if scopes.iter().any(|s| s == required) {
        Ok(())
    } else {
        Err(WalletError::PermissionDenied(format!(
            "token tidak punya scope '{required}' untuk '{tool}'"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record_for(token: &GeneratedToken, revoked: bool) -> McpTokenRecord {
        McpTokenRecord {
            id: 1,
            label: "test".into(),
            hash_hex: token.hash_hex.clone(),
            scopes: DEFAULT_SCOPES.iter().map(|s| s.to_string()).collect(),
            created_at: "2026-12-28T00:00:00Z".into(),
            revoked,
        }
    }

    #[test]
    fn token_is_256_bit_and_prefixed() {
        let token = generate_token();
        assert!(token.plaintext.starts_with(TOKEN_PREFIX));
        // 32 byte -> 43 karakter base64url tanpa padding.
        assert_eq!(token.plaintext.len(), TOKEN_PREFIX.len() + 43);
        assert_ne!(*generate_token().plaintext, *token.plaintext);
    }

    #[test]
    fn hash_is_not_plaintext() {
        let token = generate_token();
        assert_eq!(token.hash_hex.len(), 64);
        assert!(!token.hash_hex.contains(&*token.plaintext));
    }

    #[test]
    fn verify_correct_wrong_and_revoked() {
        let token = generate_token();
        let record = record_for(&token, false);
        assert!(verify_token(&token.plaintext, &record));
        assert!(!verify_token("nxw_mcp_token-ngawur", &record));
        assert!(!verify_token(&token.plaintext, &record_for(&token, true)));
        assert!(!verify_token("tanpa-prefix", &record));
    }

    #[test]
    fn default_scopes_allow_read_only_tools() {
        let scopes: Vec<String> = DEFAULT_SCOPES.iter().map(|s| s.to_string()).collect();
        for tool in MCP_TOOLS {
            assert!(authorize_tool(&scopes, tool).is_ok(), "tool {tool}");
        }
    }

    #[test]
    fn signing_send_and_secret_always_denied() {
        // Bahkan scope yang mengaku admin tidak membuka aksi terlarang.
        let scopes = vec!["wallet:read".to_string(), "admin".to_string(), "*".to_string()];
        for tool in [
            "wallet.sign_transaction",
            "transaction.send",
            "transaction.broadcast",
            "wallet.get_private_key",
            "wallet.get_mnemonic",
            "wallet.export_seed",
            "security_config.update",
            "tool.ngawur",
        ] {
            assert!(authorize_tool(&scopes, tool).is_err(), "tool {tool} harus ditolak");
        }
    }

    #[test]
    fn missing_scope_denied() {
        let scopes = vec!["network:read".to_string()];
        assert!(authorize_tool(&scopes, "wallet.get_balance").is_err());
        assert!(authorize_tool(&scopes, "network.get_fee").is_ok());
    }
}
