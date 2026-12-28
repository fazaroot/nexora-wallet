//! ERC-4337 EntryPoint 0.8 + EIP-7702 (Simple7702Account) untuk
//! gasless Pimlico ERC-20 Paymaster. Implementasi manual mengikuti
//! docs Pimlico dan eth-infinitism account-abstraction v0.8:
//! - userOpHash EP 0.8 adalah EIP-712 (domain ERC4337 v1).
//! - initCode yang di-hash untuk op 7702 pertama adalah
//!   delegateAddress || factoryData, BUKAN marker 0x7702.
//! - Signature userOp tanpa prefix EIP-191; authorization 7702
//!   memakai MAGIC 0x05 + RLP([chain_id, address, nonce]).

use crate::abi;
use crate::U256;
use k256::ecdsa::{RecoveryId, Signature, SigningKey};
use sha3::{Digest, Keccak256};
use wallet_core::{WalletError, WalletResult};

pub const ENTRY_POINT_08: &str = "0x4337084D9E255Ff0702461CF8895CE9E3b5Ff108";
pub const SIMPLE_7702_IMPLEMENTATION: &str = "0xe6Cae83BdE06E4c305530e199D7217f42808555B";
/// ERC-20 Paymaster Pimlico EntryPoint 0.8 (sama di semua chain saat
/// ini). Alamat approval tetap diambil dari quote dan divalidasi
/// terhadap konstanta ini sebelum signing.
pub const PIMLICO_ERC20_PAYMASTER_08: &str = "0x888888888888Ec68A58AB8094Cc1AD20Ba3D2402";

#[derive(Debug, Clone)]
pub struct AaCall {
    pub target: [u8; 20],
    pub value: U256,
    pub data: Vec<u8>,
}

/// executeBatch((address,uint256,bytes)[]) — EP 0.8 Simple account.
pub fn encode_execute_batch(calls: &[AaCall]) -> Vec<u8> {
    let mut out = abi::selector("executeBatch((address,uint256,bytes)[])").to_vec();
    // offset array
    out.extend_from_slice(&abi::encode_u256_word(U256::from(32u64)));
    out.extend_from_slice(&abi::encode_u256_word(U256::from(calls.len() as u64)));
    // offset tiap tuple relatif dari awal area tuple (setelah length)
    let mut offset = calls.len() * 32;
    let mut tuples = Vec::new();
    for call in calls {
        out.extend_from_slice(&abi::encode_u256_word(U256::from(offset as u64)));
        let mut tuple = Vec::new();
        tuple.extend_from_slice(&abi::encode_address_word(&call.target));
        tuple.extend_from_slice(&abi::encode_u256_word(call.value));
        tuple.extend_from_slice(&abi::encode_u256_word(U256::from(96u64)));
        tuple.extend_from_slice(&abi::encode_u256_word(U256::from(call.data.len() as u64)));
        tuple.extend_from_slice(&call.data);
        let pad = (32 - (call.data.len() % 32)) % 32;
        tuple.extend(std::iter::repeat(0u8).take(pad));
        offset += tuple.len();
        tuples.extend_from_slice(&tuple);
    }
    out.extend_from_slice(&tuples);
    out
}

#[derive(Debug, Clone, Default)]
pub struct PackedUserOp {
    pub sender: [u8; 20],
    pub nonce: U256,
    /// initCode packed untuk hash: kosong bila sudah terdelegasi;
    /// delegate(20B)||factoryData untuk op 7702 pertama.
    pub init_code_for_hash: Vec<u8>,
    pub call_data: Vec<u8>,
    pub verification_gas_limit: U256,
    pub call_gas_limit: U256,
    pub pre_verification_gas: U256,
    pub max_priority_fee_per_gas: U256,
    pub max_fee_per_gas: U256,
    pub paymaster: Option<[u8; 20]>,
    pub paymaster_verification_gas_limit: U256,
    pub paymaster_post_op_gas_limit: U256,
    pub paymaster_data: Vec<u8>,
}

fn pack_two_u128(high: U256, low: U256) -> WalletResult<[u8; 32]> {
    let limit = U256::from(1u64) << 128;
    if high >= limit || low >= limit {
        return Err(WalletError::InvalidInput(
            "gas limit/fee melebihi uint128".into(),
        ));
    }
    let packed: U256 = (high << 128) | low;
    Ok(packed.to_be_bytes())
}

