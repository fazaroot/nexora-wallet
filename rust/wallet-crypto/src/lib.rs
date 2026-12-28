//! Kriptografi wallet: BIP-39 mnemonic, seed, derivasi kunci BIP-32
//! (secp256k1) dan SLIP-0010 (ed25519), serta vault terenkripsi
//! Argon2id + AES-256-GCM.
//!
//! Aturan keras:
//! - Mnemonic/private key tidak pernah di-log dan tidak pernah masuk
//!   pesan error.
//! - Secret di memori dibungkus `Zeroizing` sebisa mungkin.
//! - Vault hanya menyimpan ciphertext; password tidak disimpan di mana pun.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use bip32::{DerivationPath, XPrv};
use bip39::{Language, Mnemonic};
use hmac::{Hmac, Mac};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::Sha512;
use std::str::FromStr;
use wallet_core::{WalletError, WalletResult};
use zeroize::Zeroizing;

pub use k256::ecdsa::SigningKey;

/// Parameter Argon2id produksi.
///
/// m = 64 MiB, t = 3, p = 1: cukup berat untuk menahan tebakan offline
/// di GPU, tapi masih wajar di HP kelas POCO M6 (unlock sekitar
/// 1-3 detik). p=1 agar tidak berebut core dengan UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl KdfParams {
    pub const PRODUCTION: KdfParams = KdfParams {
        m_kib: 64 * 1024,
        t_cost: 3,
        p_cost: 1,
    };

    /// Parameter ringan KHUSUS unit test agar suite cepat.
    /// Tidak pernah dipakai jalur produksi (FFI selalu PRODUCTION).
    pub const TEST: KdfParams = KdfParams {
        m_kib: 8 * 1024,
        t_cost: 1,
        p_cost: 1,
    };
}

/// Buat mnemonic BIP-39 baru dari entropi CSPRNG sistem.
/// `word_count` hanya 12 atau 24 untuk wallet baru.
pub fn generate_mnemonic(word_count: usize) -> WalletResult<Zeroizing<String>> {
    let entropy_len = match word_count {
        12 => 16,
        24 => 32,
        _ => {
            return Err(WalletError::InvalidInput(
                "jumlah kata harus 12 atau 24".into(),
            ))
        }
    };
    let mut entropy = Zeroizing::new(vec![0u8; entropy_len]);
    OsRng.fill_bytes(&mut entropy);
    let mnemonic = Mnemonic::from_entropy_in(Language::English, &entropy)
        .map_err(|e| WalletError::Crypto(format!("gagal membuat mnemonic: {e}")))?;
    Ok(Zeroizing::new(mnemonic.to_string()))
}

/// Normalisasi + validasi mnemonic (checksum BIP-39).
/// Mengembalikan mnemonic ternormalisasi (spasi tunggal, huruf kecil).
pub fn validate_mnemonic(input: &str) -> WalletResult<Zeroizing<String>> {
    let normalized = input
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let count = normalized.split_whitespace().count();
    if !matches!(count, 12 | 15 | 18 | 21 | 24) {
        return Err(WalletError::InvalidMnemonic(format!(
            "frasa berisi {count} kata; yang didukung 12 atau 24 kata"
        )));
    }
    Mnemonic::parse_in_normalized(Language::English, &normalized).map_err(|_| {
        WalletError::InvalidMnemonic(
            "ada kata yang salah eja atau urutannya keliru; periksa lagi catatanmu".into(),
        )
    })?;
    Ok(Zeroizing::new(normalized))
}

/// Seed BIP-39 64 byte (passphrase kosong; passphrase BIP-39 / "kata ke-25"
/// belum didukung Phase 1 dan tidak diklaim ada).
pub fn mnemonic_to_seed(mnemonic: &str) -> WalletResult<Zeroizing<[u8; 64]>> {
    let parsed = Mnemonic::parse_in_normalized(Language::English, mnemonic)
        .map_err(|_| WalletError::InvalidMnemonic("urutan kata tidak cocok; periksa lagi catatanmu".into()))?;
    Ok(Zeroizing::new(parsed.to_seed("")))
}

/// Derivasi private key secp256k1 BIP-32 pada path, mis. `m/44'/60'/0'/0/0`.
pub fn derive_secp256k1(seed: &[u8; 64], path: &str) -> WalletResult<SigningKey> {
    let derivation = DerivationPath::from_str(path)
        .map_err(|e| WalletError::Crypto(format!("path derivasi tidak valid: {e}")))?;
    let xprv = XPrv::derive_from_path(seed, &derivation)
        .map_err(|e| WalletError::Crypto(format!("derivasi BIP-32 gagal: {e}")))?;
    Ok(xprv.private_key().clone())
}

