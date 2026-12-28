//! Solana Phase 1: derivasi alamat SLIP-0010 ed25519 `m/44'/501'/0'/0'`
//! (path yang sama dipakai Phantom/Solflare). Transaksi Phase berikutnya.

use ed25519_dalek::SigningKey;
use wallet_core::{WalletError, WalletResult};

pub const DERIVATION_PATH: &str = "m/44'/501'/0'/0'";

pub fn address_from_seed(seed: &[u8; 64]) -> WalletResult<String> {
    let ed_seed = wallet_crypto::derive_ed25519_seed(seed, DERIVATION_PATH)?;
    let signing = SigningKey::from_bytes(&ed_seed);
    let pubkey = signing.verifying_key().to_bytes();
    Ok(bs58::encode(pubkey).into_string())
}

/// Validasi format alamat Solana: base58 yang ter-decode tepat 32 byte.
pub fn validate_solana_address(input: &str) -> WalletResult<String> {
    let trimmed = input.trim();
    let decoded = bs58::decode(trimmed)
        .into_vec()
        .map_err(|_| WalletError::InvalidAddress("bukan base58 valid".into()))?;
    if decoded.len() != 32 {
        return Err(WalletError::InvalidAddress(format!(
            "hasil decode {} byte, harus 32",
            decoded.len()
        )));
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_MNEMONIC: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn solana_public_vector() {
        let seed = wallet_crypto::mnemonic_to_seed(TEST_MNEMONIC).unwrap();
        let addr = address_from_seed(&seed).unwrap();
        assert_eq!(addr, "HAgk14JpMQLgt6rVgv7cBQFJWFto5Dqxi472uT3DKpqk");
        assert!(validate_solana_address(&addr).is_ok());
    }

    #[test]
    fn validate_rejects_garbage() {
        assert!(validate_solana_address("bukan alamat!!").is_err());
        assert!(validate_solana_address("1111").is_err());
    }
}

/// Bangun + tandatangani transaksi transfer SOL (legacy message).
/// Mengembalikan byte transaksi siap kirim (base64 oleh pemanggil).
pub fn build_transfer_tx(
    seed: &[u8; 64],
    to_address: &str,
    lamports: u64,
    recent_blockhash_base58: &str,
) -> WalletResult<Vec<u8>> {
    if lamports == 0 {
        return Err(WalletError::InvalidInput("jumlah SOL harus lebih dari 0".into()));
    }
    validate_solana_address(to_address)?;
    let ed_seed = wallet_crypto::derive_ed25519_seed(seed, DERIVATION_PATH)?;
    let signing = SigningKey::from_bytes(&ed_seed);
    let from = signing.verifying_key().to_bytes();
    let to_vec = bs58::decode(to_address.trim())
        .into_vec()
        .map_err(|_| WalletError::InvalidAddress("alamat tujuan bukan base58".into()))?;
    let blockhash_vec = bs58::decode(recent_blockhash_base58.trim())
        .into_vec()
        .map_err(|_| WalletError::Crypto("blockhash dari RPC bukan base58".into()))?;
    if blockhash_vec.len() != 32 {
        return Err(WalletError::Crypto("blockhash dari RPC bukan 32 byte".into()));
    }
    // System program id = 32 byte nol.
    let system_program = [0u8; 32];

    // Message legacy: header(1 signer, 0 readonly signed, 1 readonly
    // unsigned=system program), account keys [from, to, system],
    // blockhash, 1 instruksi transfer.
    let mut message = Vec::new();
    message.extend_from_slice(&[1u8, 0, 1]);
    message.push(3); // jumlah account keys (compact-u16, nilai kecil)
    message.extend_from_slice(&from);
    message.extend_from_slice(&to_vec);
    message.extend_from_slice(&system_program);
    message.extend_from_slice(&blockhash_vec);
    message.push(1); // jumlah instruksi
    message.push(2); // program id index = system
    message.push(2); // jumlah account instruksi
    message.extend_from_slice(&[0u8, 1]); // from, to
    // Data instruksi: u32 LE 2 (transfer) + u64 LE lamports.
    let mut data = Vec::new();
    data.extend_from_slice(&2u32.to_le_bytes());
    data.extend_from_slice(&lamports.to_le_bytes());
    message.push(data.len() as u8);
    message.extend_from_slice(&data);

    use ed25519_dalek::Signer;
    let signature = signing.sign(&message);
    let mut tx = Vec::new();
    tx.push(1); // jumlah signature
    tx.extend_from_slice(&signature.to_bytes());
    tx.extend_from_slice(&message);
    Ok(tx)
}

#[cfg(test)]
mod tx_tests {
    use super::*;

    #[test]
    fn transfer_tx_structure_and_signature() {
        let seed = wallet_crypto::mnemonic_to_seed(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
        )
        .unwrap();
        // Blockhash contoh base58 32 byte (semua nol = "111...1").
        let blockhash = bs58::encode([9u8; 32]).into_string();
        let to = "HAgk14JpMQLgt6rVgv7cBQFJWFto5Dqxi472uT3DKpqk";
        let tx = build_transfer_tx(&seed, to, 1_000_000, &blockhash).unwrap();
        assert_eq!(tx[0], 1);
        // 1 + 64 sig + 3 header + 1 count + 96 keys + 32 blockhash
        // + 1 ix count + 1 program + 1 acct count + 2 accts + 1 data len + 12 data
        assert_eq!(tx.len(), 1 + 64 + 3 + 1 + 96 + 32 + 1 + 1 + 1 + 2 + 1 + 12);
        // Verifikasi signature atas message.
        let ed_seed = wallet_crypto::derive_ed25519_seed(&seed, DERIVATION_PATH).unwrap();
        let signing = SigningKey::from_bytes(&ed_seed);
        let signature = ed25519_dalek::Signature::from_bytes(&tx[1..65].try_into().unwrap());
        use ed25519_dalek::Verifier;
        assert!(signing.verifying_key().verify(&tx[65..], &signature).is_ok());
        assert!(build_transfer_tx(&seed, to, 0, &blockhash).is_err());
        assert!(build_transfer_tx(&seed, "alamat-ngawur", 1, &blockhash).is_err());
    }
}
