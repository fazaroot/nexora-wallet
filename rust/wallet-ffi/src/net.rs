//! Klien HTTP/JSON-RPC sinkron (ureq + rustls).
//! Dipanggil dari thread background plugin Android, bukan UI thread.
//! Tidak ada secret yang dikirim: hanya alamat publik, raw tx yang
//! sudah ditandatangani lokal, dan query baca.

use serde_json::{json, Value};
use std::time::Duration;
use wallet_core::{WalletError, WalletResult};

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(20))
        .timeout_write(Duration::from_secs(10))
        .user_agent("NEXORA-Wallet/1.0.0")
        .build()
}

fn http_err(context: &str, e: ureq::Error) -> WalletError {
    match e {
        ureq::Error::Status(code, response) => {
            let body = response.into_string().unwrap_or_default();
            let snippet: String = body.chars().take(300).collect();
            WalletError::InvalidInput(format!("{context}: HTTP {code} {snippet}"))
        }
        ureq::Error::Transport(t) => {
            WalletError::InvalidInput(format!("{context}: koneksi gagal ({t})"))
        }
    }
}

pub fn get_json(url: &str) -> WalletResult<Value> {
    agent()
        .get(url)
        .call()
        .map_err(|e| http_err("GET gagal", e))?
        .into_json::<Value>()
        .map_err(|e| WalletError::InvalidInput(format!("respons bukan JSON valid: {e}")))
}

pub fn post_json(url: &str, body: &Value) -> WalletResult<Value> {
    agent()
        .post(url)
        .send_json(body.clone())
        .map_err(|e| http_err("POST gagal", e))?
        .into_json::<Value>()
        .map_err(|e| WalletError::InvalidInput(format!("respons bukan JSON valid: {e}")))
}

pub fn post_text(url: &str, body: &str) -> WalletResult<String> {
    agent()
        .post(url)
        .set("Content-Type", "text/plain")
        .send_string(body)
        .map_err(|e| http_err("POST gagal", e))?
        .into_string()
        .map_err(|e| WalletError::InvalidInput(format!("respons tidak terbaca: {e}")))
}

/// Panggilan JSON-RPC 2.0; mengembalikan field `result`.
pub fn json_rpc(url: &str, method: &str, params: Value) -> WalletResult<Value> {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params,
    });
    let response = post_json(url, &request)?;
    if let Some(error) = response.get("error") {
        let message = error
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("error RPC tidak dikenal");
        return Err(WalletError::InvalidInput(format!("RPC {method}: {message}")));
    }
    response
        .get("result")
        .cloned()
        .ok_or_else(|| WalletError::InvalidInput(format!("RPC {method}: respons tanpa result")))
}

/// Parse hex quantity JSON-RPC ("0x...") ke u128 bila muat.
pub fn parse_hex_u128(value: &Value) -> WalletResult<u128> {
    let text = value
        .as_str()
        .ok_or_else(|| WalletError::InvalidInput("quantity RPC bukan string".into()))?;
    let stripped = text.strip_prefix("0x").unwrap_or(text);
    if stripped.is_empty() {
        return Ok(0);
    }
    u128::from_str_radix(stripped, 16)
        .map_err(|_| WalletError::InvalidInput("quantity RPC tidak valid".into()))
}

/// Parse hex quantity ke U256.
pub fn parse_hex_u256(value: &Value) -> WalletResult<wallet_evm::U256> {
    let text = value
        .as_str()
        .ok_or_else(|| WalletError::InvalidInput("quantity RPC bukan string".into()))?;
    let stripped = text.strip_prefix("0x").unwrap_or(text);
    if stripped.is_empty() {
        return Ok(wallet_evm::U256::ZERO);
    }
    wallet_evm::U256::from_str_radix(stripped, 16)
        .map_err(|_| WalletError::InvalidInput("quantity RPC tidak valid".into()))
}

pub fn now_iso() -> String {
    // Tanpa dependency chrono: detik epoch -> format sederhana.
    // Cukup untuk timestamp lokal riwayat/log.
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("epoch:{secs}")
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let n = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_quantity_parsing() {
        assert_eq!(parse_hex_u128(&json!("0xde0b6b3a7640000")).unwrap(), 1_000_000_000_000_000_000);
        assert_eq!(parse_hex_u128(&json!("0x0")).unwrap(), 0);
        assert!(parse_hex_u128(&json!(123)).is_err());
    }

    #[test]
    fn base64_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
    }
}
