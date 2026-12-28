//! Klien HTTP/JSON-RPC sinkron (ureq + rustls).
//! Dipanggil dari thread background plugin Android, bukan UI thread.
//! Tidak ada secret yang dikirim: hanya alamat publik, raw tx yang
//! sudah ditandatangani lokal, dan query baca.
//!
//! Error jaringan TIDAK PERNAH membawa body respons mentah ke UI
//! (v1.0.0 membocorkan HTML HTTP 525 ke layar). Semua error eksternal
//! disanitasi dan diberi label jaringan, bukan "Input tidak valid".
//! Operasi *_urls mencoba RPC cadangan otomatis saat RPC utama gagal.

use serde_json::{json, Value};
use std::time::Duration;
use wallet_core::{sanitize_external_error, WalletError, WalletResult};

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(20))
        .timeout_write(Duration::from_secs(10))
        .user_agent("NEXORA-Wallet/1.1.0")
        .build()
}

fn http_err(e: ureq::Error) -> WalletError {
    match e {
        // Body sengaja dibuang: bisa HTML/JSON mentah dari CDN/RPC.
        ureq::Error::Status(code, _response) => WalletError::Network(format!(
            "Server jaringan tidak merespons dengan benar (HTTP {code}). Coba refresh, atau ganti RPC di Pengaturan."
        )),
        ureq::Error::Transport(t) => WalletError::Network(format!(
            "Koneksi ke server jaringan gagal ({}). Periksa internet, lalu coba lagi.",
            sanitize_external_error(&t.to_string())
        )),
    }
}

pub fn get_json(url: &str) -> WalletResult<Value> {
    agent()
        .get(url)
        .call()
        .map_err(http_err)?
        .into_json::<Value>()
        .map_err(|_| {
            WalletError::Network(
                "Respons server jaringan tidak terbaca. Coba refresh.".into(),
            )
        })
}

pub fn post_json(url: &str, body: &Value) -> WalletResult<Value> {
    agent()
        .post(url)
        .send_json(body.clone())
        .map_err(http_err)?
        .into_json::<Value>()
        .map_err(|_| {
            WalletError::Network(
                "Respons server jaringan tidak terbaca. Coba refresh.".into(),
            )
        })
}

pub fn post_text(url: &str, body: &str) -> WalletResult<String> {
    agent()
        .post(url)
        .set("Content-Type", "text/plain")
        .send_string(body)
        .map_err(http_err)?
        .into_string()
        .map_err(|_| {
            WalletError::Network(
                "Respons server jaringan tidak terbaca. Coba refresh.".into(),
            )
        })
}

/// Coba tiap URL berurutan; hanya kegagalan jaringan (HTTP/timeout/
/// rate-limit/tenant) yang lanjut ke cadangan. Error logika (mis.
/// revert eth_call) langsung dikembalikan agar tidak tertutup fallback.
fn try_urls<T, F>(urls: &[String], mut op: F) -> WalletResult<T>
where
    F: FnMut(&str) -> WalletResult<T>,
{
    let mut last_err: Option<WalletError> = None;
    for url in urls {
        match op(url) {
            Ok(value) => return Ok(value),
            Err(e @ WalletError::Network(_)) => last_err = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        WalletError::Network("Tidak ada RPC yang bisa dihubungi.".into())
    }))
}

pub fn get_json_urls(urls: &[String]) -> WalletResult<Value> {
    try_urls(urls, get_json)
}

/// GET {base}{path} untuk tiap base URL (API UTXO mempool-compat).
pub fn get_json_path_urls(bases: &[String], path: &str) -> WalletResult<Value> {
    try_urls(bases, |base| get_json(&format!("{}{}", base.trim_end_matches('/'), path)))
}

pub fn post_text_path_urls(bases: &[String], path: &str, body: &str) -> WalletResult<String> {
    try_urls(bases, |base| {
        post_text(&format!("{}{}", base.trim_end_matches('/'), path), body)
    })
}

pub fn post_json_path_urls(bases: &[String], path: &str, body: &Value) -> WalletResult<Value> {
    try_urls(bases, |base| {
        post_json(&format!("{}{}", base.trim_end_matches('/'), path), body)
    })
}

