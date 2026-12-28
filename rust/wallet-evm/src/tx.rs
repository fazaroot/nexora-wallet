//! Konstruksi dan signing transaksi EVM lokal: legacy EIP-155 dan
//! EIP-1559 type-2. Signing hanya di perangkat; yang dikirim ke RPC
//! adalah raw transaction yang sudah ditandatangani.

use crate::U256;
use k256::ecdsa::{RecoveryId, Signature, SigningKey, VerifyingKey};
use sha3::{Digest, Keccak256};
use wallet_core::{WalletError, WalletResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeeKind {
    Legacy { gas_price: U256 },
    Eip1559 { max_priority_fee: U256, max_fee: U256 },
}

#[derive(Debug, Clone)]
pub struct EvmTx {
    pub chain_id: u64,
    pub nonce: u64,
    pub to: [u8; 20],
    pub value: U256,
    pub data: Vec<u8>,
    pub gas_limit: u64,
    pub fee: FeeKind,
}

// ------------------------------------------------------------------ RLP

fn rlp_encode_bytes(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() == 1 && bytes[0] < 0x80 {
        return bytes.to_vec();
    }
    let mut out = Vec::new();
    if bytes.len() <= 55 {
        out.push(0x80 + bytes.len() as u8);
    } else {
        let len_bytes = minimal_be(bytes.len() as u64);
        out.push(0xb7 + len_bytes.len() as u8);
        out.extend_from_slice(&len_bytes);
    }
    out.extend_from_slice(bytes);
    out
}

fn rlp_encode_list(items: &[Vec<u8>]) -> Vec<u8> {
    let payload_len: usize = items.iter().map(|i| i.len()).sum();
    let mut out = Vec::new();
    if payload_len <= 55 {
        out.push(0xc0 + payload_len as u8);
    } else {
        let len_bytes = minimal_be(payload_len as u64);
        out.push(0xf7 + len_bytes.len() as u8);
        out.extend_from_slice(&len_bytes);
    }
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

fn minimal_be(value: u64) -> Vec<u8> {
    if value == 0 {
        return Vec::new();
    }
    let bytes = value.to_be_bytes();
    let start = bytes.iter().position(|b| *b != 0).unwrap_or(7);
    bytes[start..].to_vec()
}

fn rlp_u64(value: u64) -> Vec<u8> {
    rlp_encode_bytes(&minimal_be(value))
}

fn rlp_u256(value: U256) -> Vec<u8> {
    if value.is_zero() {
        return rlp_encode_bytes(&[]);
    }
    let bytes = value.to_be_bytes::<32>();
    let start = bytes.iter().position(|b| *b != 0).unwrap_or(31);
    rlp_encode_bytes(&bytes[start..])
}

impl EvmTx {
    fn unsigned_items(&self) -> Vec<Vec<u8>> {
        match &self.fee {
            FeeKind::Legacy { gas_price } => vec![
                rlp_u64(self.nonce),
                rlp_u256(*gas_price),
                rlp_u64(self.gas_limit),
                rlp_encode_bytes(&self.to),
                rlp_u256(self.value),
                rlp_encode_bytes(&self.data),
            ],
            FeeKind::Eip1559 { max_priority_fee, max_fee } => vec![
                rlp_u64(self.chain_id),
                rlp_u64(self.nonce),
                rlp_u256(*max_priority_fee),
                rlp_u256(*max_fee),
                rlp_u64(self.gas_limit),
                rlp_encode_bytes(&self.to),
                rlp_u256(self.value),
                rlp_encode_bytes(&self.data),
                rlp_encode_list(&[]), // access list kosong
            ],
        }
    }

    /// Hash yang ditandatangani.
    pub fn signing_hash(&self) -> [u8; 32] {
        match &self.fee {
            FeeKind::Legacy { .. } => {
                let mut items = self.unsigned_items();
                items.push(rlp_u64(self.chain_id));
                items.push(rlp_u64(0));
                items.push(rlp_u64(0));
                Keccak256::digest(rlp_encode_list(&items)).into()
            }
            FeeKind::Eip1559 { .. } => {
                let mut payload = vec![0x02u8];
                payload.extend_from_slice(&rlp_encode_list(&self.unsigned_items()));
                Keccak256::digest(payload).into()
            }
        }
    }

    /// Tandatangani dan serialisasi raw transaction (hex tanpa 0x
    /// dikembalikan sebagai byte; pemanggil menambah prefix).
    pub fn sign(&self, key: &SigningKey) -> WalletResult<Vec<u8>> {
        let hash = self.signing_hash();
        let (signature, recovery_id): (Signature, RecoveryId) = key
            .sign_prehash_recoverable(&hash)
            .map_err(|e| WalletError::Crypto(format!("signing EVM gagal: {e}")))?;
        let sig_bytes = signature.to_bytes();
        let (r, s) = sig_bytes.split_at(32);
        let mut items = self.unsigned_items();
        match &self.fee {
            FeeKind::Legacy { .. } => {
                let v = self.chain_id * 2 + 35 + recovery_id.to_byte() as u64;
                items.push(rlp_u64(v));
                items.push(rlp_encode_bytes(trim_leading_zeros(r)));
                items.push(rlp_encode_bytes(trim_leading_zeros(s)));
                Ok(rlp_encode_list(&items))
            }
            FeeKind::Eip1559 { .. } => {
                items.push(rlp_u64(recovery_id.to_byte() as u64));
                items.push(rlp_encode_bytes(trim_leading_zeros(r)));
                items.push(rlp_encode_bytes(trim_leading_zeros(s)));
                let mut out = vec![0x02u8];
                out.extend_from_slice(&rlp_encode_list(&items));
                Ok(out)
            }
        }
    }

    /// Biaya maksimum (gas_limit * harga gas efektif maksimum).
    pub fn max_fee_wei(&self) -> U256 {
        let price = match &self.fee {
            FeeKind::Legacy { gas_price } => *gas_price,
            FeeKind::Eip1559 { max_fee, .. } => *max_fee,
        };
        U256::from(self.gas_limit) * price
    }
}

fn trim_leading_zeros(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|b| *b != 0).unwrap_or(bytes.len() - 1);
    &bytes[start..]
}

/// Pulihkan alamat penandatangan dari hash + signature (untuk test).
pub fn recover_address(hash: &[u8; 32], signature: &Signature, recovery_id: RecoveryId) -> String {
    let verifying = VerifyingKey::recover_from_prehash(hash, signature, recovery_id)
        .expect("recovery harus berhasil untuk signature valid");
    let point = verifying.to_encoded_point(false);
    let mut xy = [0u8; 64];
    xy.copy_from_slice(&point.as_bytes()[1..]);
    crate::to_checksum_address(&crate::address_bytes_from_pubkey_xy(&xy))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::parse_address;

    fn test_key() -> SigningKey {
        // Kunci uji publik EIP-155 (0x4646...46), bukan kunci sungguhan.
        SigningKey::from_slice(&[0x46u8; 32]).unwrap()
    }

    #[test]
    fn rlp_known_vectors() {
        assert_eq!(hex::encode(rlp_encode_bytes(b"dog")), "83646f67");
        assert_eq!(hex::encode(rlp_encode_bytes(b"")), "80");
        assert_eq!(hex::encode(rlp_u64(0)), "80");
        assert_eq!(hex::encode(rlp_u64(1024)), "820400");
        assert_eq!(hex::encode(rlp_encode_list(&[])), "c0");
    }

    #[test]
    fn legacy_eip155_signing_hash_vector() {
        // Contoh resmi EIP-155: nonce 9, gasprice 20 gwei, gas 21000,
        // to 0x3535...35, value 1 ether, data kosong, chain 1.
        let tx = EvmTx {
            chain_id: 1,
            nonce: 9,
            to: [0x35u8; 20],
            value: U256::from(1_000_000_000_000_000_000u64),
            data: Vec::new(),
            gas_limit: 21000,
            fee: FeeKind::Legacy { gas_price: U256::from(20_000_000_000u64) },
        };
        assert_eq!(
            hex::encode(tx.signing_hash()),
            "daf5a779ae972f972197303d7b574746c7ef83eadac0f2791ad23db92e4c8e53"
        );
        let raw = tx.sign(&test_key()).unwrap();
        // Raw tx contoh EIP-155 diawali f86c... dan v=0x25 (37).
        assert_eq!(&raw[..2], &[0xf8, 0x6c]);
    }

    #[test]
    fn signature_recovers_sender() {
        let key = test_key();
        let tx = EvmTx {
            chain_id: 56,
            nonce: 0,
            to: parse_address("0x9858EfFD232B4033E47d90003D41EC34EcaEda94").unwrap(),
            value: U256::from(12345u64),
            data: Vec::new(),
            gas_limit: 21000,
            fee: FeeKind::Eip1559 {
                max_priority_fee: U256::from(1_000_000_000u64),
                max_fee: U256::from(30_000_000_000u64),
            },
        };
        let hash = tx.signing_hash();
        let (sig, recid) = key.sign_prehash_recoverable(&hash).unwrap();
        let point = key.verifying_key().to_encoded_point(false);
        let mut xy = [0u8; 64];
        xy.copy_from_slice(&point.as_bytes()[1..]);
        let expected = crate::to_checksum_address(&crate::address_bytes_from_pubkey_xy(&xy));
        assert_eq!(recover_address(&hash, &sig, recid), expected);
        let raw = tx.sign(&key).unwrap();
        assert_eq!(raw[0], 0x02, "type-2 transaction");
    }

    #[test]
    fn max_fee_calculation() {
        let tx = EvmTx {
            chain_id: 56,
            nonce: 0,
            to: [1u8; 20],
            value: U256::ZERO,
            data: Vec::new(),
            gas_limit: 21000,
            fee: FeeKind::Legacy { gas_price: U256::from(3_000_000_000u64) },
        };
        assert_eq!(tx.max_fee_wei(), U256::from(63_000_000_000_000u64));
    }
}
