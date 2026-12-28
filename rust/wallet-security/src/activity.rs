//! Logika murni anti-drain dari kasus dust/spam + drain:
//! - klasifikasi transaksi terima sangat kecil (dust) dari pengirim
//!   tak dikenal, dan
//! - deteksi saldo keluar besar yang tidak dimulai dari aplikasi.
//!
//! Keduanya tidak mengarang: tanpa alamat pengirim / tanpa observasi
//! saldo sebelumnya, hasilnya "tidak ditandai".

use serde::{Deserialize, Serialize};

/// Bandingkan dua integer desimal non-negatif sebagai string.
pub fn cmp_decimal(a: &str, b: &str) -> std::cmp::Ordering {
    let a = a.trim().trim_start_matches('0');
    let b = b.trim().trim_start_matches('0');
    let a = if a.is_empty() { "0" } else { a };
    let b = if b.is_empty() { "0" } else { b };
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// a - b untuk integer desimal non-negatif; None bila a < b / tidak valid.
pub fn sub_decimal(a: &str, b: &str) -> Option<String> {
    if !a.chars().all(|c| c.is_ascii_digit()) || !b.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if cmp_decimal(a, b) == std::cmp::Ordering::Less {
        return None;
    }
    let a_digits: Vec<i32> = a.chars().map(|c| c as i32 - '0' as i32).collect();
    let b_digits: Vec<i32> = b.chars().map(|c| c as i32 - '0' as i32).collect();
    let mut out = vec![0i32; a_digits.len()];
    let mut borrow = 0i32;
    for i in (0..a_digits.len()).rev() {
        let b_digit = if i + b_digits.len() >= a_digits.len() {
            b_digits[i + b_digits.len() - a_digits.len()]
        } else {
            0
        };
        let mut value = a_digits[i] - borrow - b_digit;
        if value < 0 {
            value += 10;
            borrow = 1;
        } else {
            borrow = 0;
        }
        out[i] = value;
    }
    let text: String = out.iter().map(|d| char::from_digit(*d as u32, 10).unwrap()).collect();
    let trimmed = text.trim_start_matches('0');
    Some(if trimmed.is_empty() { "0".to_string() } else { trimmed.to_string() })
}

fn pow10(exp: u32) -> String {
    let mut out = String::from("1");
    for _ in 0..exp {
        out.push('0');
    }
    out
}

/// Ambang dust dalam satuan terkecil (raw). Di bawah ini = dust.
pub fn dust_threshold_raw(symbol: &str, decimals: u8) -> String {
    match symbol.to_uppercase().as_str() {
        // BTC/LTC: < 1000 satoshi.
        "BTC" | "LTC" => "1000".to_string(),
        // TRX < 0.01 TRX; USDT < 0.01 USDT (desimal mengikuti token).
        "TRX" | "USDT" | "USDC" => {
            if decimals >= 2 {
                pow10((decimals - 2) as u32)
            } else {
                "1".to_string()
            }
        }
        // Native EVM sangat kecil: < 0.00001 ETH/BNB/POL.
        "ETH" | "BNB" | "POL" | "MATIC" => pow10(13),
        // SOL < 0.0001 SOL.
        "SOL" => "100000".to_string(),
        // Token generik: < 0.01 unit.
        _ => {
            if decimals >= 2 {
                pow10((decimals - 2) as u32)
            } else {
                "1".to_string()
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DustClassification {
    pub is_dust: bool,
    pub spam_label: Option<String>,
}

impl DustClassification {
    pub fn not_dust() -> Self {
        DustClassification { is_dust: false, spam_label: None }
    }
}

/// Tandai dust hanya bila SEMUA fakta ada: arah terima, alamat
/// pengirim diketahui, pengirim bukan kontak/alamat sendiri, dan
/// jumlah raw di bawah ambang aset. Riwayat lokal tanpa `from`
/// tidak pernah ditandai (tidak mengarang pengirim).
pub fn classify_dust(
    symbol: &str,
    decimals: u8,
    direction: &str,
    amount_raw: Option<&str>,
    from_address: Option<&str>,
    known_addresses: &[String],
) -> DustClassification {
    let direction = direction.trim().to_lowercase();
    if direction != "in" && direction != "receive" && direction != "received" {
        return DustClassification::not_dust();
    }
    let Some(from) = from_address.map(|f| f.trim()).filter(|f| !f.is_empty()) else {
        return DustClassification::not_dust();
    };
    if known_addresses
        .iter()
        .any(|known| known.trim().eq_ignore_ascii_case(from))
    {
        return DustClassification::not_dust();
    }
    let Some(amount) = amount_raw.map(|a| a.trim()).filter(|a| !a.is_empty()) else {
        return DustClassification::not_dust();
    };
    if !amount.chars().all(|c| c.is_ascii_digit()) || amount == "0" {
        return DustClassification::not_dust();
    }
    if cmp_decimal(amount, &dust_threshold_raw(symbol, decimals))
        == std::cmp::Ordering::Less
    {
        DustClassification {
            is_dust: true,
            spam_label: Some(
                "Kemungkinan dust/spam: terima sangat kecil dari pengirim tak dikenal. \
                 Abaikan, jangan klik tautan atau berinteraksi dengan pengirimnya."
                    .to_string(),
            ),
        }
    } else {
        DustClassification::not_dust()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnusualOutflow {
    pub delta_raw: String,
    pub delta_percent: f64,
}

/// Minimum saldo keluar agar layak banner (di bawah ini hanya fee/dust).
fn unusual_min_delta_raw(symbol: &str, decimals: u8) -> String {
    match symbol.to_uppercase().as_str() {
        "BTC" | "LTC" => "10000".to_string(), // 0.0001 BTC/LTC
        "ETH" | "BNB" | "POL" | "MATIC" => pow10(15), // 0.001 native
        "SOL" => "10000000".to_string(),      // 0.01 SOL
        // TRX/USDT/token generik: 1 unit penuh.
        _ => pow10(decimals as u32),
    }
}

/// Deteksi saldo keluar besar yang tidak dimulai dari aplikasi.
///
/// Syarat semua terpenuhi agar tidak mengarang:
/// - ada observasi sebelumnya yang umurnya diketahui dan <= 7 hari,
/// - saldo turun >= 50% dari sebelumnya,
/// - delta di atas minimum aset (bukan fee/dust),
/// - tidak ada transaksi lokal keluar/swap/revoke baru-baru ini di
///   jaringan yang sama (pemanggil yang memeriksa riwayat lokal).
pub fn detect_unusual_outflow(
    symbol: &str,
    decimals: u8,
    previous_raw: &str,
    current_raw: &str,
    previous_age_secs: Option<u64>,
    has_recent_local_outgoing_tx: bool,
) -> Option<UnusualOutflow> {
    if has_recent_local_outgoing_tx {
        return None;
    }
    let age = previous_age_secs?;
    if age > 7 * 24 * 3600 {
        return None;
    }
    if previous_raw == "0" || previous_raw.is_empty() {
        return None;
    }
    let delta = sub_decimal(previous_raw, current_raw)?;
    if delta == "0" {
        return None;
    }
    if cmp_decimal(&delta, &unusual_min_delta_raw(symbol, decimals))
        == std::cmp::Ordering::Less
    {
        return None;
    }
    let previous_f: f64 = previous_raw.parse().ok()?;
    let delta_f: f64 = delta.parse().ok()?;
    if previous_f <= 0.0 {
        return None;
    }
    let percent = delta_f / previous_f * 100.0;
    if percent < 50.0 {
        return None;
    }
    Some(UnusualOutflow { delta_raw: delta, delta_percent: percent })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_arithmetic() {
        assert_eq!(sub_decimal("1000", "1").as_deref(), Some("999"));
        assert_eq!(sub_decimal("1000000000000000000", "1").as_deref(), Some("999999999999999999"));
        assert_eq!(sub_decimal("5", "9"), None);
        assert_eq!(cmp_decimal("0010", "9"), std::cmp::Ordering::Greater);
    }

    #[test]
    fn dust_thresholds_per_asset() {
        let known: Vec<String> = vec![];
        // TRX 0.001 dari orang asing = dust; 0.01 persis bukan (< ambang).
        assert!(classify_dust("TRX", 6, "in", Some("1000"), Some("TAsing"), &known).is_dust);
        assert!(!classify_dust("TRX", 6, "in", Some("10000"), Some("TAsing"), &known).is_dust);
        // USDT TRC-20 0.001 dan USDT BEP-20 (18 desimal) 0.001.
        assert!(classify_dust("USDT", 6, "in", Some("1000"), Some("TAsing"), &known).is_dust);
        assert!(classify_dust("USDT", 18, "in", Some("1000000000000000"), Some("0xasing"), &known).is_dust);
        assert!(!classify_dust("USDT", 18, "in", Some("1000000000000000000"), Some("0xasing"), &known).is_dust);
        // BTC/LTC < 1000 sat.
        assert!(classify_dust("BTC", 8, "in", Some("999"), Some("bc1qasing"), &known).is_dust);
        assert!(!classify_dust("BTC", 8, "in", Some("1000"), Some("bc1qasing"), &known).is_dust);
        // Native EVM sangat kecil.
        assert!(classify_dust("ETH", 18, "in", Some("1000000000000"), Some("0xasing"), &known).is_dust);
        assert!(!classify_dust("ETH", 18, "in", Some("10000000000000000"), Some("0xasing"), &known).is_dust);
        let dust = classify_dust("TRX", 6, "in", Some("1"), Some("TAsing"), &known);
        assert!(dust.spam_label.unwrap().contains("dust/spam"));
    }

    #[test]
    fn dust_never_invented_without_sender_or_for_known_sender() {
        // Riwayat lokal tanpa from: jangan tandai.
        assert!(!classify_dust("TRX", 6, "in", Some("1"), None, &[]).is_dust);
        assert!(!classify_dust("TRX", 6, "in", Some("1"), Some(""), &[]).is_dust);
        // Pengirim kontak / alamat sendiri.
        let known = vec!["TBudi".to_string(), "TSayaSendiri".to_string()];
        assert!(!classify_dust("TRX", 6, "in", Some("1"), Some("tbudi"), &known).is_dust);
        // Arah keluar / chain tanpa arah jelas bukan dust terima.
        assert!(!classify_dust("TRX", 6, "out", Some("1"), Some("TAsing"), &[]).is_dust);
        assert!(!classify_dust("TRX", 6, "chain", Some("1"), Some("TAsing"), &[]).is_dust);
        // Tanpa jumlah raw tidak ditandai.
        assert!(!classify_dust("TRX", 6, "in", None, Some("TAsing"), &[]).is_dust);
    }

    #[test]
    fn unusual_outflow_detection() {
        // Keluar 90% USDT tanpa tx lokal: terdeteksi.
        let found = detect_unusual_outflow("USDT", 6, "100000000", "10000000", Some(3600), false)
            .unwrap();
        assert_eq!(found.delta_raw, "90000000");
        assert!((found.delta_percent - 90.0).abs() < 0.01);
        // Ada tx lokal keluar baru-baru ini: dijelaskan aplikasi sendiri.
        assert!(detect_unusual_outflow("USDT", 6, "100000000", "10000000", Some(3600), true).is_none());
        // Turun kecil (fee): bukan.
        assert!(detect_unusual_outflow("TRX", 6, "100000000", "99000000", Some(3600), false).is_none());
        // Turun 40%: di bawah ambang 50%.
        assert!(detect_unusual_outflow("USDT", 6, "100000000", "60000000", Some(3600), false).is_none());
        // Observasi lama / umur tak diketahui: data tidak cukup.
        assert!(detect_unusual_outflow("USDT", 6, "100000000", "0", Some(8 * 24 * 3600), false).is_none());
        assert!(detect_unusual_outflow("USDT", 6, "100000000", "0", None, false).is_none());
        // Saldo naik / tetap: bukan.
        assert!(detect_unusual_outflow("ETH", 18, "1000000000000000000", "2000000000000000000", Some(60), false).is_none());
        // Delta di bawah minimum aset walau 100% (saldo debu habis).
        assert!(detect_unusual_outflow("USDT", 6, "500000", "0", Some(60), false).is_none());
    }
}
