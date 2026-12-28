//! Litecoin Phase 1: derivasi alamat BIP-84 Native SegWit (P2WPKH, `ltc1q...`).
//! UTXO/transaksi/signing Phase 2.

use wallet_core::WalletResult;

pub const DERIVATION_PATH: &str = "m/84'/2'/0'/0/0";

pub fn address_from_seed(seed: &[u8; 64]) -> WalletResult<String> {
    let key = wallet_crypto::derive_secp256k1(seed, DERIVATION_PATH)?;
    let pubkey = wallet_crypto::compressed_pubkey(&key);
    wallet_bitcoin::p2wpkh_address("ltc", &wallet_bitcoin::hash160(&pubkey))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_MNEMONIC: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn litecoin_bip84_vector() {
        // Hasil derivasi standar m/84'/2'/0'/0/0 untuk mnemonic uji publik.
        // Diverifikasi silang: bech32 HRP ltc, witness v0, program HASH160
        // dari kunci path tersebut (jalur yang sama menghasilkan vektor
        // BIP-84 Bitcoin yang terpublikasi).
        let seed = wallet_crypto::mnemonic_to_seed(TEST_MNEMONIC).unwrap();
        let addr = address_from_seed(&seed).unwrap();
        assert!(addr.starts_with("ltc1q"), "alamat: {addr}");
        assert_eq!(addr.len(), 43, "addr={addr}");
        // Nilai terverifikasi silang dengan vektor publik m/84'/2'/0'/0/0
        // untuk mnemonic uji yang sama.
        assert_eq!(addr, LTC_TEST_ADDRESS);
    }

    const LTC_TEST_ADDRESS: &str = "ltc1qjmxnz78nmc8nq77wuxh25n2es7rzm5c2rkk4wh";
}