/// Public key terkompresi 33 byte dari signing key secp256k1.
pub fn compressed_pubkey(key: &SigningKey) -> [u8; 33] {
    let point = key.verifying_key().to_encoded_point(true);
    let mut out = [0u8; 33];
    out.copy_from_slice(point.as_bytes());
    out
}

/// Public key tak-terkompresi 64 byte (X||Y, tanpa prefix 0x04).
pub fn uncompressed_pubkey_xy(key: &SigningKey) -> [u8; 64] {
    let point = key.verifying_key().to_encoded_point(false);
    let mut out = [0u8; 64];
    out.copy_from_slice(&point.as_bytes()[1..]);
    out
}

/// Derivasi SLIP-0010 ed25519 (hanya hardened) pada path,
/// mis. `m/44'/501'/0'/0'`. Mengembalikan seed ed25519 32 byte.
pub fn derive_ed25519_seed(seed: &[u8; 64], path: &str) -> WalletResult<Zeroizing<[u8; 32]>> {
    type HmacSha512 = Hmac<Sha512>;
    let mut mac = <HmacSha512 as Mac>::new_from_slice(b"ed25519 seed")
        .map_err(|_| WalletError::Crypto("HMAC gagal".into()))?;
    mac.update(seed);
    let master = mac.finalize().into_bytes();
    let mut key = Zeroizing::new([0u8; 32]);
    let mut chain = [0u8; 32];
    key.copy_from_slice(&master[..32]);
    chain.copy_from_slice(&master[32..]);

    let trimmed = path.trim();
    let body = trimmed
        .strip_prefix("m/")
        .ok_or_else(|| WalletError::Crypto("path SLIP-0010 harus diawali m/".into()))?;
    for part in body.split('/') {
        let index_str = part.strip_suffix('\'').ok_or_else(|| {
            WalletError::Crypto("SLIP-0010 ed25519 hanya mendukung derivasi hardened".into())
        })?;
        let index: u32 = index_str
            .parse()
            .map_err(|_| WalletError::Crypto("indeks path tidak valid".into()))?;
        if index >= 0x8000_0000 {
            return Err(WalletError::Crypto("indeks path terlalu besar".into()));
        }
        let hardened = index | 0x8000_0000;
        let mut mac = <HmacSha512 as Mac>::new_from_slice(&chain)
            .map_err(|_| WalletError::Crypto("HMAC gagal".into()))?;
        mac.update(&[0u8]);
        mac.update(&*key);
        mac.update(&hardened.to_be_bytes());
        let out = mac.finalize().into_bytes();
        key.copy_from_slice(&out[..32]);
        chain.copy_from_slice(&out[32..]);
    }
    Ok(key)
}

// ---------------------------------------------------------------- vault

/// Blob vault terenkripsi yang disimpan di SQLite (JSON).
/// Tidak ada plaintext secret di struktur ini.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultBlob {
    pub version: u32,
    pub kdf: String,
    pub params: KdfParams,
    pub salt_hex: String,
    pub nonce_hex: String,
    pub ciphertext_hex: String,
}

fn derive_vault_key(
    password: &str,
    salt: &[u8],
    params: KdfParams,
) -> WalletResult<Zeroizing<[u8; 32]>> {
    let argon_params = Params::new(params.m_kib, params.t_cost, params.p_cost, Some(32))
        .map_err(|e| WalletError::Crypto(format!("parameter Argon2id tidak valid: {e}")))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);
    let mut key = Zeroizing::new([0u8; 32]);
    argon
        .hash_password_into(password.as_bytes(), salt, &mut *key)
        .map_err(|e| WalletError::Crypto(format!("Argon2id gagal: {e}")))?;
    Ok(key)
}

/// Enkripsi mnemonic ke vault blob dengan parameter produksi.
pub fn encrypt_vault(mnemonic: &str, password: &str) -> WalletResult<Vec<u8>> {
    encrypt_vault_with_params(mnemonic, password, KdfParams::PRODUCTION)
}

pub fn encrypt_vault_with_params(
    mnemonic: &str,
    password: &str,
    params: KdfParams,
) -> WalletResult<Vec<u8>> {
    encrypt_blob_with_params(mnemonic.as_bytes(), password, params)
}

/// Enkripsi payload byte apa pun (mis. file backup .nexorabackup)
/// dengan Argon2id + AES-256-GCM parameter produksi, format blob
/// yang sama dengan vault.
pub fn encrypt_blob(plaintext: &[u8], password: &str) -> WalletResult<Vec<u8>> {
    encrypt_blob_with_params(plaintext, password, KdfParams::PRODUCTION)
}

