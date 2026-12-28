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

// ------------------------------------------------------------- TRC-20

/// Contract USDT TRC-20 resmi di TRON mainnet.
pub const USDT_TRC20_CONTRACT: &str = "TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t";
pub const USDT_TRC20_DECIMALS: u8 = 6;

/// Alamat TRON base58check -> hex 41... (format TronGrid `visible:false`
/// / parameter contract). 
pub fn address_to_hex(address: &str) -> WalletResult<String> {
    validate_tron_address(address)?;
    let decoded = bs58::decode(address.trim())
        .into_vec()
        .map_err(|_| WalletError::InvalidAddress("bukan base58 valid".into()))?;
    Ok(hex::encode(&decoded[..21]))
}

/// Hex 41... -> alamat TRON base58check.
pub fn hex_to_address(hex_text: &str) -> WalletResult<String> {
    let stripped = hex_text.trim().strip_prefix("0x").unwrap_or(hex_text.trim());
    let bytes = hex::decode(stripped)
        .map_err(|_| WalletError::InvalidAddress("hex alamat TRON tidak valid".into()))?;
    if bytes.len() != 21 || bytes[0] != 0x41 {
        return Err(WalletError::InvalidAddress(
            "hex alamat TRON harus 21 byte berawalan 41".into(),
        ));
    }
    Ok(base58check_encode(&bytes))
}

/// Word ABI alamat untuk parameter contract TRC-20: 12 byte nol +
/// 20 byte body alamat (tanpa prefix 0x41).
pub fn address_parameter_word(address: &str) -> WalletResult<[u8; 32]> {
    let hex_text = address_to_hex(address)?;
    let bytes = hex::decode(&hex_text)
        .map_err(|_| WalletError::Crypto("hex alamat TRON rusak".into()))?;
    let mut word = [0u8; 32];
    word[12..].copy_from_slice(&bytes[1..21]);
    Ok(word)
}

/// Parameter hex untuk `transfer(address,uint256)` TronGrid
/// triggerSmartContract (tanpa selector; selector terpisah di
/// `function_selector`).
pub fn transfer_parameter_hex(to: &str, amount_raw: &str) -> WalletResult<String> {
    let word = address_parameter_word(to)?;
    let amount = decimal_to_u256_word(amount_raw)?;
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&word);
    out.extend_from_slice(&amount);
    Ok(hex::encode(out))
}

/// Parameter hex untuk `balanceOf(address)`.
pub fn balance_of_parameter_hex(owner: &str) -> WalletResult<String> {
    Ok(hex::encode(address_parameter_word(owner)?))
}

/// String desimal integer -> word 32 byte big-endian.
pub fn decimal_to_u256_word(decimal: &str) -> WalletResult<[u8; 32]> {
    let text = decimal.trim();
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return Err(WalletError::InvalidInput("jumlah raw harus integer desimal".into()));
    }
    let mut word = [0u8; 32];
    for digit in text.bytes() {
        let mut carry = (digit - b'0') as u32;
        for byte in word.iter_mut().rev() {
            let cur = *byte as u32 * 10 + carry;
            *byte = (cur & 0xff) as u8;
            carry = cur >> 8;
        }
        if carry > 0 {
            return Err(WalletError::InvalidInput("jumlah melebihi 256 bit".into()));
        }
    }
    Ok(word)
}

/// Word 32 byte big-endian (hasil constant call) -> string desimal.
pub fn u256_word_to_decimal(word: &[u8]) -> WalletResult<String> {
    if word.len() != 32 {
        return Err(WalletError::Crypto(format!(
            "word hasil contract {} byte, harus 32",
            word.len()
        )));
    }
    // Bagi berulang dengan 10.
    let mut current = word.to_vec();
    let mut digits = Vec::new();
    loop {
        let mut remainder = 0u32;
        let mut next = vec![0u8; 32];
        for i in 0..32 {
            let cur = remainder * 256 + current[i] as u32;
            next[i] = (cur / 10) as u8;
            remainder = cur % 10;
        }
        digits.push(b'0' + remainder as u8);
        current = next;
        if current.iter().all(|b| *b == 0) {
            break;
        }
    }
    digits.reverse();
    Ok(String::from_utf8(digits).unwrap_or_else(|_| "0".to_string()))
}

#[cfg(test)]
mod trc20_tests {
    use super::*;

    #[test]
    fn usdt_contract_hex_roundtrip() {
        // USDT TRC-20: TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t
        // = 41a614f803b6fd780986a42c78ec9c7f77e6ded13c
        let hex_text = address_to_hex(USDT_TRC20_CONTRACT).unwrap();
        assert_eq!(hex_text, "41a614f803b6fd780986a42c78ec9c7f77e6ded13c");
        assert_eq!(hex_to_address(&hex_text).unwrap(), USDT_TRC20_CONTRACT);
        assert!(validate_tron_address(USDT_TRC20_CONTRACT).is_ok());
    }

    #[test]
    fn transfer_parameter_encoding() {
        let to = "TUEZSdKsoDHQMeZwihtdoBiN46zxhGWYdH";
        let param = transfer_parameter_hex(to, "1500000").unwrap();
        assert_eq!(param.len(), 128);
        // Word alamat: 12 byte nol + body 20 byte (tanpa 41).
        assert_eq!(&param[..24], "000000000000000000000000");
        let body = &address_to_hex(to).unwrap()[2..];
        assert_eq!(&param[24..64], body);
        // Word jumlah: 1500000 = 0x16e360.
        assert_eq!(&param[64..], &format!("{:064x}", 1_500_000u64));
        assert!(transfer_parameter_hex(to, "-5").is_err());
        assert!(transfer_parameter_hex("bukan-alamat", "1").is_err());
    }

    #[test]
    fn u256_word_decimal_roundtrip() {
        for value in ["0", "1", "1500000", "123456789012345678901234567890"] {
            let word = decimal_to_u256_word(value).unwrap();
            assert_eq!(u256_word_to_decimal(&word).unwrap(), value);
        }
        assert!(decimal_to_u256_word(&"9".repeat(100)).is_err());
    }
}
