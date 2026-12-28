//! EVM Phase 1: derivasi alamat BIP-44 `m/44'/60'/0'/0/0` yang sama
//! untuk Ethereum, BNB Smart Chain, dan Polygon, plus validasi
//! checksum EIP-55. Signing/gas/history Phase 2-3.

pub mod aa;
pub mod abi;
pub mod eip712;
pub mod tx;

pub use alloy_primitives::U256;
use sha3::{Digest, Keccak256};
use wallet_core::{WalletError, WalletResult};

pub const DERIVATION_PATH: &str = "m/44'/60'/0'/0/0";

/// 20 byte alamat dari public key tak-terkompresi (Keccak-256, 20 byte terakhir).
pub fn address_bytes_from_pubkey_xy(xy: &[u8; 64]) -> [u8; 20] {
    let hash = Keccak256::digest(xy);
    let mut out = [0u8; 20];
    out.copy_from_slice(&hash[12..]);
    out
}

/// Encoding EIP-55 (huruf besar/kecil sebagai checksum).
pub fn to_checksum_address(bytes: &[u8; 20]) -> String {
    let lower = hex::encode(bytes);
    let hash = hex::encode(Keccak256::digest(lower.as_bytes()));
    let mut out = String::from("0x");
    for (i, c) in lower.chars().enumerate() {
        if c.is_ascii_alphabetic() && hash.as_bytes()[i] >= b'8' {
            out.push(c.to_ascii_uppercase());
        } else {
            out.push(c);
        }
    }
    out
}

pub fn address_from_seed(seed: &[u8; 64]) -> WalletResult<String> {
    let key = wallet_crypto::derive_secp256k1(seed, DERIVATION_PATH)?;
    let xy = wallet_crypto::uncompressed_pubkey_xy(&key);
    Ok(to_checksum_address(&address_bytes_from_pubkey_xy(&xy)))
}

/// Validasi alamat kontrak/akun EVM.
/// - Harus `0x` + 40 hex.
/// - Semua huruf kecil/besar diterima (tanpa checksum) dan dinormalisasi.
/// - Campuran besar/kecil harus cocok checksum EIP-55, kalau tidak ditolak
///   (menangkap salah ketik satu huruf).
/// Mengembalikan bentuk checksum.
pub fn validate_evm_address(input: &str) -> WalletResult<String> {
    let trimmed = input.trim();
    let hex_part = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .ok_or_else(|| WalletError::InvalidAddress("harus diawali 0x".into()))?;
    if hex_part.len() != 40 {
        return Err(WalletError::InvalidAddress(format!(
            "panjang hex {} tidak sama dengan 40",
            hex_part.len()
        )));
    }
    if !hex_part.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(WalletError::InvalidAddress(
            "mengandung karakter non-hex".into(),
        ));
    }
    let bytes_vec = hex::decode(hex_part)
        .map_err(|_| WalletError::InvalidAddress("hex tidak valid".into()))?;
    let mut bytes = [0u8; 20];
    bytes.copy_from_slice(&bytes_vec);
    if bytes == [0u8; 20] {
        return Err(WalletError::InvalidAddress(
            "alamat nol tidak boleh dipakai sebagai kontrak".into(),
        ));
    }
    let checksummed = to_checksum_address(&bytes);
    let has_lower = hex_part.chars().any(|c| c.is_ascii_lowercase() && c.is_alphabetic());
    let has_upper = hex_part.chars().any(|c| c.is_ascii_uppercase() && c.is_alphabetic());
    if has_lower && has_upper && trimmed != checksummed {
        return Err(WalletError::InvalidAddress(
            "checksum EIP-55 tidak cocok; kemungkinan salah ketik".into(),
        ));
    }
    Ok(checksummed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_MNEMONIC: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn evm_public_test_vector() {
        let seed = wallet_crypto::mnemonic_to_seed(TEST_MNEMONIC).unwrap();
        assert_eq!(
            address_from_seed(&seed).unwrap(),
            "0x9858EfFD232B4033E47d90003D41EC34EcaEda94"
        );
    }

    #[test]
    fn eip55_official_vectors() {
        // Vektor resmi EIP-55.
        for addr in [
            "0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed",
            "0xfB6916095ca1df60bB79Ce92cE3Ea74c37c5d359",
            "0xdbF03B407c01E7cD3CBea99509d93f8DDDC8C6FB",
            "0xD1220A0cf47c7B9Be7A2E6BA89F429762e7b9aDb",
        ] {
            assert_eq!(validate_evm_address(addr).unwrap(), addr);
            assert_eq!(
                validate_evm_address(&addr.to_lowercase()).unwrap(),
                addr,
                "lowercase harus dinormalisasi ke checksum"
            );
        }
    }

    #[test]
    fn validate_rejects_bad_checksum_and_format() {
        // Satu huruf dibalik kapitalnya dari vektor valid.
        assert!(validate_evm_address("0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAeD").is_err());
        assert!(validate_evm_address("5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed").is_err());
        assert!(validate_evm_address("0x1234").is_err());
        assert!(validate_evm_address("0xZZZZ6053F3E94C9b9A09f33669435E7Ef1BeAed").is_err());
        assert!(validate_evm_address("0x0000000000000000000000000000000000000000").is_err());
    }

    #[test]
    fn usdt_contracts_pass_checksum() {
        for addr in [
            "0x55d398326f99059fF775485246999027B3197955",
            "0xdAC17F958D2ee523a2206206994597C13D831ec7",
            "0xc2132D05D31c914a87C6611C10748AEb04B58e8F",
        ] {
            assert_eq!(validate_evm_address(addr).unwrap(), addr);
        }
    }
}