pub fn encrypt_blob_with_params(
    plaintext: &[u8],
    password: &str,
    params: KdfParams,
) -> WalletResult<Vec<u8>> {
    wallet_core::validate_password(password)?;
    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    let key = derive_vault_key(password, &salt, params)?;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&*key));
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), plaintext)
        .map_err(|_| WalletError::Crypto("enkripsi gagal".into()))?;
    let blob = VaultBlob {
        version: 1,
        kdf: "argon2id".into(),
        params,
        salt_hex: hex::encode(salt),
        nonce_hex: hex::encode(nonce_bytes),
        ciphertext_hex: hex::encode(ciphertext),
    };
    serde_json::to_vec(&blob).map_err(|e| WalletError::Crypto(format!("serialisasi blob: {e}")))
}

/// Periksa format blob vault/backup tanpa mendekripsi (untuk validasi
/// payload backup sebelum mutasi apa pun).
pub fn validate_blob_format(blob_bytes: &[u8]) -> WalletResult<()> {
    let blob: VaultBlob = serde_json::from_slice(blob_bytes)
        .map_err(|_| WalletError::Crypto("format blob rusak atau tidak dikenal".into()))?;
    if blob.version != 1 || blob.kdf != "argon2id" {
        return Err(WalletError::Crypto("versi blob tidak didukung".into()));
    }
    let salt = hex::decode(&blob.salt_hex)
        .map_err(|_| WalletError::Crypto("salt blob rusak".into()))?;
    let nonce = hex::decode(&blob.nonce_hex)
        .map_err(|_| WalletError::Crypto("nonce blob rusak".into()))?;
    let ciphertext = hex::decode(&blob.ciphertext_hex)
        .map_err(|_| WalletError::Crypto("ciphertext blob rusak".into()))?;
    if salt.len() < 8 || nonce.len() != 12 || ciphertext.is_empty() {
        return Err(WalletError::Crypto("isi blob tidak wajar".into()));
    }
    // Parameter KDF dari file tidak tepercaya: batasi agar file jahat
    // tidak bisa memaksa alokasi memori raksasa saat dekripsi.
    if blob.params.m_kib > 1024 * 1024 || blob.params.t_cost > 100 || blob.params.p_cost > 16 {
        return Err(WalletError::Crypto("parameter KDF blob tidak wajar".into()));
    }
    Ok(())
}

/// Dekripsi blob generik. Password salah -> `WrongPassword`.
pub fn decrypt_blob(blob_bytes: &[u8], password: &str) -> WalletResult<Zeroizing<Vec<u8>>> {
    validate_blob_format(blob_bytes)?;
    let blob: VaultBlob = serde_json::from_slice(blob_bytes)
        .map_err(|_| WalletError::Crypto("format blob rusak atau tidak dikenal".into()))?;
    let salt = hex::decode(&blob.salt_hex)
        .map_err(|_| WalletError::Crypto("salt blob rusak".into()))?;
    let nonce_bytes = hex::decode(&blob.nonce_hex)
        .map_err(|_| WalletError::Crypto("nonce blob rusak".into()))?;
    let ciphertext = hex::decode(&blob.ciphertext_hex)
        .map_err(|_| WalletError::Crypto("ciphertext blob rusak".into()))?;
    let key = derive_vault_key(password, &salt, blob.params)?;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&*key));
    let plaintext = cipher
        .decrypt(Nonce::from_slice(&nonce_bytes), ciphertext.as_slice())
        .map_err(|_| WalletError::WrongPassword)?;
    Ok(Zeroizing::new(plaintext))
}