impl PackedUserOp {
    pub fn paymaster_and_data(&self) -> Vec<u8> {
        match self.paymaster {
            None => Vec::new(),
            Some(paymaster) => {
                let mut out = paymaster.to_vec();
                out.extend_from_slice(
                    &self
                        .paymaster_verification_gas_limit
                        .to_be_bytes::<32>()[16..],
                );
                out.extend_from_slice(&self.paymaster_post_op_gas_limit.to_be_bytes::<32>()[16..]);
                out.extend_from_slice(&self.paymaster_data);
                out
            }
        }
    }

    /// userOpHash EntryPoint 0.8 (EIP-712).
    pub fn hash(&self, chain_id: u64) -> WalletResult<[u8; 32]> {
        let entry_point = abi::parse_address(ENTRY_POINT_08)?;
        let domain_type_hash = Keccak256::digest(
            b"EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)",
        );
        let mut domain = Vec::new();
        domain.extend_from_slice(&domain_type_hash);
        domain.extend_from_slice(&Keccak256::digest(b"ERC4337"));
        domain.extend_from_slice(&Keccak256::digest(b"1"));
        domain.extend_from_slice(&abi::encode_u256_word(U256::from(chain_id)));
        domain.extend_from_slice(&abi::encode_address_word(&entry_point));
        let domain_separator = Keccak256::digest(&domain);

        let type_hash = Keccak256::digest(
            b"PackedUserOperation(address sender,uint256 nonce,bytes initCode,bytes callData,bytes32 accountGasLimits,uint256 preVerificationGas,bytes32 gasFees,bytes paymasterAndData)",
        );
        let mut struct_enc = Vec::new();
        struct_enc.extend_from_slice(&type_hash);
        struct_enc.extend_from_slice(&abi::encode_address_word(&self.sender));
        struct_enc.extend_from_slice(&abi::encode_u256_word(self.nonce));
        struct_enc.extend_from_slice(&Keccak256::digest(&self.init_code_for_hash));
        struct_enc.extend_from_slice(&Keccak256::digest(&self.call_data));
        struct_enc.extend_from_slice(&pack_two_u128(
            self.verification_gas_limit,
            self.call_gas_limit,
        )?);
        struct_enc.extend_from_slice(&abi::encode_u256_word(self.pre_verification_gas));
        struct_enc.extend_from_slice(&pack_two_u128(
            self.max_priority_fee_per_gas,
            self.max_fee_per_gas,
        )?);
        struct_enc.extend_from_slice(&Keccak256::digest(self.paymaster_and_data()));
        let struct_hash = Keccak256::digest(&struct_enc);

        let mut digest_input = vec![0x19u8, 0x01];
        digest_input.extend_from_slice(&domain_separator);
        digest_input.extend_from_slice(&struct_hash);
        Ok(Keccak256::digest(digest_input).into())
    }

    pub fn sign(&self, chain_id: u64, key: &SigningKey) -> WalletResult<Vec<u8>> {
        sign_hash(&self.hash(chain_id)?, key)
    }
}

pub fn sign_hash(hash: &[u8; 32], key: &SigningKey) -> WalletResult<Vec<u8>> {
    let (signature, recovery_id): (Signature, RecoveryId) = key
        .sign_prehash_recoverable(hash)
        .map_err(|e| WalletError::Crypto(format!("signing gagal: {e}")))?;
    let mut out = signature.to_bytes().to_vec();
    out.push(27 + recovery_id.to_byte());
    Ok(out)
}

// --------------------------------------------------------- EIP-7702 auth

fn rlp_bytes(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() == 1 && bytes[0] < 0x80 {
        return bytes.to_vec();
    }
    let mut out = Vec::new();
    if bytes.len() <= 55 {
        out.push(0x80 + bytes.len() as u8);
    } else {
        let len = minimal_be(bytes.len() as u64);
        out.push(0xb7 + len.len() as u8);
        out.extend_from_slice(&len);
    }
    out.extend_from_slice(bytes);
    out
}

