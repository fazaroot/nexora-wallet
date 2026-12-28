//! TRON Phase 1: derivasi alamat BIP-44 `m/44'/195'/0'/0/0`,
//! encoding base58check dengan prefix 0x41 (alamat diawali `T`).

use sha2::{Digest, Sha256};
use wallet_core::{WalletError, WalletResult};

pub const DERIVATION_PATH: &str = "m/44'/195'/0'/0/0";

pub fn address_from_seed(seed: &[u8; 64]) -> WalletResult<String> {
    let key = wallet_crypto::derive_secp256k1(seed, DERIVATION_PATH)?;
    let xy = wallet_crypto::uncompressed_pubkey_xy(&key);
    let body20 = wallet_evm::address_bytes_from_pubkey_xy(&xy);
    let mut payload = Vec::with_capacity(21);
    payload.push(0x41);
    payload.extend_from_slice(&body20);
    Ok(base58check_encode(&payload))
}

pub fn base58check_encode(payload: &[u8]) -> String {
    let first = Sha256::digest(payload);
    let second = Sha256::digest(first);
    let mut full = payload.to_vec();
    full.extend_from_slice(&second[..4]);
    bs58::encode(full).into_string()
}

/// Validasi alamat TRON: base58check, payload 21 byte berawalan 0x41,
/// checksum cocok.
pub fn validate_tron_address(input: &str) -> WalletResult<String> {
    let trimmed = input.trim();
    let decoded = bs58::decode(trimmed)
        .into_vec()
        .map_err(|_| WalletError::InvalidAddress("bukan base58 valid".into()))?;
    if decoded.len() != 25 {
        return Err(WalletError::InvalidAddress(format!(
            "hasil decode {} byte, harus 25",
            decoded.len()
        )));
    }
    let (payload, checksum) = decoded.split_at(21);
    if payload[0] != 0x41 {
        return Err(WalletError::InvalidAddress(
            "prefix bukan 0x41 (bukan alamat TRON)".into(),
        ));
    }
    let first = Sha256::digest(payload);
    let second = Sha256::digest(first);
    if checksum != &second[..4] {
        return Err(WalletError::InvalidAddress(
            "checksum base58check tidak cocok".into(),
        ));
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_MNEMONIC: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn tron_public_vector() {
        let seed = wallet_crypto::mnemonic_to_seed(TEST_MNEMONIC).unwrap();
        let addr = address_from_seed(&seed).unwrap();
        assert_eq!(addr, "TUEZSdKsoDHQMeZwihtdoBiN46zxhGWYdH");
        assert!(addr.starts_with('T'));
        assert!(validate_tron_address(&addr).is_ok());
    }

    #[test]
    fn validate_rejects_corrupted_checksum() {
        assert!(validate_tron_address("TUEZSdKsoDHQMeZwihtdoBiN46zxhGWYdJ").is_err());
        assert!(validate_tron_address("0x9858EfFD232B4033E47d90003D41EC34EcaEda94").is_err());
    }
}

/// Tandatangani txID TRON (hash raw_data) dengan kunci derivasi Tron.
/// Signature 65 byte r||s||v (v = 27 + recovery id), hex.
/// Signing lokal; yang dikirim ke TronGrid hanya transaksi bertanda tangan.
pub fn sign_tx_id(seed: &[u8; 64], tx_id_hex: &str) -> WalletResult<String> {
    let tx_id = hex::decode(tx_id_hex.trim())
        .map_err(|_| WalletError::Crypto("txID dari TronGrid bukan hex".into()))?;
    if tx_id.len() != 32 {
        return Err(WalletError::Crypto("txID dari TronGrid bukan 32 byte".into()));
    }
    let key = wallet_crypto::derive_secp256k1(seed, DERIVATION_PATH)?;
    let (signature, recovery_id) = key
        .sign_prehash_recoverable(&tx_id)
        .map_err(|e| WalletError::Crypto(format!("signing TRON gagal: {e}")))?;
    let mut out = signature.to_bytes().to_vec();
    out.push(27 + recovery_id.to_byte());
    Ok(hex::encode(out))
}

#[cfg(test)]
mod sign_tests {
    use super::*;

    #[test]
    fn sign_tx_id_recovers_tron_key() {
        let seed = wallet_crypto::mnemonic_to_seed(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
        )
        .unwrap();
        let tx_id = "ab".repeat(32);
        let sig_hex = sign_tx_id(&seed, &tx_id).unwrap();
        assert_eq!(sig_hex.len(), 130);
        let sig_bytes = hex::decode(&sig_hex).unwrap();
        assert!(sig_bytes[64] == 27 || sig_bytes[64] == 28);
        // Recovery menghasilkan public key kunci Tron yang sama.
        let key = wallet_crypto::derive_secp256k1(&seed, DERIVATION_PATH).unwrap();
        let signature = k256::ecdsa::Signature::from_slice(&sig_bytes[..64]).unwrap();
        let recid = k256::ecdsa::RecoveryId::from_byte(sig_bytes[64] - 27).unwrap();
        let recovered = k256::ecdsa::VerifyingKey::recover_from_prehash(
            &hex::decode(&tx_id).unwrap(),
            &signature,
            recid,
        )
        .unwrap();
        assert_eq!(recovered, *key.verifying_key());
        assert!(sign_tx_id(&seed, "zz").is_err());
    }
}
