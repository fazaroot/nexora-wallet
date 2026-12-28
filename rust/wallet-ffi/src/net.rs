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
        .user_agent("NEXORA-Wallet/1.1.1")
        .build()
}

/// Label server untuk pesan error (tanpa membocorkan header/API key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerKind {
    Generic,
    Tron,
}

/// Kebijakan retry terbatas: total percobaan <= 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryPolicy {
    /// Tanpa retry (default panggilan lama).
    None,
    /// Retry HTTP 429 + 5xx (GET / panggilan baca / buat transaksi).
    RateLimitAndServer,
    /// Retry hanya 429 (broadcast: 5xx ambigu, transaksi mungkin
    /// sudah masuk jaringan; 429 berarti permintaan ditolak limiter
    /// sebelum diproses sehingga aman diulang).
    RateLimitOnly,
}

pub const MAX_ATTEMPTS: usize = 3;
const RETRY_AFTER_CAP: Duration = Duration::from_secs(10);

/// Kegagalan HTTP terstruktur untuk logika retry. Tidak pernah
/// membawa header request (API key) atau body respons mentah.
#[derive(Debug)]
pub struct HttpFailure {
    pub status: Option<u16>,
    pub retry_after: Option<Duration>,
    pub error: WalletError,
}

fn http_status_error(kind: ServerKind, code: u16) -> WalletError {
    match (kind, code) {
        (ServerKind::Tron, 429) => WalletError::Network(
            "Server TRON (TronGrid) sedang membatasi permintaan (HTTP 429 / rate limit). \
             Coba lagi beberapa saat lagi, atau tambahkan/periksa API key TronGrid gratis \
             di Pengaturan agar batas permintaannya lebih tinggi."
                .into(),
        ),
        (ServerKind::Tron, 500..=599) => WalletError::Network(format!(
            "Server TRON (TronGrid) sedang bermasalah (HTTP {code}). Coba lagi beberapa saat lagi."
        )),
        (_, 429) => WalletError::Network(
            "Server membatasi permintaan (HTTP 429 / rate limit). Coba lagi beberapa saat lagi."
                .into(),
        ),
        _ => WalletError::Network(format!(
            "Server jaringan tidak merespons dengan benar (HTTP {code}). Coba refresh, atau ganti RPC di Pengaturan."
        )),
    }
}

fn http_failure(kind: ServerKind, e: ureq::Error) -> HttpFailure {
    match e {
        // Body sengaja dibuang: bisa HTML/JSON mentah dari CDN/RPC.
        // Header Retry-After dibaca sebelum body dibuang.
        ureq::Error::Status(code, response) => {
            let retry_after = response
                .header("retry-after")
                .and_then(|value| parse_retry_after(value, now_unix()));
            HttpFailure {
                status: Some(code),
                retry_after,
                error: http_status_error(kind, code),
            }
        }
        ureq::Error::Transport(t) => HttpFailure {
            status: None,
            retry_after: None,
            error: WalletError::Network(format!(
                "Koneksi ke server jaringan gagal ({}). Periksa internet, lalu coba lagi.",
                sanitize_external_error(&t.to_string())
            )),
        },
    }
}

