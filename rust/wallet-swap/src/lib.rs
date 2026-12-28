//! Swap Phase 1: hanya validasi request dan matematika slippage
//! integer. TIDAK ada quote, TIDAK ada angka simulasi yang disajikan
//! sebagai harga nyata. Integrasi DEX adalah Phase 5.

use serde::{Deserialize, Serialize};
use wallet_core::{WalletError, WalletResult};

/// Batas slippage maksimum yang boleh dipilih pengguna: 5% (500 bps).
/// Di atas itu hampir selalu kesalahan/serangan sandwich.
pub const MAX_SLIPPAGE_BPS: u32 = 500;
pub const DEFAULT_SLIPPAGE_BPS: u32 = 50;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuoteRequest {
    pub network: String,
    pub token_in: String,
    pub token_out: String,
    /// Jumlah dalam satuan terkecil token (integer, bukan float).
    pub amount_in: u128,
    pub slippage_bps: u32,
}

pub fn validate_quote_request(req: &QuoteRequest) -> WalletResult<()> {
    if wallet_networks::network_by_id(&req.network).is_none() {
        return Err(WalletError::InvalidInput(format!(
            "jaringan '{}' tidak dikenal",
            req.network
        )));
    }
    if req.amount_in == 0 {
        return Err(WalletError::InvalidInput(
            "jumlah swap harus lebih dari 0".into(),
        ));
    }
    if req.token_in.eq_ignore_ascii_case(&req.token_out) {
        return Err(WalletError::InvalidInput(
            "token asal dan tujuan tidak boleh sama".into(),
        ));
    }
    validate_slippage(req.slippage_bps)
}

pub fn validate_slippage(slippage_bps: u32) -> WalletResult<()> {
    if slippage_bps > MAX_SLIPPAGE_BPS {
        return Err(WalletError::InvalidInput(format!(
            "slippage {slippage_bps} bps melebihi batas aman {MAX_SLIPPAGE_BPS} bps (5%)"
        )));
    }
    Ok(())
}

/// Minimum diterima = quoted * (10000 - slippage_bps) / 10000,
/// matematika integer u128 (floor, konservatif untuk pengguna).
pub fn minimum_received(quoted_amount_out: u128, slippage_bps: u32) -> WalletResult<u128> {
    validate_slippage(slippage_bps)?;
    let factor = 10_000u128 - slippage_bps as u128;
    quoted_amount_out
        .checked_mul(factor)
        .map(|v| v / 10_000)
        .ok_or_else(|| WalletError::InvalidInput("jumlah terlalu besar (overflow)".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimum_received_integer_math() {
        assert_eq!(minimum_received(1_000_000, 50).unwrap(), 995_000);
        assert_eq!(minimum_received(1_000_000, 0).unwrap(), 1_000_000);
        assert_eq!(minimum_received(999, 100).unwrap(), 989);
        assert!(minimum_received(1_000, 501).is_err());
        assert!(minimum_received(u128::MAX, 50).is_err());
    }

    #[test]
    fn quote_request_validation() {
        let ok = QuoteRequest {
            network: "bnb".into(),
            token_in: "BNB".into(),
            token_out: "USDT".into(),
            amount_in: 1_000,
            slippage_bps: 50,
        };
        assert!(validate_quote_request(&ok).is_ok());
        let mut bad = ok.clone();
        bad.amount_in = 0;
        assert!(validate_quote_request(&bad).is_err());
        let mut same = ok.clone();
        same.token_out = "bnb".into();
        assert!(validate_quote_request(&same).is_err());
        let mut unknown = ok.clone();
        unknown.network = "jaringan-ngawur".into();
        assert!(validate_quote_request(&unknown).is_err());
    }
}
