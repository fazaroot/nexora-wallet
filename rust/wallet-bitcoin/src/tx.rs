//! Konstruksi + signing transaksi P2WPKH (BIP-143) untuk BTC/LTC.
//! Coin selection sederhana, change kembali ke alamat sendiri.
//! Signing lokal; broadcast raw hex lewat API publik.

use k256::ecdsa::{signature::hazmat::PrehashSigner, Signature, SigningKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use wallet_core::{WalletError, WalletResult};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Utxo {
    pub txid: String,
    pub vout: u32,
    /// Nilai dalam satoshi/litoshi.
    pub value: u64,
    pub confirmed: bool,
}

#[derive(Debug, Clone)]
pub struct TxOutput {
    pub program: [u8; 20],
    pub value: u64,
}

#[derive(Debug, Clone)]
pub struct BuiltTx {
    pub raw_hex: String,
    pub txid: String,
    pub fee: u64,
    pub change: u64,
    pub inputs_used: usize,
    pub vsize: u64,
}

pub const DUST_LIMIT: u64 = 546;

/// Estimasi vsize P2WPKH: overhead 10.5, input 68, output 31.
pub fn estimate_vsize(inputs: usize, outputs: usize) -> u64 {
    // 10.5 dibulatkan ke atas agar fee tidak kurang.
    11 + 68 * inputs as u64 + 31 * outputs as u64
}

fn double_sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(Sha256::digest(data)).into()
}

fn write_varint(out: &mut Vec<u8>, value: u64) {
    if value < 0xfd {
        out.push(value as u8);
    } else if value <= 0xffff {
        out.push(0xfd);
        out.extend_from_slice(&(value as u16).to_le_bytes());
    } else if value <= 0xffff_ffff {
        out.push(0xfe);
        out.extend_from_slice(&(value as u32).to_le_bytes());
    } else {
        out.push(0xff);
        out.extend_from_slice(&value.to_le_bytes());
    }
}

fn txid_to_bytes(txid_hex: &str) -> WalletResult<[u8; 32]> {
    let bytes = hex::decode(txid_hex.trim())
        .map_err(|_| WalletError::InvalidInput("txid UTXO bukan hex valid".into()))?;
    if bytes.len() != 32 {
        return Err(WalletError::InvalidInput("txid UTXO harus 32 byte".into()));
    }
    // Txid ditampilkan big-endian; di transaksi little-endian.
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = bytes[31 - i];
    }
    Ok(out)
}

/// Sighash BIP-143 untuk input P2WPKH tertentu.
fn bip143_sighash(
    inputs: &[Utxo],
    outputs: &[TxOutput],
    input_index: usize,
    script_code_program: &[u8; 20],
) -> WalletResult<[u8; 32]> {
    // hashPrevouts
    let mut prevouts = Vec::new();
    for input in inputs {
        prevouts.extend_from_slice(&txid_to_bytes(&input.txid)?);
        prevouts.extend_from_slice(&input.vout.to_le_bytes());
    }
    let hash_prevouts = double_sha256(&prevouts);
    // hashSequence (semua sequence 0xffffffff)
    let mut sequences = Vec::new();
    for _ in inputs {
        sequences.extend_from_slice(&0xffff_ffffu32.to_le_bytes());
    }
    let hash_sequence = double_sha256(&sequences);
    // hashOutputs
    let mut outputs_bytes = Vec::new();
    for output in outputs {
        outputs_bytes.extend_from_slice(&output.value.to_le_bytes());
        outputs_bytes.push(22); // scriptPubKey P2WPKH: OP_0 PUSH20 <20>
        outputs_bytes.push(0x00);
        outputs_bytes.push(0x14);
        outputs_bytes.extend_from_slice(&output.program);
    }
    let hash_outputs = double_sha256(&outputs_bytes);

    let input = &inputs[input_index];
    let mut preimage = Vec::new();
    preimage.extend_from_slice(&2u32.to_le_bytes()); // version
    preimage.extend_from_slice(&hash_prevouts);
    preimage.extend_from_slice(&hash_sequence);
    preimage.extend_from_slice(&txid_to_bytes(&input.txid)?);
    preimage.extend_from_slice(&input.vout.to_le_bytes());
    // scriptCode P2PKH untuk program ini: 1976a914<20>88ac
    preimage.push(25);
    preimage.extend_from_slice(&[0x76, 0xa9, 0x14]);
    preimage.extend_from_slice(script_code_program);
    preimage.extend_from_slice(&[0x88, 0xac]);
    preimage.extend_from_slice(&input.value.to_le_bytes());
    preimage.extend_from_slice(&0xffff_ffffu32.to_le_bytes()); // sequence
    preimage.extend_from_slice(&hash_outputs);
    preimage.extend_from_slice(&0u32.to_le_bytes()); // locktime
    preimage.extend_from_slice(&1u32.to_le_bytes()); // SIGHASH_ALL
    Ok(double_sha256(&preimage))
}