fn rlp_list(items: &[Vec<u8>]) -> Vec<u8> {
    let payload_len: usize = items.iter().map(|i| i.len()).sum();
    let mut out = Vec::new();
    if payload_len <= 55 {
        out.push(0xc0 + payload_len as u8);
    } else {
        let len = minimal_be(payload_len as u64);
        out.push(0xf7 + len.len() as u8);
        out.extend_from_slice(&len);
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
    rlp_bytes(&minimal_be(value))
}

fn rlp_u256(value: U256) -> Vec<u8> {
    if value.is_zero() {
        return rlp_bytes(&[]);
    }
    let bytes = value.to_be_bytes::<32>();
    let start = bytes.iter().position(|b| *b != 0).unwrap_or(31);
    rlp_bytes(&bytes[start..])
}

#[derive(Debug, Clone)]
pub struct Authorization7702 {
    pub chain_id: u64,
    pub address: [u8; 20],
    pub nonce: u64,
    pub y_parity: u8,
    pub r: [u8; 32],
    pub s: [u8; 32],
}

pub fn authorization_hash(chain_id: u64, address: &[u8; 20], nonce: u64) -> [u8; 32] {
    let mut payload = vec![0x05u8];
    payload.extend_from_slice(&rlp_list(&[
        rlp_u64(chain_id),
        rlp_bytes(address),
        rlp_u64(nonce),
    ]));
    Keccak256::digest(payload).into()
}

pub fn sign_authorization(
    chain_id: u64,
    address: [u8; 20],
    nonce: u64,
    key: &SigningKey,
) -> WalletResult<Authorization7702> {
    let hash = authorization_hash(chain_id, &address, nonce);
    let (signature, recovery_id): (Signature, RecoveryId) = key
        .sign_prehash_recoverable(&hash)
        .map_err(|e| WalletError::Crypto(format!("signing authorization gagal: {e}")))?;
    let bytes = signature.to_bytes();
    let mut r = [0u8; 32];
    let mut s = [0u8; 32];
    r.copy_from_slice(&bytes[..32]);
    s.copy_from_slice(&bytes[32..]);
    Ok(Authorization7702 {
        chain_id,
        address,
        nonce,
        y_parity: recovery_id.to_byte(),
        r,
        s,
    })
}

/// Transaksi type-4 (EIP-7702) untuk mencabut delegasi: kirim ke diri
/// sendiri, authorization ke alamat nol. Membutuhkan koin native.
#[allow(clippy::too_many_arguments)]
pub fn sign_revoke_delegation_tx(
    chain_id: u64,
    tx_nonce: u64,
    max_priority_fee: U256,
    max_fee: U256,
    gas_limit: u64,
    to: [u8; 20],
    authorization: &Authorization7702,
    key: &SigningKey,
) -> WalletResult<Vec<u8>> {
    let auth_item = rlp_list(&[
        rlp_u64(authorization.chain_id),
        rlp_bytes(&authorization.address),
        rlp_u64(authorization.nonce),
        rlp_u64(authorization.y_parity as u64),
        rlp_bytes(trim_leading_zeros(&authorization.r)),
        rlp_bytes(trim_leading_zeros(&authorization.s)),
    ]);
    let items = vec![
        rlp_u64(chain_id),
        rlp_u64(tx_nonce),
        rlp_u256(max_priority_fee),
        rlp_u256(max_fee),
        rlp_u64(gas_limit),
        rlp_bytes(&to),
        rlp_u256(U256::ZERO),
        rlp_bytes(&[]),
        rlp_list(&[]),
        rlp_list(&[auth_item]),
    ];
    let mut payload = vec![0x04u8];
    payload.extend_from_slice(&rlp_list(&items));
    let hash: [u8; 32] = Keccak256::digest(&payload).into();
    let (signature, recovery_id): (Signature, RecoveryId) = key
        .sign_prehash_recoverable(&hash)
        .map_err(|e| WalletError::Crypto(format!("signing revoke gagal: {e}")))?;
    let sig = signature.to_bytes();
    let mut signed_items = items;
    signed_items.push(rlp_u64(recovery_id.to_byte() as u64));
    signed_items.push(rlp_bytes(trim_leading_zeros(&sig[..32])));
    signed_items.push(rlp_bytes(trim_leading_zeros(&sig[32..])));
    let mut out = vec![0x04u8];
    out.extend_from_slice(&rlp_list(&signed_items));
    Ok(out)
}

fn trim_leading_zeros(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|b| *b != 0).unwrap_or(bytes.len() - 1);
    &bytes[start..]
}

// ------------------------------------------------------------- delegasi

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DelegationStatus {
    /// eth_getCode kosong: EOA biasa.
    None,
    /// Terdelegasi ke Simple7702 implementation yang dikenal.
    Known,
    /// Terdelegasi ke alamat lain / kode lain: BLOKIR.
    Unknown(String),
}

