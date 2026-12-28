//! Tipe bersama NEXORA Wallet.
//!
//! Crate ini sengaja tidak bergantung pada crate chain mana pun agar tidak
//! terjadi siklus dependensi. Orkestrasi antar-crate dilakukan di
//! `wallet-ffi` (lapisan sesi + bridge JSON/JNI).

use serde::{Deserialize, Serialize};
use std::fmt;

pub const APP_NAME: &str = "NEXORA Wallet";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Error wallet yang aman ditampilkan ke pengguna.
/// Pesan error TIDAK PERNAH boleh mengandung mnemonic, private key,
/// password, atau token plaintext.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalletError {
    InvalidMnemonic(String),
    InvalidPassword(String),
    WrongPassword,
    VaultAlreadyExists,
    VaultNotFound,
    Locked,
    InvalidAddress(String),
    InvalidInput(String),
    DuplicateToken(String),
    NotFound(String),
    PermissionDenied(String),
    Network(String),
    Storage(String),
    Crypto(String),
}

impl fmt::Display for WalletError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WalletError::InvalidMnemonic(m) => write!(f, "Frasa pemulihan tidak cocok: {m}"),
            WalletError::InvalidPassword(m) => write!(f, "Password tidak valid: {m}"),
            WalletError::WrongPassword => write!(f, "Password salah"),
            WalletError::VaultAlreadyExists => {
                write!(f, "Wallet sudah ada di perangkat ini; impor/buat baru ditolak agar vault lama tidak tertimpa")
            }
            WalletError::VaultNotFound => write!(f, "Belum ada wallet di perangkat ini"),
            WalletError::Locked => write!(f, "Wallet terkunci; buka kunci dengan password dulu"),
            WalletError::InvalidAddress(m) => write!(f, "Alamat tidak valid: {m}"),
            WalletError::InvalidInput(m) => write!(f, "Input tidak valid: {m}"),
            WalletError::DuplicateToken(m) => write!(f, "Token sudah terdaftar: {m}"),
            WalletError::NotFound(m) => write!(f, "Tidak ditemukan: {m}"),
            WalletError::PermissionDenied(m) => write!(f, "Izin ditolak: {m}"),
            WalletError::Network(m) => write!(f, "{m}"),
            WalletError::Storage(m) => write!(f, "Penyimpanan lokal gagal: {m}"),
            WalletError::Crypto(m) => write!(f, "Operasi kriptografi gagal: {m}"),
        }
    }
}

impl std::error::Error for WalletError {}

pub type WalletResult<T> = Result<T, WalletError>;

/// Satu alamat terima hasil derivasi dari seed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddressEntry {
    pub network_id: String,
    pub network_name: String,
    pub symbol: String,
    pub address: String,
    pub derivation_path: String,
}

