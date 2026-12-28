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

// ------------------------------------------------------------ SPL token

/// Program SPL Token klasik.
pub const TOKEN_PROGRAM_ID: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
/// Program Token-2022.
pub const TOKEN_2022_PROGRAM_ID: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
/// Program Associated Token Account.
pub const ATA_PROGRAM_ID: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
/// Rent-exempt minimum untuk token account 165 byte (lamports);
/// nilai aktual dibaca dari RPC saat preview, ini fallback.
pub const ATA_RENT_LAMPORTS_FALLBACK: u64 = 2_039_280;

pub fn decode_pubkey(address: &str) -> WalletResult<[u8; 32]> {
    let decoded = bs58::decode(address.trim())
        .into_vec()
        .map_err(|_| WalletError::InvalidAddress("bukan base58 valid".into()))?;
    if decoded.len() != 32 {
        return Err(WalletError::InvalidAddress(format!(
            "hasil decode {} byte, harus 32",
            decoded.len()
        )));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&decoded);
    Ok(out)
}

pub fn encode_pubkey(bytes: &[u8; 32]) -> String {
    bs58::encode(bytes).into_string()
}

/// Apakah byte ini titik valid di kurva ed25519? PDA harus di LUAR kurva.
fn is_on_curve(bytes: &[u8; 32]) -> bool {
    // VerifyingKey::from_bytes menolak byte yang bukan titik kurva valid.
    ed25519_dalek::VerifyingKey::from_bytes(bytes).is_ok()
}

/// find_program_address: hash(seeds || bump || program_id ||
/// "ProgramDerivedAddress") untuk bump 255..=0, ambil yang di luar kurva.
pub fn find_program_address(
    seeds: &[&[u8]],
    program_id: &[u8; 32],
) -> WalletResult<([u8; 32], u8)> {
    use sha2::{Digest, Sha256};
    for bump in (0u8..=255).rev() {
        let mut hasher = Sha256::new();
        for seed in seeds {
            if seed.len() > 32 {
                return Err(WalletError::Crypto("seed PDA melebihi 32 byte".into()));
            }
            hasher.update(seed);
        }
        hasher.update([bump]);
        hasher.update(program_id);
        hasher.update(b"ProgramDerivedAddress");
        let candidate: [u8; 32] = hasher.finalize().into();
        if !is_on_curve(&candidate) {
            return Ok((candidate, bump));
        }
    }
    Err(WalletError::Crypto("PDA tidak ditemukan".into()))
}

/// Alamat Associated Token Account untuk (owner, mint, token program).
pub fn associated_token_address(
    owner: &str,
    mint: &str,
    token_program_id: &str,
) -> WalletResult<String> {
    let owner_bytes = decode_pubkey(owner)?;
    let mint_bytes = decode_pubkey(mint)?;
    let program_bytes = decode_pubkey(token_program_id)?;
    let ata_program = decode_pubkey(ATA_PROGRAM_ID)?;
    let (ata, _bump) = find_program_address(
        &[&owner_bytes, &program_bytes, &mint_bytes],
        &ata_program,
    )?;
    Ok(encode_pubkey(&ata))
}

struct Instruction {
    program_id: [u8; 32],
    /// (pubkey, writable, signer)
    accounts: Vec<([u8; 32], bool, bool)>,
    data: Vec<u8>,
}