/// Bangun dan tandatangani transaksi kirim P2WPKH satu tujuan.
///
/// - `utxos`: UTXO alamat sendiri (hanya yang confirmed dipakai).
/// - `fee_rate_sat_vb`: dari API fee (satoshi/vbyte, boleh pecahan
///   dikali 1000 sebagai milli-sat untuk menghindari float di sini:
///   pemanggil memberi `fee_rate_milli_sat_vb`).
/// - Change di bawah dust masuk fee (tidak membuat output dust).
#[allow(clippy::too_many_arguments)]
pub fn build_and_sign(
    utxos: &[Utxo],
    to_program: [u8; 20],
    amount: u64,
    change_program: [u8; 20],
    fee_rate_milli_sat_vb: u64,
    signing_key: &SigningKey,
) -> WalletResult<BuiltTx> {
    if amount == 0 {
        return Err(WalletError::InvalidInput("jumlah kirim harus lebih dari 0".into()));
    }
    if amount < DUST_LIMIT {
        return Err(WalletError::InvalidInput(format!(
            "jumlah di bawah dust limit {DUST_LIMIT} satoshi"
        )));
    }
    let mut candidates: Vec<Utxo> = utxos.iter().filter(|u| u.confirmed).cloned().collect();
    candidates.sort_by(|a, b| b.value.cmp(&a.value));
    if candidates.is_empty() {
        return Err(WalletError::InvalidInput(
            "tidak ada UTXO terkonfirmasi; saldo mungkin belum terkonfirmasi".into(),
        ));
    }

    // Coin selection: tambah input terbesar sampai cukup untuk
    // amount + fee (dengan change), atau tanpa change bila pas.
    let fee_for = |inputs: usize, outputs: usize| -> u64 {
        (estimate_vsize(inputs, outputs) * fee_rate_milli_sat_vb).div_ceil(1000)
    };
    let mut selected: Vec<Utxo> = Vec::new();
    let mut total_in: u64 = 0;
    let mut chosen: Option<(u64, u64)> = None; // (fee, change)
    for utxo in candidates {
        total_in += utxo.value;
        selected.push(utxo);
        let fee_with_change = fee_for(selected.len(), 2);
        if total_in >= amount + fee_with_change {
            let change = total_in - amount - fee_with_change;
            if change >= DUST_LIMIT {
                chosen = Some((fee_with_change, change));
            } else {
                // Change dust: jadikan fee.
                chosen = Some((total_in - amount, 0));
            }
            break;
        }
        let fee_no_change = fee_for(selected.len(), 1);
        if total_in >= amount + fee_no_change && total_in - amount - fee_no_change < DUST_LIMIT {
            chosen = Some((total_in - amount, 0));
            break;
        }
    }
    let (fee, change) = chosen.ok_or_else(|| {
        WalletError::InvalidInput(format!(
            "saldo UTXO terkonfirmasi tidak cukup: punya {total_in} sat, butuh {} sat + fee",
            amount
        ))
    })?;

    let mut outputs = vec![TxOutput { program: to_program, value: amount }];
    if change > 0 {
        outputs.push(TxOutput { program: change_program, value: change });
    }

    let pubkey = wallet_crypto::compressed_pubkey(signing_key);
    let own_program = crate::hash160(&pubkey);

    // Tanda tangani tiap input.
    let mut witnesses: Vec<Vec<Vec<u8>>> = Vec::new();
    for (index, _) in selected.iter().enumerate() {
        let sighash = bip143_sighash(&selected, &outputs, index, &own_program)?;
        let signature: Signature = signing_key
            .sign_prehash(&sighash)
            .map_err(|e| WalletError::Crypto(format!("signing UTXO gagal: {e}")))?;
        let mut sig_with_type = signature.to_der().as_bytes().to_vec();
        sig_with_type.push(0x01); // SIGHASH_ALL
        witnesses.push(vec![sig_with_type, pubkey.to_vec()]);
    }

    // Serialisasi SegWit: version, marker 00, flag 01, inputs, outputs,
    // witnesses, locktime.
    let mut raw = Vec::new();
    raw.extend_from_slice(&2u32.to_le_bytes());
    raw.push(0x00);
    raw.push(0x01);
    write_varint(&mut raw, selected.len() as u64);
    for input in &selected {
        raw.extend_from_slice(&txid_to_bytes(&input.txid)?);
        raw.extend_from_slice(&input.vout.to_le_bytes());
        raw.push(0); // scriptSig kosong
        raw.extend_from_slice(&0xffff_ffffu32.to_le_bytes());
    }
    write_varint(&mut raw, outputs.len() as u64);
    for output in &outputs {
        raw.extend_from_slice(&output.value.to_le_bytes());
        raw.push(22);
        raw.push(0x00);
        raw.push(0x14);
        raw.extend_from_slice(&output.program);
    }
    for witness in &witnesses {
        write_varint(&mut raw, witness.len() as u64);
        for item in witness {
            write_varint(&mut raw, item.len() as u64);
            raw.extend_from_slice(item);
        }
    }
    raw.extend_from_slice(&0u32.to_le_bytes());

    // Txid dari serialisasi tanpa witness.
    let mut stripped = Vec::new();
    stripped.extend_from_slice(&2u32.to_le_bytes());
    write_varint(&mut stripped, selected.len() as u64);
    for input in &selected {
        stripped.extend_from_slice(&txid_to_bytes(&input.txid)?);
        stripped.extend_from_slice(&input.vout.to_le_bytes());
        stripped.push(0);
        stripped.extend_from_slice(&0xffff_ffffu32.to_le_bytes());
    }
    write_varint(&mut stripped, outputs.len() as u64);
    for output in &outputs {
        stripped.extend_from_slice(&output.value.to_le_bytes());
        stripped.push(22);
        stripped.push(0x00);
        stripped.push(0x14);
        stripped.extend_from_slice(&output.program);
    }
    stripped.extend_from_slice(&0u32.to_le_bytes());
    let mut txid_bytes = double_sha256(&stripped);
    txid_bytes.reverse();

    Ok(BuiltTx {
        raw_hex: hex::encode(&raw),
        txid: hex::encode(txid_bytes),
        fee,
        change,
        inputs_used: selected.len(),
        vsize: estimate_vsize(selected.len(), outputs.len()),
    })
}