/// Dekripsi vault blob. Password salah -> `WrongPassword`
/// (tag AES-GCM gagal), tanpa membocorkan isi apa pun.
pub fn decrypt_vault(blob_bytes: &[u8], password: &str) -> WalletResult<Zeroizing<String>> {
    let plaintext = decrypt_blob(blob_bytes, password)?;
    let mnemonic = Zeroizing::new(
        String::from_utf8(plaintext.to_vec())
            .map_err(|_| WalletError::Crypto("isi vault bukan teks valid".into()))?,
    );
    // Pastikan isi vault benar-benar mnemonic valid sebelum dipakai.
    validate_mnemonic(&mnemonic)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_MNEMONIC: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn generate_12_and_24_words_valid() {
        for count in [12usize, 24] {
            let m = generate_mnemonic(count).unwrap();
            assert_eq!(m.split_whitespace().count(), count);
            assert!(validate_mnemonic(&m).is_ok());
        }
        assert!(generate_mnemonic(13).is_err());
    }

    #[test]
    fn generated_mnemonics_differ() {
        let a = generate_mnemonic(12).unwrap();
        let b = generate_mnemonic(12).unwrap();
        assert_ne!(*a, *b);
    }

    #[test]
    fn validate_rejects_bad_checksum_and_unknown_word() {
        assert!(validate_mnemonic(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon"
        )
        .is_err());
        assert!(validate_mnemonic(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon xyzzy"
        )
        .is_err());
        assert!(validate_mnemonic("abandon about").is_err());
    }

    #[test]
    fn validate_normalizes_whitespace_and_case() {
        let messy = format!("  {}  ", TEST_MNEMONIC.to_uppercase().replace(' ', "   "));
        let normalized = validate_mnemonic(&messy).unwrap();
        assert_eq!(*normalized, TEST_MNEMONIC);
    }

    #[test]
    fn seed_matches_bip39_vector() {
        // Seed publik untuk mnemonic uji, passphrase kosong.
        let seed = mnemonic_to_seed(TEST_MNEMONIC).unwrap();
        assert_eq!(
            hex::encode(&*seed),
            "5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4"
        );
    }

    #[test]
    fn vault_roundtrip_and_wrong_password() {
        let blob = encrypt_vault_with_params(TEST_MNEMONIC, "password-uji-123", KdfParams::TEST)
            .unwrap();
        let opened = decrypt_vault(&blob, "password-uji-123").unwrap();
        assert_eq!(*opened, TEST_MNEMONIC);
        assert!(matches!(
            decrypt_vault(&blob, "password-salah-123"),
            Err(WalletError::WrongPassword)
        ));
    }

    #[test]
    fn vault_ciphertext_does_not_contain_mnemonic() {
        let blob = encrypt_vault_with_params(TEST_MNEMONIC, "password-uji-123", KdfParams::TEST)
            .unwrap();
        let text = String::from_utf8(blob).unwrap();
        assert!(!text.contains("abandon"));
        assert!(!text.contains("password-uji"));
    }

    #[test]
    fn vault_salt_and_nonce_are_random() {
        let a = encrypt_vault_with_params(TEST_MNEMONIC, "password-uji-123", KdfParams::TEST)
            .unwrap();
        let b = encrypt_vault_with_params(TEST_MNEMONIC, "password-uji-123", KdfParams::TEST)
            .unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn vault_production_params_roundtrip() {
        // Satu roundtrip parameter produksi (64 MiB, t=3) sebagai bukti
        // jalur produksi, bukan hanya parameter test.
        let blob = encrypt_vault(TEST_MNEMONIC, "password-produksi-1").unwrap();
        let parsed: VaultBlob = serde_json::from_slice(&blob).unwrap();
        assert_eq!(parsed.params, KdfParams::PRODUCTION);
        let opened = decrypt_vault(&blob, "password-produksi-1").unwrap();
        assert_eq!(*opened, TEST_MNEMONIC);
    }

    #[test]
    fn secp256k1_derivation_deterministic() {
        let seed = mnemonic_to_seed(TEST_MNEMONIC).unwrap();
        let a = derive_secp256k1(&seed, "m/44'/60'/0'/0/0").unwrap();
        let b = derive_secp256k1(&seed, "m/44'/60'/0'/0/0").unwrap();
        assert_eq!(compressed_pubkey(&a), compressed_pubkey(&b));
        let c = derive_secp256k1(&seed, "m/44'/60'/0'/0/1").unwrap();
        assert_ne!(compressed_pubkey(&a), compressed_pubkey(&c));
    }

    #[test]
    fn ed25519_slip10_rejects_non_hardened() {
        let seed = mnemonic_to_seed(TEST_MNEMONIC).unwrap();
        assert!(derive_ed25519_seed(&seed, "m/44'/501'/0'/0'").is_ok());
        assert!(derive_ed25519_seed(&seed, "m/44'/501'/0'/0").is_err());
    }
}

#[cfg(test)]
mod blob_tests {
    use super::*;

    #[test]
    fn generic_blob_roundtrip_and_wrong_password() {
        let payload = br#"{"format":"nexora-wallet-backup","wallets":[]}"#;
        let blob = encrypt_blob_with_params(payload, "password-backup-1", KdfParams::TEST).unwrap();
        assert!(validate_blob_format(&blob).is_ok());
        let opened = decrypt_blob(&blob, "password-backup-1").unwrap();
        assert_eq!(&*opened, payload);
        assert!(matches!(
            decrypt_blob(&blob, "password-salah-1"),
            Err(WalletError::WrongPassword)
        ));
        assert!(validate_blob_format(b"bukan json").is_err());
    }

    #[test]
    fn absurd_kdf_params_rejected_before_decrypt() {
        let blob = encrypt_blob_with_params(b"isi", "password-backup-1", KdfParams::TEST).unwrap();
        let mut parsed: VaultBlob = serde_json::from_slice(&blob).unwrap();
        parsed.params.m_kib = 64 * 1024 * 1024;
        let tampered = serde_json::to_vec(&parsed).unwrap();
        assert!(validate_blob_format(&tampered).is_err());
        assert!(decrypt_blob(&tampered, "password-backup-1").is_err());
    }
}