fn compact_u16(mut value: usize, out: &mut Vec<u8>) {
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

/// Bangun message legacy dari instruksi: fee payer pertama, lalu
/// signer-writable, signer-readonly, writable, readonly.
fn build_legacy_message(
    fee_payer: &[u8; 32],
    instructions: &[Instruction],
    recent_blockhash: &[u8; 32],
) -> Vec<u8> {
    // Kumpulkan kunci unik dengan flag tergabung.
    let mut keys: Vec<([u8; 32], bool, bool)> = vec![(*fee_payer, true, true)];
    let add_key = |keys: &mut Vec<([u8; 32], bool, bool)>, key: [u8; 32], writable: bool, signer: bool| {
        if let Some(existing) = keys.iter_mut().find(|(k, _, _)| *k == key) {
            existing.1 |= writable;
            existing.2 |= signer;
        } else {
            keys.push((key, writable, signer));
        }
    };
    for ix in instructions {
        for (key, writable, signer) in &ix.accounts {
            add_key(&mut keys, *key, *writable, *signer);
        }
        add_key(&mut keys, ix.program_id, false, false);
    }
    // Urutkan stabil per grup; fee payer tetap pertama.
    let group = |writable: bool, signer: bool| match (signer, writable) {
        (true, true) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (false, false) => 3,
    };
    let payer = keys.remove(0);
    keys.sort_by_key(|(_, writable, signer)| group(*writable, *signer));
    keys.insert(0, payer);

    let num_signers = keys.iter().filter(|(_, _, s)| *s).count() as u8;
    let num_readonly_signed = keys.iter().filter(|(_, w, s)| *s && !*w).count() as u8;
    let num_readonly_unsigned = keys.iter().filter(|(_, w, s)| !*s && !*w).count() as u8;

    let mut message = Vec::new();
    message.extend_from_slice(&[num_signers, num_readonly_signed, num_readonly_unsigned]);
    compact_u16(keys.len(), &mut message);
    for (key, _, _) in &keys {
        message.extend_from_slice(key);
    }
    message.extend_from_slice(recent_blockhash);
    compact_u16(instructions.len(), &mut message);
    for ix in instructions {
        let program_index = keys.iter().position(|(k, _, _)| *k == ix.program_id).unwrap();
        message.push(program_index as u8);
        compact_u16(ix.accounts.len(), &mut message);
        for (key, _, _) in &ix.accounts {
            let index = keys.iter().position(|(k, _, _)| k == key).unwrap();
            message.push(index as u8);
        }
        compact_u16(ix.data.len(), &mut message);
        message.extend_from_slice(&ix.data);
    }
    message
}

/// Data instruksi TransferChecked SPL: [12, amount u64 LE, decimals].
pub fn transfer_checked_data(amount_raw: u64, decimals: u8) -> Vec<u8> {
    let mut data = vec![12u8];
    data.extend_from_slice(&amount_raw.to_le_bytes());
    data.push(decimals);
    data
}

/// Bangun + tandatangani transaksi transfer SPL token.
/// Bila `create_destination_ata`, instruksi CreateIdempotent ATA
/// penerima disertakan dalam transaksi yang sama (payer = pengirim).
#[allow(clippy::too_many_arguments)]
pub fn build_spl_transfer_tx(
    seed: &[u8; 64],
    mint: &str,
    token_program_id: &str,
    source_token_account: &str,
    destination_owner: &str,
    amount_raw: u64,
    decimals: u8,
    create_destination_ata: bool,
    recent_blockhash_base58: &str,
) -> WalletResult<Vec<u8>> {
    if amount_raw == 0 {
        return Err(WalletError::InvalidInput("jumlah token harus lebih dari 0".into()));
    }
    validate_solana_address(destination_owner)?;
    let ed_seed = wallet_crypto::derive_ed25519_seed(seed, DERIVATION_PATH)?;
    let signing = SigningKey::from_bytes(&ed_seed);
    let owner = signing.verifying_key().to_bytes();
    let mint_bytes = decode_pubkey(mint)?;
    let program_bytes = decode_pubkey(token_program_id)?;
    let source_bytes = decode_pubkey(source_token_account)?;
    let destination_ata = associated_token_address(destination_owner, mint, token_program_id)?;
    let destination_bytes = decode_pubkey(&destination_ata)?;
    let blockhash_vec = bs58::decode(recent_blockhash_base58.trim())
        .into_vec()
        .map_err(|_| WalletError::Crypto("blockhash dari RPC bukan base58".into()))?;
    if blockhash_vec.len() != 32 {
        return Err(WalletError::Crypto("blockhash dari RPC bukan 32 byte".into()));
    }
    let mut blockhash = [0u8; 32];
    blockhash.copy_from_slice(&blockhash_vec);

    let mut instructions = Vec::new();
    if create_destination_ata {
        // CreateIdempotent: data [1], akun [payer, ata, owner, mint,
        // system program, token program].
        instructions.push(Instruction {
            program_id: decode_pubkey(ATA_PROGRAM_ID)?,
            accounts: vec![
                (owner, true, true),
                (destination_bytes, true, false),
                (decode_pubkey(destination_owner)?, false, false),
                (mint_bytes, false, false),
                ([0u8; 32], false, false),
                (program_bytes, false, false),
            ],
            data: vec![1u8],
        });
    }
    instructions.push(Instruction {
        program_id: program_bytes,
        accounts: vec![
            (source_bytes, true, false),
            (mint_bytes, false, false),
            (destination_bytes, true, false),
            (owner, false, true),
        ],
        data: transfer_checked_data(amount_raw, decimals),
    });

    let message = build_legacy_message(&owner, &instructions, &blockhash);
    use ed25519_dalek::Signer;
    let signature = signing.sign(&message);
    let mut tx = Vec::new();
    compact_u16(1, &mut tx);
    tx.extend_from_slice(&signature.to_bytes());
    tx.extend_from_slice(&message);
    Ok(tx)
}

#[cfg(test)]
mod spl_tests {
    use super::*;

    const TEST_MNEMONIC: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
    const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";

    #[test]
    fn ata_derivation_deterministic_and_off_curve() {
        let owner = "HAgk14JpMQLgt6rVgv7cBQFJWFto5Dqxi472uT3DKpqk";
        let ata = associated_token_address(owner, USDC_MINT, TOKEN_PROGRAM_ID).unwrap();
        // Vektor hasil hitung independen (PDA bump 254, seeds
        // owner||token_program||mint di bawah program ATA).
        assert_eq!(ata, "5N3f1tj9v1vc5TUZ8S7mCAnVmjVKrfnzXWhxLaxyZAgt");
        assert_eq!(
            ata,
            associated_token_address(owner, USDC_MINT, TOKEN_PROGRAM_ID).unwrap()
        );
        // PDA harus di luar kurva ed25519.
        assert!(!is_on_curve(&decode_pubkey(&ata).unwrap()));
        // Mint/owner berbeda -> ATA berbeda.
        assert_ne!(
            ata,
            associated_token_address(owner, "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB", TOKEN_PROGRAM_ID)
                .unwrap()
        );
        assert_ne!(
            ata,
            associated_token_address(USDC_MINT, USDC_MINT, TOKEN_PROGRAM_ID).unwrap()
        );
        // Token-2022 menghasilkan ATA berbeda dari program klasik.
        assert_ne!(
            ata,
            associated_token_address(owner, USDC_MINT, TOKEN_2022_PROGRAM_ID).unwrap()
        );
    }

    #[test]
    fn transfer_checked_encoding() {
        let data = transfer_checked_data(1_500_000, 6);
        assert_eq!(data[0], 12);
        assert_eq!(&data[1..9], &1_500_000u64.to_le_bytes());
        assert_eq!(data[9], 6);
        assert_eq!(data.len(), 10);
    }

    #[test]
    fn spl_transfer_tx_structure_and_signature() {
        let seed = wallet_crypto::mnemonic_to_seed(TEST_MNEMONIC).unwrap();
        let owner = address_from_seed(&seed).unwrap();
        let source = associated_token_address(&owner, USDC_MINT, TOKEN_PROGRAM_ID).unwrap();
        let blockhash = bs58::encode([9u8; 32]).into_string();
        // Alamat penerima contoh (pubkey valid 32 byte).
        let destination = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
        let tx = build_spl_transfer_tx(
            &seed,
            USDC_MINT,
            TOKEN_PROGRAM_ID,
            &source,
            destination,
            2_000_000,
            6,
            true,
            &blockhash,
        )
        .unwrap();
        assert_eq!(tx[0], 1, "satu signature");
        // Verifikasi signature atas message.
        let ed_seed = wallet_crypto::derive_ed25519_seed(&seed, DERIVATION_PATH).unwrap();
        let signing = SigningKey::from_bytes(&ed_seed);
        let signature = ed25519_dalek::Signature::from_bytes(&tx[1..65].try_into().unwrap());
        use ed25519_dalek::Verifier;
        assert!(signing.verifying_key().verify(&tx[65..], &signature).is_ok());
        // Header: 1 signer, 0 readonly signed.
        assert_eq!(tx[65], 1);
        assert_eq!(tx[66], 0);
        // Tanpa pembuatan ATA, transaksi lebih pendek (satu instruksi).
        let tx_no_ata = build_spl_transfer_tx(
            &seed,
            USDC_MINT,
            TOKEN_PROGRAM_ID,
            &source,
            destination,
            2_000_000,
            6,
            false,
            &blockhash,
        )
        .unwrap();
        assert!(tx_no_ata.len() < tx.len());
        assert!(build_spl_transfer_tx(
            &seed, USDC_MINT, TOKEN_PROGRAM_ID, &source, destination, 0, 6, false, &blockhash,
        )
        .is_err());
    }

    #[test]
    fn compact_u16_encoding() {
        let mut out = Vec::new();
        compact_u16(0, &mut out);
        compact_u16(127, &mut out);
        compact_u16(128, &mut out);
        compact_u16(300, &mut out);
        assert_eq!(out, vec![0, 127, 0x80, 0x01, 0xac, 0x02]);
    }
}