/// Pratinjau fee/change tanpa signing (untuk layar konfirmasi).
pub fn preview_fee(
    utxos: &[Utxo],
    amount: u64,
    fee_rate_milli_sat_vb: u64,
) -> WalletResult<(u64, u64, usize)> {
    let mut candidates: Vec<&Utxo> = utxos.iter().filter(|u| u.confirmed).collect();
    candidates.sort_by(|a, b| b.value.cmp(&a.value));
    let fee_for = |inputs: usize, outputs: usize| -> u64 {
        (estimate_vsize(inputs, outputs) * fee_rate_milli_sat_vb).div_ceil(1000)
    };
    let mut total: u64 = 0;
    for (i, utxo) in candidates.iter().enumerate() {
        total += utxo.value;
        let fee = fee_for(i + 1, 2);
        if total >= amount + fee {
            let change = total - amount - fee;
            if change >= DUST_LIMIT {
                return Ok((fee, change, i + 1));
            }
            return Ok((total - amount, 0, i + 1));
        }
    }
    Err(WalletError::InvalidInput(format!(
        "saldo UTXO terkonfirmasi tidak cukup: punya {total} sat, butuh {amount} sat + fee"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use k256::ecdsa::{signature::hazmat::PrehashVerifier, VerifyingKey};

    fn seed_key() -> (SigningKey, [u8; 20]) {
        let seed = wallet_crypto::mnemonic_to_seed(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
        )
        .unwrap();
        let key = wallet_crypto::derive_secp256k1(&seed, crate::DERIVATION_PATH).unwrap();
        let program = crate::hash160(&wallet_crypto::compressed_pubkey(&key));
        (key, program)
    }

    #[test]
    fn build_sign_and_verify_witness_signature() {
        let (key, own) = seed_key();
        let utxos = vec![Utxo {
            txid: "11".repeat(32),
            vout: 0,
            value: 100_000,
            confirmed: true,
        }];
        let built = build_and_sign(&utxos, [7u8; 20], 50_000, own, 10_000, &key).unwrap();
        // vsize 11+68+62=141, fee 10 sat/vB = 1410, change 48590.
        assert_eq!(built.fee, 1410);
        assert_eq!(built.change, 48_590);
        assert_eq!(built.inputs_used, 1);
        let raw = hex::decode(&built.raw_hex).unwrap();
        assert_eq!(&raw[..6], &[2, 0, 0, 0, 0, 1], "version+marker+flag");
        // Verifikasi signature witness terhadap sighash BIP-143.
        let outputs = vec![
            TxOutput { program: [7u8; 20], value: 50_000 },
            TxOutput { program: own, value: 48_590 },
        ];
        let sighash = bip143_sighash(&utxos, &outputs, 0, &own).unwrap();
        let signature: Signature = key.sign_prehash(&sighash).unwrap();
        let verifying = VerifyingKey::from(&key);
        assert!(verifying.verify_prehash(&sighash, &signature).is_ok());
        // Signature DER ada di raw tx.
        assert!(built.raw_hex.contains(&hex::encode(signature.to_der().as_bytes())));
        assert_eq!(built.txid.len(), 64);
    }

    #[test]
    fn coin_selection_and_insufficient() {
        let (key, own) = seed_key();
        let utxos = vec![
            Utxo { txid: "22".repeat(32), vout: 1, value: 30_000, confirmed: true },
            Utxo { txid: "33".repeat(32), vout: 0, value: 40_000, confirmed: true },
            Utxo { txid: "44".repeat(32), vout: 0, value: 1_000_000, confirmed: false },
        ];
        let built = build_and_sign(&utxos, [7u8; 20], 60_000, own, 5_000, &key).unwrap();
        assert_eq!(built.inputs_used, 2, "UTXO belum terkonfirmasi tidak dipakai");
        assert!(build_and_sign(&utxos, [7u8; 20], 500_000, own, 5_000, &key).is_err());
        assert!(build_and_sign(&utxos, [7u8; 20], 100, own, 5_000, &key).is_err(), "dust");
    }

    #[test]
    fn preview_matches_build() {
        let (key, own) = seed_key();
        let utxos = vec![Utxo {
            txid: "55".repeat(32),
            vout: 0,
            value: 200_000,
            confirmed: true,
        }];
        let (fee, change, inputs) = preview_fee(&utxos, 100_000, 20_000).unwrap();
        let built = build_and_sign(&utxos, [7u8; 20], 100_000, own, 20_000, &key).unwrap();
        assert_eq!((fee, change, inputs), (built.fee, built.change, built.inputs_used));
    }

    #[test]
    fn decode_address_roundtrip_and_hrp_guard() {
        let seed = wallet_crypto::mnemonic_to_seed(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
        )
        .unwrap();
        let addr = crate::address_from_seed(&seed).unwrap();
        let program = crate::decode_p2wpkh("bc", &addr).unwrap();
        assert_eq!(crate::p2wpkh_address("bc", &program).unwrap(), addr);
        assert!(crate::decode_p2wpkh("ltc", &addr).is_err(), "salah jaringan ditolak");
        assert!(crate::decode_p2wpkh("bc", "1A1zP1eP5QGefi2DMPTfTL5SLmv7DivfNa").is_err());
    }
}