/// Error JSON-RPC yang berarti endpoint-nya yang bermasalah (bukan
/// permintaan kita), sehingga layak mencoba RPC cadangan.
fn rpc_error_is_endpoint_failure(message: &str) -> bool {
    let m = message.to_lowercase();
    [
        "api key",
        "tenant disabled",
        "rate limit",
        "too many requests",
        "unauthorized",
        "forbidden",
        "disabled",
        "not available",
        "internal error",
        "timeout",
        "timed out",
    ]
    .iter()
    .any(|needle| m.contains(needle))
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
        let clean = sanitize_external_error(message);
        if rpc_error_is_endpoint_failure(message) {
            return Err(WalletError::Network(format!(
                "RPC menolak permintaan ({clean}). Coba refresh, atau ganti RPC di Pengaturan."
            )));
        }
        return Err(WalletError::InvalidInput(format!("RPC {method}: {clean}")));
    }
    response.get("result").cloned().ok_or_else(|| {
        WalletError::Network(format!(
            "RPC {method} memberi respons kosong. Coba refresh."
        ))
    })
}

pub fn json_rpc_urls(urls: &[String], method: &str, params: Value) -> WalletResult<Value> {
    try_urls(urls, |url| json_rpc(url, method, params.clone()))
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

/// Detik epoch -> ISO-8601 UTC ("2026-12-29T01:31:32Z") tanpa chrono.
/// Frontend memformatnya ke zona lokal device.
pub fn iso_from_unix(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (hour, minute, second) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Algoritma civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

pub fn now_iso() -> String {
    iso_from_unix(now_unix())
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

/// Decode base64 standar (dengan/tanpa padding, whitespace diabaikan).
pub fn base64_decode(text: &str) -> WalletResult<Vec<u8>> {
    let cleaned: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    let mut values = Vec::with_capacity(cleaned.len());
    for byte in &cleaned {
        if *byte == b'=' {
            break;
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => {
                return Err(WalletError::InvalidInput(
                    "data base64 tidak valid".into(),
                ))
            }
        };
        values.push(value);
    }
    if values.len() % 4 == 1 {
        return Err(WalletError::InvalidInput("data base64 tidak valid".into()));
    }
    let mut out = Vec::new();
    for chunk in values.chunks(4) {
        let n = chunk
            .iter()
            .fold(0u32, |acc, v| (acc << 6) | *v as u32)
            << (6 * (4 - chunk.len()));
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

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

    #[test]
    fn base64_decode_vectors() {
        assert_eq!(base64_decode("").unwrap(), b"");
        assert_eq!(base64_decode("Zg==").unwrap(), b"f");
        assert_eq!(base64_decode("Zm8=").unwrap(), b"fo");
        assert_eq!(base64_decode("Zm9v").unwrap(), b"foo");
        assert_eq!(base64_decode("Zm9v\nYmFy").unwrap(), b"foobar");
        assert!(base64_decode("!!!").is_err());
        let data: Vec<u8> = (0u8..=255).collect();
        assert_eq!(base64_decode(&base64_encode(&data)).unwrap(), data);
    }

    #[test]
    fn iso_timestamp_not_epoch() {
        assert_eq!(iso_from_unix(0), "1970-01-01T00:00:00Z");
        // 2026-12-28T18:31:32Z == 01:31:32 WIB 29 Des 2026.
        assert_eq!(iso_from_unix(1_798_482_692), "2026-12-28T18:31:32Z");
        assert!(!now_iso().starts_with("epoch:"));
    }

    #[test]
    fn fallback_tries_next_on_network_failure() {
        let calls = RefCell::new(Vec::new());
        let urls = vec!["https://mati.example".to_string(), "https://hidup.example".to_string()];
        let result = try_urls(&urls, |url| {
            calls.borrow_mut().push(url.to_string());
            if url.contains("mati") {
                Err(WalletError::Network("HTTP 525".into()))
            } else {
                Ok(42)
            }
        });
        assert_eq!(result.unwrap(), 42);
        assert_eq!(calls.borrow().len(), 2);
    }

    #[test]
    fn fallback_does_not_mask_logic_errors() {
        let calls = RefCell::new(0);
        let urls = vec!["https://a.example".to_string(), "https://b.example".to_string()];
        let result: WalletResult<i32> = try_urls(&urls, |_| {
            *calls.borrow_mut() += 1;
            Err(WalletError::InvalidInput("execution reverted".into()))
        });
        assert!(result.is_err());
        assert_eq!(*calls.borrow(), 1, "revert tidak boleh dicoba ke RPC lain");
    }

    #[test]
    fn tenant_disabled_is_endpoint_failure() {
        assert!(rpc_error_is_endpoint_failure(
            "message: API key disabled, reason: tenant disabled"
        ));
        assert!(!rpc_error_is_endpoint_failure("execution reverted: insufficient"));
    }
}
