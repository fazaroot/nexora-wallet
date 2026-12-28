//! Bitcoin Phase 1: derivasi alamat BIP-84 Native SegWit (P2WPKH).
//! UTXO, konstruksi transaksi, dan signing adalah Phase 2 — belum ada
//! dan tidak diklaim ada.

pub mod tx;

use bech32::{segwit, Hrp};
use ripemd::{Digest as _, Ripemd160};
use sha2::Sha256;
use wallet_core::{WalletError, WalletResult};

pub const DERIVATION_PATH: &str = "m/84'/0'/0'/0/0";

/// HASH160 = RIPEMD160(SHA256(pubkey terkompresi)).
pub fn hash160(pubkey_compressed: &[u8; 33]) -> [u8; 20] {
    let sha = Sha256::digest(pubkey_compressed);
    let ripe = Ripemd160::digest(sha);
    let mut out = [0u8; 20];
    out.copy_from_slice(&ripe);
    out
}

/// Alamat P2WPKH bech32 dari HASH160 dengan HRP tertentu
/// (`bc` Bitcoin, `ltc` Litecoin — dipakai ulang wallet-litecoin).
pub fn p2wpkh_address(hrp: &str, program: &[u8; 20]) -> WalletResult<String> {
    let hrp = Hrp::parse(hrp)
        .map_err(|e| WalletError::Crypto(format!("HRP bech32 tidak valid: {e}")))?;
    segwit::encode(hrp, segwit::VERSION_0, program)
        .map_err(|e| WalletError::Crypto(format!("encoding bech32 gagal: {e}")))
}

pub fn address_from_seed(seed: &[u8; 64]) -> WalletResult<String> {
    let key = wallet_crypto::derive_secp256k1(seed, DERIVATION_PATH)?;
    let pubkey = wallet_crypto::compressed_pubkey(&key);
    p2wpkh_address("bc", &hash160(&pubkey))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_MNEMONIC: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn bip84_public_test_vector() {
        // Vektor publik BIP-84 untuk mnemonic uji di atas.
        let seed = wallet_crypto::mnemonic_to_seed(TEST_MNEMONIC).unwrap();
        assert_eq!(
            address_from_seed(&seed).unwrap(),
            "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu"
        );
    }

    #[test]
    fn address_is_bech32_v0() {
        let seed = wallet_crypto::mnemonic_to_seed(TEST_MNEMONIC).unwrap();
        let addr = address_from_seed(&seed).unwrap();
        assert!(addr.starts_with("bc1q"));
        assert_eq!(addr.len(), 42);
    }
}

/// Decode alamat bech32 P2WPKH (bc1q/ltc1q) ke program 20 byte.
/// Menolak HRP lain, witness version selain 0, dan program bukan 20 byte.
pub fn decode_p2wpkh(hrp_expected: &str, address: &str) -> WalletResult<[u8; 20]> {
    let (hrp, version, program) = segwit::decode(address.trim())
        .map_err(|_| WalletError::InvalidAddress("bukan alamat bech32 SegWit valid".into()))?;
    if hrp.as_str() != hrp_expected {
        return Err(WalletError::InvalidAddress(format!(
            "HRP '{}' tidak cocok, harus '{hrp_expected}' (periksa jaringan tujuan)",
            hrp.as_str()
        )));
    }
    if version != segwit::VERSION_0 {
        return Err(WalletError::InvalidAddress(
            "hanya alamat Native SegWit v0 (bc1q/ltc1q) yang didukung untuk kirim".into(),
        ));
    }
    if program.len() != 20 {
        return Err(WalletError::InvalidAddress(format!(
            "program witness {} byte, harus 20 (P2WPKH)",
            program.len()
        )));
    }
    let mut out = [0u8; 20];
    out.copy_from_slice(&program);
    Ok(out)
}