/// Validasi kebijakan password vault (minimum saja; kekuatan penuh
/// tanggung jawab pengguna, Argon2id memperlambat tebakan offline).
pub fn validate_password(password: &str) -> WalletResult<()> {
    if password.chars().count() < 8 {
        return Err(WalletError::InvalidPassword(
            "minimal 8 karakter".to_string(),
        ));
    }
    if password.len() > 256 {
        return Err(WalletError::InvalidPassword(
            "maksimal 256 byte".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_policy() {
        assert!(validate_password("pendek").is_err());
        assert!(validate_password("cukup-panjang").is_ok());
        assert!(validate_password(&"x".repeat(300)).is_err());
    }

    #[test]
    fn error_messages_do_not_echo_secrets() {
        // Error generik tidak membawa input pengguna.
        let e = WalletError::WrongPassword.to_string();
        assert_eq!(e, "Password salah");
    }

    #[test]
    fn address_entry_serializes() {
        let a = AddressEntry {
            network_id: "bitcoin".into(),
            network_name: "Bitcoin".into(),
            symbol: "BTC".into(),
            address: "bc1qexample".into(),
            derivation_path: "m/84'/0'/0'/0/0".into(),
        };
        let json = serde_json::to_string(&a).unwrap();
        assert!(json.contains("bc1qexample"));
    }
}

/// Parse jumlah desimal manusia ("1.5") ke satuan terkecil integer
/// sebagai string desimal integer (tanpa float, tanpa kehilangan presisi).
/// Menolak negatif, notasi ilmiah, dan desimal melebihi `decimals`.
pub fn parse_units(amount: &str, decimals: u8) -> WalletResult<String> {
    let trimmed = amount.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.starts_with('+') {
        return Err(WalletError::InvalidInput("jumlah harus positif".into()));
    }
    let (whole, frac) = match trimmed.split_once('.') {
        Some((w, f)) => (w, f),
        None => (trimmed, ""),
    };
    if whole.is_empty() && frac.is_empty() {
        return Err(WalletError::InvalidInput("jumlah kosong".into()));
    }
    if !whole.chars().all(|c| c.is_ascii_digit())
        || !frac.chars().all(|c| c.is_ascii_digit())
    {
        return Err(WalletError::InvalidInput(
            "jumlah hanya boleh angka dan satu titik desimal".into(),
        ));
    }
    if frac.len() > decimals as usize {
        return Err(WalletError::InvalidInput(format!(
            "desimal melebihi {decimals} digit untuk aset ini"
        )));
    }
    let mut digits = String::new();
    digits.push_str(if whole.is_empty() { "0" } else { whole });
    digits.push_str(frac);
    for _ in frac.len()..decimals as usize {
        digits.push('0');
    }
    let normalized = digits.trim_start_matches('0');
    Ok(if normalized.is_empty() { "0".to_string() } else { normalized.to_string() })
}

/// Format satuan terkecil (string integer) ke desimal manusia,
/// memangkas nol di belakang.
pub fn format_units(raw: &str, decimals: u8) -> String {
    let raw = raw.trim_start_matches('0');
    let raw = if raw.is_empty() { "0" } else { raw };
    if decimals == 0 {
        return raw.to_string();
    }
    let decimals = decimals as usize;
    let padded = format!("{:0>width$}", raw, width = decimals + 1);
    let split = padded.len() - decimals;
    let (whole, frac) = padded.split_at(split);
    let frac = frac.trim_end_matches('0');
    if frac.is_empty() {
        whole.to_string()
    } else {
        format!("{whole}.{frac}")
    }
}

#[cfg(test)]
mod amount_tests {
    use super::*;

    #[test]
    fn parse_and_format_units() {
        assert_eq!(parse_units("1.5", 18).unwrap(), "1500000000000000000");
        assert_eq!(parse_units("0.000001", 6).unwrap(), "1");
        assert_eq!(parse_units("10", 6).unwrap(), "10000000");
        assert_eq!(parse_units(".5", 6).unwrap(), "500000");
        assert!(parse_units("-1", 6).is_err());
        assert!(parse_units("1e3", 6).is_err());
        assert!(parse_units("0.0000001", 6).is_err());
        assert!(parse_units("abc", 6).is_err());
        assert_eq!(format_units("1500000000000000000", 18), "1.5");
        assert_eq!(format_units("1", 6), "0.000001");
        assert_eq!(format_units("10000000", 6), "10");
        assert_eq!(format_units("0", 18), "0");
    }
}

/// Bersihkan pesan error dari pihak eksternal (RPC/API) sebelum
/// ditampilkan: buang tag HTML, ratakan whitespace, potong 160 karakter.
/// Body HTML/JSON mentah tidak boleh bocor ke UI.
pub fn sanitize_external_error(raw: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = collapsed.trim_matches(|c| c == '{' || c == '}' || c == '"' || c == ' ');
    if cleaned.chars().count() > 160 {
        let truncated: String = cleaned.chars().take(157).collect();
        format!("{}…", truncated.trim_end())
    } else if cleaned.is_empty() {
        "error tidak dikenal dari server".to_string()
    } else {
        cleaned.to_string()
    }
}

#[cfg(test)]
mod sanitize_tests {
    use super::*;

    #[test]
    fn html_body_never_leaks() {
        let raw = "<!DOCTYPE html> <html class=\"no-js\"><head><title>525</title></head><body>error</body></html>";
        let clean = sanitize_external_error(raw);
        assert!(!clean.contains('<') && !clean.contains('>'));
        assert!(clean.chars().count() <= 160);
    }

    #[test]
    fn long_json_truncated() {
        let raw = format!("{{\"error\":\"{}\"}}", "x".repeat(500));
        assert!(sanitize_external_error(&raw).chars().count() <= 160);
    }

    #[test]
    fn network_error_has_no_invalid_input_label() {
        let e = WalletError::Network("RPC Ethereum tidak merespons (HTTP 525).".into());
        assert!(!e.to_string().contains("Input tidak valid"));
    }
}