pub fn parse_delegation_code(code: &[u8]) -> DelegationStatus {
    if code.is_empty() {
        return DelegationStatus::None;
    }
    if code.len() == 23 && code[..3] == [0xef, 0x01, 0x00] {
        let mut addr = [0u8; 20];
        addr.copy_from_slice(&code[3..]);
        let checksummed = crate::to_checksum_address(&addr);
        if checksummed.eq_ignore_ascii_case(SIMPLE_7702_IMPLEMENTATION) {
            DelegationStatus::Known
        } else {
            DelegationStatus::Unknown(checksummed)
        }
    } else {
        DelegationStatus::Unknown(format!(
            "kode kontrak {} byte (bukan delegasi EIP-7702 yang dikenal)",
            code.len()
        ))
    }
}

// -------------------------------------------------------------- max cost

/// maxCostToken = ((maxGas + postOpGas) * maxFeePerGas) * exchangeRate / 1e18.
/// exchangeRate sudah mengandung desimal token.
pub fn max_cost_in_token(
    pre_verification_gas: U256,
    verification_gas_limit: U256,
    call_gas_limit: U256,
    paymaster_verification_gas_limit: U256,
    paymaster_post_op_gas_limit: U256,
    post_op_gas: U256,
    max_fee_per_gas: U256,
    exchange_rate: U256,
) -> U256 {
    let max_gas = pre_verification_gas
        + verification_gas_limit
        + call_gas_limit
        + paymaster_verification_gas_limit
        + paymaster_post_op_gas_limit;
    let max_cost_wei = (max_gas + post_op_gas) * max_fee_per_gas;
    // U256 cukup: max_cost_wei ~1e15, exchange_rate USDT BSC ~460e18
    // (18 desimal) -> hasil kali ~4.6e35 < 2^256 (~1.15e77).
    (max_cost_wei * exchange_rate) / U256::from(1_000_000_000_000_000_000u64)
}