/// Keccak-256 (dipakai EIP-191/EIP-712).
pub fn keccak256(data: &[u8]) -> [u8; 32] {
    Keccak256::digest(data).into()
}

/// Tandatangani hash 32 byte dengan kunci EVM wallet; signature
/// 65 byte r||s||v (v = 27 + recovery id), format WalletConnect.
pub fn sign_hash(seed: &[u8; 64], hash: &[u8; 32]) -> WalletResult<([u8; 65], String)> {
    let key = wallet_crypto::derive_secp256k1(seed, DERIVATION_PATH)?;
    let (signature, recovery_id) = key
        .sign_prehash_recoverable(hash)
        .map_err(|e| WalletError::Crypto(format!("signing EVM gagal: {e}")))?;
    let mut out = [0u8; 65];
    out[..64].copy_from_slice(&signature.to_bytes());
    out[64] = 27 + recovery_id.to_byte();
    Ok((out, address_from_seed(seed)?))
}

/// Hash EIP-191 `personal_sign`: prefix + panjang desimal + pesan.
pub fn personal_sign_hash(message: &[u8]) -> [u8; 32] {
    let mut data = format!("\x19Ethereum Signed Message:\n{}", message.len()).into_bytes();
    data.extend_from_slice(message);
    keccak256(&data)
}

/// `personal_sign` WalletConnect: kembalikan (signature 0x.., alamat).
pub fn personal_sign(seed: &[u8; 64], message: &[u8]) -> WalletResult<(String, String)> {
    let hash = personal_sign_hash(message);
    let (signature, address) = sign_hash(seed, &hash)?;
    Ok((format!("0x{}", hex::encode(signature)), address))
}

#[cfg(test)]
mod sign_tests {
    use super::*;

    const TEST_MNEMONIC: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn personal_sign_recovers_wallet_address() {
        let seed = wallet_crypto::mnemonic_to_seed(TEST_MNEMONIC).unwrap();
        let (signature, address) = personal_sign(&seed, b"halo nexora").unwrap();
        assert_eq!(address, "0x9858EfFD232B4033E47d90003D41EC34EcaEda94");
        let bytes = hex::decode(signature.strip_prefix("0x").unwrap()).unwrap();
        assert_eq!(bytes.len(), 65);
        assert!(bytes[64] == 27 || bytes[64] == 28);
        // Recovery dari hash EIP-191 menghasilkan kunci wallet yang sama.
        let hash = personal_sign_hash(b"halo nexora");
        let sig = k256::ecdsa::Signature::from_slice(&bytes[..64]).unwrap();
        let recid = k256::ecdsa::RecoveryId::from_byte(bytes[64] - 27).unwrap();
        let recovered =
            k256::ecdsa::VerifyingKey::recover_from_prehash(&hash, &sig, recid).unwrap();
        let key = wallet_crypto::derive_secp256k1(&seed, DERIVATION_PATH).unwrap();
        assert_eq!(recovered, *key.verifying_key());
        // Pesan berbeda -> signature berbeda.
        let (other, _) = personal_sign(&seed, b"halo lain").unwrap();
        assert_ne!(signature, other);
    }

    #[test]
    fn personal_sign_hash_prefix_exact() {
        // Prefix EIP-191 persis: \x19 + "Ethereum Signed Message:\n" + len.
        let manual = keccak256(b"\x19Ethereum Signed Message:\n5hello");
        assert_eq!(personal_sign_hash(b"hello"), manual);
        // Panjang multi-digit.
        let msg = vec![b'a'; 123];
        let mut data = b"\x19Ethereum Signed Message:\n123".to_vec();
        data.extend_from_slice(&msg);
        assert_eq!(personal_sign_hash(&msg), keccak256(&data));
    }
}