/// Parse header Retry-After: detik integer atau HTTP-date (IMF-fixdate).
pub fn parse_retry_after(value: &str, now_unix_secs: u64) -> Option<Duration> {
    let trimmed = value.trim();
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    // "Wed, 21 Oct 2015 07:28:00 GMT"
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.len() != 6 {
        return None;
    }
    let day: u64 = parts[1].parse().ok()?;
    let month: u64 = match parts[2] {
        "Jan" => 1, "Feb" => 2, "Mar" => 3, "Apr" => 4, "May" => 5, "Jun" => 6,
        "Jul" => 7, "Aug" => 8, "Sep" => 9, "Oct" => 10, "Nov" => 11, "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[3].parse().ok()?;
    let time: Vec<&str> = parts[4].split(':').collect();
    if time.len() != 3 {
        return None;
    }
    let hour: u64 = time[0].parse().ok()?;
    let minute: u64 = time[1].parse().ok()?;
    let second: u64 = time[2].parse().ok()?;
    // days-from-civil (Howard Hinnant), kebalikan iso_from_unix.
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe as i64 - 719_468;
    if days < 0 {
        return None;
    }
    let target = days as u64 * 86_400 + hour * 3600 + minute * 60 + second;
    Some(Duration::from_secs(target.saturating_sub(now_unix_secs)))
}

/// Jeda sebelum percobaan berikutnya, atau None bila tidak retry.
/// `failed_attempt` 0-based. Retry-After dihormati dengan cap 10 detik
/// agar UI tidak menggantung; tanpa header backoff 600ms, 1200ms.
pub fn retry_delay(
    policy: RetryPolicy,
    failed_attempt: usize,
    status: Option<u16>,
    retry_after: Option<Duration>,
) -> Option<Duration> {
    if failed_attempt + 1 >= MAX_ATTEMPTS {
        return None;
    }
    let code = status?;
    let retryable = match policy {
        RetryPolicy::None => false,
        RetryPolicy::RateLimitOnly => code == 429,
        RetryPolicy::RateLimitAndServer => code == 429 || (500..=599).contains(&code),
    };
    if !retryable {
        return None;
    }
    Some(match retry_after {
        Some(delay) => delay.min(RETRY_AFTER_CAP),
        None => Duration::from_millis(600 * (1u64 << failed_attempt)),
    })
}

/// Jalankan operasi dengan retry; sleeper bisa diinjeksi untuk test
/// tanpa jaringan dan tanpa menunggu sungguhan.
pub fn with_retry<T, F, S>(policy: RetryPolicy, mut op: F, mut sleep: S) -> WalletResult<T>
where
    F: FnMut() -> Result<T, HttpFailure>,
    S: FnMut(Duration),
{
    let mut attempt = 0usize;
    loop {
        match op() {
            Ok(value) => return Ok(value),
            Err(failure) => {
                match retry_delay(policy, attempt, failure.status, failure.retry_after) {
                    Some(delay) => {
                        sleep(delay);
                        attempt += 1;
                    }
                    None => return Err(failure.error),
                }
            }
        }
    }
}

fn send_json_once(
    kind: ServerKind,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&Value>,
) -> Result<Value, HttpFailure> {
    let mut request = match body {
        Some(_) => agent().post(url),
        None => agent().get(url),
    };
    for (name, value) in headers {
        request = request.set(name, value);
    }
    let response = match body {
        Some(body) => request.send_json(body.clone()),
        None => request.call(),
    }
    .map_err(|e| http_failure(kind, e))?;
    response.into_json::<Value>().map_err(|_| HttpFailure {
        status: None,
        retry_after: None,
        error: WalletError::Network(
            "Respons server jaringan tidak terbaca. Coba refresh.".into(),
        ),
    })
}

fn request_json(
    kind: ServerKind,
    policy: RetryPolicy,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&Value>,
) -> WalletResult<Value> {
    with_retry(policy, || send_json_once(kind, url, headers, body), std::thread::sleep)
}

pub fn get_json(url: &str) -> WalletResult<Value> {
    request_json(ServerKind::Generic, RetryPolicy::None, url, &[], None)
}

/// GET dengan header opsional + retry 429/5xx (mis. CoinGecko).
pub fn get_json_with_headers(url: &str, headers: &[(&str, &str)]) -> WalletResult<Value> {
    request_json(
        ServerKind::Generic,
        RetryPolicy::RateLimitAndServer,
        url,
        headers,
        None,
    )
}

pub fn post_json(url: &str, body: &Value) -> WalletResult<Value> {
    request_json(ServerKind::Generic, RetryPolicy::None, url, &[], Some(body))
}

/// POST dengan header opsional + retry 429/5xx.
#[allow(dead_code)]
pub fn post_json_with_headers(
    url: &str,
    body: &Value,
    headers: &[(&str, &str)],
) -> WalletResult<Value> {
    request_json(
        ServerKind::Generic,
        RetryPolicy::RateLimitAndServer,
        url,
        headers,
        Some(body),
    )
}

pub fn post_text(url: &str, body: &str) -> WalletResult<String> {
    agent()
        .post(url)
        .set("Content-Type", "text/plain")
        .send_string(body)
        .map_err(|e| http_failure(ServerKind::Generic, e).error)?
        .into_string()
        .map_err(|_| {
            WalletError::Network(
                "Respons server jaringan tidak terbaca. Coba refresh.".into(),
            )
        })
}

// ------------------------------------------------------------ TronGrid

/// Host dari URL (lowercase, tanpa port/path).
pub fn url_host(url: &str) -> Option<String> {
    let after_scheme = url.split("://").nth(1).unwrap_or(url);
    let host = after_scheme
        .split(['/', '?', '#'])
        .next()?
        .split('@')
        .last()?
        .split(':')
        .next()?
        .trim()
        .to_lowercase();
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

/// API key TronGrid hanya boleh dikirim ke api.trongrid.io atau base
/// TRON utama yang dikonfigurasi pengguna sendiri — tidak pernah ke
/// endpoint fallback/asing, dan tidak pernah di-log.
pub fn tron_api_key_allowed(url: &str, is_configured_primary: bool) -> bool {
    is_configured_primary || url_host(url).as_deref() == Some("api.trongrid.io")
}

fn tron_request_path_urls(
    bases: &[String],
    path: &str,
    body: Option<&Value>,
    api_key: Option<&str>,
    policy: RetryPolicy,
) -> WalletResult<Value> {
    let mut last_err: Option<WalletError> = None;
    for (index, base) in bases.iter().enumerate() {
        let url = format!("{}{}", base.trim_end_matches('/'), path);
        let key = api_key.map(|k| k.trim()).filter(|k| !k.is_empty());
        let headers: Vec<(&str, &str)> = match key {
            Some(key) if tron_api_key_allowed(&url, index == 0) => {
                vec![("TRON-PRO-API-KEY", key)]
            }
            _ => vec![],
        };
        match request_json(ServerKind::Tron, policy, &url, &headers, body) {
            Ok(value) => return Ok(value),
            Err(e @ WalletError::Network(_)) => last_err = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        WalletError::Network(
            "Server TRON tidak bisa dihubungi. Periksa internet, lalu coba lagi.".into(),
        )
    }))
}

/// GET TronGrid {base}{path} dengan header API key (bila ada) +
/// retry 429/5xx terbatas.
pub fn tron_get_json_path_urls(
    bases: &[String],
    path: &str,
    api_key: Option<&str>,
) -> WalletResult<Value> {
    tron_request_path_urls(bases, path, None, api_key, RetryPolicy::RateLimitAndServer)
}

/// POST TronGrid dengan header API key + retry 429/5xx terbatas.
pub fn tron_post_json_path_urls(
    bases: &[String],
    path: &str,
    body: &Value,
    api_key: Option<&str>,
) -> WalletResult<Value> {
    tron_request_path_urls(
        bases,
        path,
        Some(body),
        api_key,
        RetryPolicy::RateLimitAndServer,
    )
}

/// Broadcast TronGrid: header API key + retry hanya 429 (5xx ambigu).
pub fn tron_broadcast_json_path_urls(
    bases: &[String],
    path: &str,
    body: &Value,
    api_key: Option<&str>,
) -> WalletResult<Value> {
    tron_request_path_urls(bases, path, Some(body), api_key, RetryPolicy::RateLimitOnly)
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

#[allow(dead_code)]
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

#[allow(dead_code)]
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

/// Parse ISO-8601 UTC "2026-12-29T01:31:32Z" -> detik epoch.
pub fn unix_from_iso(text: &str) -> Option<u64> {
    let text = text.trim().trim_end_matches('Z');
    let (date, time) = text.split_once('T')?;
    let date_parts: Vec<&str> = date.split('-').collect();
    let time_parts: Vec<&str> = time.split(':').collect();
    if date_parts.len() != 3 || time_parts.len() != 3 {
        return None;
    }
    let year: i64 = date_parts[0].parse().ok()?;
    let month: u64 = date_parts[1].parse().ok()?;
    let day: u64 = date_parts[2].parse().ok()?;
    let hour: u64 = time_parts[0].parse().ok()?;
    let minute: u64 = time_parts[1].parse().ok()?;
    let second: u64 = time_parts[2].parse().ok()?;
    if !(1..=12).contains(&month) || day == 0 || day > 31 || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe as i64 - 719_468;
    if days < 0 {
        return None;
    }
    Some(days as u64 * 86_400 + hour * 3600 + minute * 60 + second)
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

    #[test]
    fn retry_delay_policy_backoff_and_cap() {
        // 429/5xx retry, 4xx lain tidak, percobaan total <= 3.
        assert_eq!(
            retry_delay(RetryPolicy::RateLimitAndServer, 0, Some(429), None),
            Some(Duration::from_millis(600))
        );
        assert_eq!(
            retry_delay(RetryPolicy::RateLimitAndServer, 1, Some(503), None),
            Some(Duration::from_millis(1200))
        );
        assert_eq!(retry_delay(RetryPolicy::RateLimitAndServer, 2, Some(429), None), None);
        assert_eq!(retry_delay(RetryPolicy::RateLimitAndServer, 0, Some(404), None), None);
        assert_eq!(retry_delay(RetryPolicy::None, 0, Some(429), None), None);
        // Broadcast: hanya 429.
        assert!(retry_delay(RetryPolicy::RateLimitOnly, 0, Some(429), None).is_some());
        assert_eq!(retry_delay(RetryPolicy::RateLimitOnly, 0, Some(500), None), None);
        // Retry-After dihormati tapi di-cap 10 detik.
        assert_eq!(
            retry_delay(RetryPolicy::RateLimitAndServer, 0, Some(429), Some(Duration::from_secs(3))),
            Some(Duration::from_secs(3))
        );
        assert_eq!(
            retry_delay(RetryPolicy::RateLimitAndServer, 0, Some(429), Some(Duration::from_secs(120))),
            Some(Duration::from_secs(10))
        );
        // Error transport (tanpa status) tidak di-retry membabi buta.
        assert_eq!(retry_delay(RetryPolicy::RateLimitAndServer, 0, None, None), None);
    }

    #[test]
    fn retry_after_parsing_seconds_and_http_date() {
        assert_eq!(parse_retry_after("5", 1000), Some(Duration::from_secs(5)));
        assert_eq!(parse_retry_after(" 0 ", 1000), Some(Duration::from_secs(0)));
        // Wed, 21 Oct 2015 07:28:00 GMT == 1445412480.
        assert_eq!(
            parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT", 1_445_412_470),
            Some(Duration::from_secs(10))
        );
        assert_eq!(
            parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT", 1_445_412_480),
            Some(Duration::from_secs(0))
        );
        assert_eq!(parse_retry_after("besok", 1000), None);
    }

    #[test]
    fn with_retry_recovers_and_stops_at_three_attempts() {
        let attempts = RefCell::new(0usize);
        let sleeps = RefCell::new(Vec::new());
        let result = with_retry(
            RetryPolicy::RateLimitAndServer,
            || {
                *attempts.borrow_mut() += 1;
                if *attempts.borrow() < 3 {
                    Err(HttpFailure {
                        status: Some(429),
                        retry_after: Some(Duration::from_secs(2)),
                        error: http_status_error(ServerKind::Tron, 429),
                    })
                } else {
                    Ok(42)
                }
            },
            |delay| sleeps.borrow_mut().push(delay),
        );
        assert_eq!(result.unwrap(), 42);
        assert_eq!(*attempts.borrow(), 3);
        assert_eq!(*sleeps.borrow(), vec![Duration::from_secs(2), Duration::from_secs(2)]);

        // Selalu 429: berhenti di 3 percobaan dengan error spesifik TRON.
        let attempts = RefCell::new(0usize);
        let result: WalletResult<i32> = with_retry(
            RetryPolicy::RateLimitAndServer,
            || {
                *attempts.borrow_mut() += 1;
                Err(HttpFailure {
                    status: Some(429),
                    retry_after: None,
                    error: http_status_error(ServerKind::Tron, 429),
                })
            },
            |_| {},
        );
        assert_eq!(*attempts.borrow(), 3);
        let message = result.unwrap_err().to_string();
        assert!(message.contains("Server TRON"), "{message}");
        assert!(message.contains("429"), "{message}");
        assert!(message.contains("API key"), "{message}");
    }

    #[test]
    fn tron_api_key_only_to_trongrid_or_configured_primary() {
        assert!(tron_api_key_allowed("https://api.trongrid.io/v1/accounts/TX", false));
        assert!(tron_api_key_allowed("https://api.trongrid.io:443/wallet/x", false));
        // Base custom pilihan pengguna (primary) boleh.
        assert!(tron_api_key_allowed("https://tron-node.saya.example/wallet/x", true));
        // Endpoint asing/fallback tidak pernah menerima key.
        assert!(!tron_api_key_allowed("https://api.tronstack.io/v1/accounts/TX", false));
        assert!(!tron_api_key_allowed("https://tron-rpc.publicnode.com", false));
        assert!(!tron_api_key_allowed("https://api.trongrid.io.evil.example/v1", false));
        assert_eq!(url_host("https://api.trongrid.io/v1").as_deref(), Some("api.trongrid.io"));
    }
}