/// getNonce(address,uint192) calldata EntryPoint.
pub fn entry_point_get_nonce_data(sender: &[u8; 20]) -> Vec<u8> {
    let mut data = abi::selector("getNonce(address,uint192)").to_vec();
    data.extend_from_slice(&abi::encode_address_word(sender));
    data.extend_from_slice(&abi::encode_u256_word(U256::ZERO));
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key() -> SigningKey {
        SigningKey::from_slice(&[0x46u8; 32]).unwrap()
    }

    #[test]
    fn execute_batch_selector_and_layout() {
        let call = AaCall {
            target: [0x11; 20],
            value: U256::ZERO,
            data: vec![0xaa, 0xbb],
        };
        let data = encode_execute_batch(&[call]);
        assert_eq!(hex::encode(&data[..4]), "34fcd5be");
        // offset 32, length 1, tuple offset 32
        assert_eq!(abi::decode_u256(&data[4..36]).unwrap(), U256::from(32u64));
        assert_eq!(abi::decode_u256(&data[36..68]).unwrap(), U256::from(1u64));
        assert_eq!(abi::decode_u256(&data[68..100]).unwrap(), U256::from(32u64));
        // tuple: target word
        assert_eq!(&data[100 + 12..100 + 32], &[0x11u8; 20]);
        // bytes offset 96, length 2, data + padding
        assert_eq!(
            abi::decode_u256(&data[100 + 64..100 + 96]).unwrap(),
            U256::from(96u64)
        );
        assert_eq!(
            abi::decode_u256(&data[100 + 96..100 + 128]).unwrap(),
            U256::from(2u64)
        );
        assert_eq!(&data[228..230], &[0xaa, 0xbb]);
        assert_eq!(data.len(), 228 + 32);
    }

    #[test]
    fn authorization_hash_and_signature_recover() {
        let key = test_key();
        let impl_addr = abi::parse_address(SIMPLE_7702_IMPLEMENTATION).unwrap();
        let auth = sign_authorization(56, impl_addr, 7, &key).unwrap();
        assert_eq!(auth.chain_id, 56);
        assert_eq!(auth.nonce, 7);
        assert!(auth.y_parity <= 1);
        let hash = authorization_hash(56, &impl_addr, 7);
        let sig = Signature::from_bytes((&[auth.r, auth.s].concat()[..]).into()).unwrap();
        let recid = RecoveryId::from_byte(auth.y_parity).unwrap();
        let point = key.verifying_key().to_encoded_point(false);
        let mut xy = [0u8; 64];
        xy.copy_from_slice(&point.as_bytes()[1..]);
        let expected = crate::to_checksum_address(&crate::address_bytes_from_pubkey_xy(&xy));
        assert_eq!(crate::tx::recover_address(&hash, &sig, recid), expected);
        // MAGIC + RLP: chain 56 = 0x38, address 0x94..., nonce 7
        let mut payload = vec![0x05u8];
        payload.extend_from_slice(&rlp_list(&[
            rlp_u64(56),
            rlp_bytes(&impl_addr),
            rlp_u64(7),
        ]));
        assert_eq!(payload[0], 0x05);
        assert_eq!(payload[2], 0x38);
        assert_eq!(payload[3], 0x94);
    }

    #[test]
    fn user_op_hash_deterministic_and_delegate_bound() {
        let mut op = PackedUserOp {
            sender: [0x22; 20],
            nonce: U256::ZERO,
            call_data: vec![1, 2, 3],
            verification_gas_limit: U256::from(100_000u64),
            call_gas_limit: U256::from(50_000u64),
            pre_verification_gas: U256::from(40_000u64),
            max_priority_fee_per_gas: U256::from(1_000_000_000u64),
            max_fee_per_gas: U256::from(2_000_000_000u64),
            paymaster: Some(abi::parse_address(PIMLICO_ERC20_PAYMASTER_08).unwrap()),
            paymaster_verification_gas_limit: U256::from(30_000u64),
            paymaster_post_op_gas_limit: U256::from(20_000u64),
            paymaster_data: vec![0xde, 0xad],
            ..Default::default()
        };
        let h1 = op.hash(56).unwrap();
        assert_eq!(h1, op.hash(56).unwrap());
        // Chain lain -> hash lain.
        assert_ne!(h1, op.hash(1).unwrap());
        // initCode delegate mengikat hash.
        op.init_code_for_hash =
            abi::parse_address(SIMPLE_7702_IMPLEMENTATION).unwrap().to_vec();
        assert_ne!(h1, op.hash(56).unwrap());
        let sig = op.sign(56, &test_key()).unwrap();
        assert_eq!(sig.len(), 65);
        assert!(sig[64] == 27 || sig[64] == 28);
    }

    #[test]
    fn packing_order() {
        let packed = pack_two_u128(U256::from(3u64), U256::from(5u64)).unwrap();
        assert_eq!(packed[15], 3);
        assert_eq!(packed[31], 5);
        assert!(pack_two_u128(U256::from(1u64) << 128, U256::ZERO).is_err());
    }

    #[test]
    fn delegation_parse() {
        assert_eq!(parse_delegation_code(&[]), DelegationStatus::None);
        let mut code = vec![0xef, 0x01, 0x00];
        code.extend_from_slice(&abi::parse_address(SIMPLE_7702_IMPLEMENTATION).unwrap());
        assert_eq!(parse_delegation_code(&code), DelegationStatus::Known);
        let mut other = vec![0xef, 0x01, 0x00];
        other.extend_from_slice(&[0x99; 20]);
        assert!(matches!(
            parse_delegation_code(&other),
            DelegationStatus::Unknown(_)
        ));
        assert!(matches!(
            parse_delegation_code(&[0x60, 0x80]),
            DelegationStatus::Unknown(_)
        ));
    }

    #[test]
    fn max_cost_formula() {
        // maxGas=240k, postOp=10k, maxFee=1 gwei -> 2.5e14 wei.
        // USDT 6 desimal, native $500 -> rate 500e6.
        let cost = max_cost_in_token(
            U256::from(40_000u64),
            U256::from(100_000u64),
            U256::from(50_000u64),
            U256::from(30_000u64),
            U256::from(20_000u64),
            U256::from(10_000u64),
            U256::from(1_000_000_000u64),
            U256::from(500_000_000u64),
        );
        // 2.5e14 * 5e8 / 1e18 = 125000 (0.125 USDT)
        assert_eq!(cost, U256::from(125_000u64));
    }

    #[test]
    fn revoke_tx_type4() {
        let key = test_key();
        let auth = sign_authorization(56, [0u8; 20], 8, &key).unwrap();
        let raw = sign_revoke_delegation_tx(
            56,
            7,
            U256::from(1_000_000_000u64),
            U256::from(2_000_000_000u64),
            60_000,
            [0x22; 20],
            &auth,
            &key,
        )
        .unwrap();
        assert_eq!(raw[0], 0x04);
    }
}
