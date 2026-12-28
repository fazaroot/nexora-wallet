//! Encoding/decoding ABI minimal untuk ERC-20 dan DEX V2 router.
//! Hanya tipe yang dipakai wallet: address, uint256, address[],
//! string (decode), bool (decode).

use crate::U256;
use sha3::{Digest, Keccak256};
use wallet_core::{WalletError, WalletResult};

pub fn selector(signature: &str) -> [u8; 4] {
    let hash = Keccak256::digest(signature.as_bytes());
    [hash[0], hash[1], hash[2], hash[3]]
}

pub fn encode_address_word(address: &[u8; 20]) -> [u8; 32] {
    let mut word = [0u8; 32];
    word[12..].copy_from_slice(address);
    word
}

pub fn encode_u256_word(value: U256) -> [u8; 32] {
    value.to_be_bytes()
}

pub fn parse_address(input: &str) -> WalletResult<[u8; 20]> {
    let checksummed = crate::validate_evm_address(input)?;
    let bytes = hex::decode(&checksummed[2..])
        .map_err(|_| WalletError::InvalidAddress("hex alamat rusak".into()))?;
    let mut out = [0u8; 20];
    out.copy_from_slice(&bytes);
    Ok(out)
}

fn call_data(signature: &str, words: &[[u8; 32]]) -> Vec<u8> {
    let mut data = selector(signature).to_vec();
    for word in words {
        data.extend_from_slice(word);
    }
    data
}

pub fn balance_of_data(owner: &[u8; 20]) -> Vec<u8> {
    call_data("balanceOf(address)", &[encode_address_word(owner)])
}

pub fn allowance_data(owner: &[u8; 20], spender: &[u8; 20]) -> Vec<u8> {
    call_data(
        "allowance(address,address)",
        &[encode_address_word(owner), encode_address_word(spender)],
    )
}

pub fn approve_data(spender: &[u8; 20], amount: U256) -> Vec<u8> {
    call_data(
        "approve(address,uint256)",
        &[encode_address_word(spender), encode_u256_word(amount)],
    )
}

pub fn transfer_data(to: &[u8; 20], amount: U256) -> Vec<u8> {
    call_data(
        "transfer(address,uint256)",
        &[encode_address_word(to), encode_u256_word(amount)],
    )
}

pub fn simple_call_data(signature: &str) -> Vec<u8> {
    selector(signature).to_vec()
}

pub fn get_pair_data(factory_token_a: &[u8; 20], token_b: &[u8; 20]) -> Vec<u8> {
    call_data(
        "getPair(address,address)",
        &[encode_address_word(factory_token_a), encode_address_word(token_b)],
    )
}

/// getAmountsOut(uint256,address[]) — array dinamis di offset 64.
pub fn get_amounts_out_data(amount_in: U256, path: &[[u8; 20]]) -> Vec<u8> {
    let mut data = selector("getAmountsOut(uint256,address[])").to_vec();
    data.extend_from_slice(&encode_u256_word(amount_in));
    data.extend_from_slice(&encode_u256_word(U256::from(64u64)));
    data.extend_from_slice(&encode_u256_word(U256::from(path.len() as u64)));
    for addr in path {
        data.extend_from_slice(&encode_address_word(addr));
    }
    data
}

/// Encoding swap router V2.
/// `function` salah satu varian swapExact* (dengan/tanpa
/// SupportingFeeOnTransferTokens); parameter:
/// - token->token: (amountIn, amountOutMin, path, to, deadline)
/// - native->token: (amountOutMin, path, to, deadline) value=amountIn
/// - token->native: (amountIn, amountOutMin, path, to, deadline)
pub fn swap_data(
    function_signature: &str,
    amount_in: Option<U256>,
    amount_out_min: U256,
    path: &[[u8; 20]],
    to: &[u8; 20],
    deadline: U256,
) -> Vec<u8> {
    // Kepala: [amountIn?] amountOutMin, offset path, to, deadline
    let head_words = if amount_in.is_some() { 5 } else { 4 };
    let mut data = selector(function_signature).to_vec();
    if let Some(amount) = amount_in {
        data.extend_from_slice(&encode_u256_word(amount));
    }
    data.extend_from_slice(&encode_u256_word(amount_out_min));
    data.extend_from_slice(&encode_u256_word(U256::from((head_words * 32) as u64)));
    data.extend_from_slice(&encode_address_word(to));
    data.extend_from_slice(&encode_u256_word(deadline));
    data.extend_from_slice(&encode_u256_word(U256::from(path.len() as u64)));
    for addr in path {
        data.extend_from_slice(&encode_address_word(addr));
    }
    data
}

// -------------------------------------------------------------- decoding

pub fn decode_u256(data: &[u8]) -> WalletResult<U256> {
    if data.len() < 32 {
        return Err(WalletError::Crypto(format!(
            "respons ABI terlalu pendek: {} byte",
            data.len()
        )));
    }
    Ok(U256::from_be_slice(&data[..32]))
}

pub fn decode_address(data: &[u8]) -> WalletResult<[u8; 20]> {
    if data.len() < 32 {
        return Err(WalletError::Crypto("respons ABI alamat terlalu pendek".into()));
    }
    let mut out = [0u8; 20];
    out.copy_from_slice(&data[12..32]);
    Ok(out)
}

/// Decode string ABI dinamis (name()/symbol()). Sebagian token lama
/// mengembalikan bytes32; tangani keduanya.
pub fn decode_string(data: &[u8]) -> WalletResult<String> {
    if data.len() >= 64 {
        let offset = decode_u256(&data[..32])?;
        if offset == U256::from(32u64) {
            let len = decode_u256(&data[32..64])?;
            let len: usize = len
                .try_into()
                .map_err(|_| WalletError::Crypto("panjang string ABI tidak wajar".into()))?;
            if len > 512 || data.len() < 64 + len {
                return Err(WalletError::Crypto("string ABI terpotong".into()));
            }
            return String::from_utf8(data[64..64 + len].to_vec())
                .map_err(|_| WalletError::Crypto("string ABI bukan UTF-8".into()));
        }
    }
    if data.len() >= 32 {
        // bytes32 gaya token lama (mis. MKR): teks di kiri, padding nol.
        let end = data[..32].iter().position(|b| *b == 0).unwrap_or(32);
        return String::from_utf8(data[..end].to_vec())
            .map_err(|_| WalletError::Crypto("bytes32 bukan UTF-8".into()));
    }
    Err(WalletError::Crypto("respons string ABI kosong".into()))
}

/// Decode uint256[] (hasil getAmountsOut).
pub fn decode_u256_array(data: &[u8]) -> WalletResult<Vec<U256>> {
    if data.len() < 64 {
        return Err(WalletError::Crypto("respons array ABI terlalu pendek".into()));
    }
    let offset: usize = decode_u256(&data[..32])?
        .try_into()
        .map_err(|_| WalletError::Crypto("offset array ABI tidak wajar".into()))?;
    if data.len() < offset + 32 {
        return Err(WalletError::Crypto("array ABI terpotong".into()));
    }
    let len: usize = decode_u256(&data[offset..offset + 32])?
        .try_into()
        .map_err(|_| WalletError::Crypto("panjang array ABI tidak wajar".into()))?;
    if len > 64 || data.len() < offset + 32 + len * 32 {
        return Err(WalletError::Crypto("array ABI terpotong".into()));
    }
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let start = offset + 32 + i * 32;
        out.push(U256::from_be_slice(&data[start..start + 32]));
    }
    Ok(out)
}

/// Apakah bytecode mengandung selector fungsi tertentu?
/// Analisis statis kasar untuk inspector (bukan bukti fungsi bisa
/// dipanggil — selector bisa muncul sebagai data). Hasilnya dipakai
/// sebagai indikator risiko dengan alasan eksplisit, bukan vonis.
pub fn bytecode_contains_selector(bytecode: &[u8], signature: &str) -> bool {
    let sel = selector(signature);
    bytecode.windows(4).any(|w| w == sel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_selectors() {
        // Selector ERC-20 yang dikenal publik.
        assert_eq!(hex::encode(selector("transfer(address,uint256)")), "a9059cbb");
        assert_eq!(hex::encode(selector("balanceOf(address)")), "70a08231");
        assert_eq!(hex::encode(selector("approve(address,uint256)")), "095ea7b3");
        assert_eq!(hex::encode(selector("allowance(address,address)")), "dd62ed3e");
        assert_eq!(hex::encode(selector("name()")), "06fdde03");
        assert_eq!(hex::encode(selector("symbol()")), "95d89b41");
        assert_eq!(hex::encode(selector("decimals()")), "313ce567");
    }

    #[test]
    fn transfer_encoding_layout() {
        let to = parse_address("0x9858EfFD232B4033E47d90003D41EC34EcaEda94").unwrap();
        let data = transfer_data(&to, U256::from(1_000_000u64));
        assert_eq!(data.len(), 4 + 64);
        assert_eq!(&data[4..16], &[0u8; 12]);
        assert_eq!(decode_u256(&data[36..68]).unwrap(), U256::from(1_000_000u64));
    }

    #[test]
    fn decode_string_dynamic_and_bytes32() {
        let mut data = Vec::new();
        data.extend_from_slice(&encode_u256_word(U256::from(32u64)));
        data.extend_from_slice(&encode_u256_word(U256::from(4u64)));
        let mut word = [0u8; 32];
        word[..4].copy_from_slice(b"USDT");
        data.extend_from_slice(&word);
        assert_eq!(decode_string(&data).unwrap(), "USDT");

        let mut legacy = [0u8; 32];
        legacy[..3].copy_from_slice(b"MKR");
        assert_eq!(decode_string(&legacy).unwrap(), "MKR");
    }

    #[test]
    fn decode_amounts_out_array() {
        let mut data = Vec::new();
        data.extend_from_slice(&encode_u256_word(U256::from(32u64)));
        data.extend_from_slice(&encode_u256_word(U256::from(2u64)));
        data.extend_from_slice(&encode_u256_word(U256::from(100u64)));
        data.extend_from_slice(&encode_u256_word(U256::from(95u64)));
        assert_eq!(
            decode_u256_array(&data).unwrap(),
            vec![U256::from(100u64), U256::from(95u64)]
        );
    }

    #[test]
    fn get_amounts_out_encoding() {
        let a = parse_address("0xbb4CdB9CBd36B01bD1cBaEBF2De08d9173bc095c").unwrap();
        let b = parse_address("0x55d398326f99059fF775485246999027B3197955").unwrap();
        let data = get_amounts_out_data(U256::from(1000u64), &[a, b]);
        // selector + amount + offset + len + 2 alamat
        assert_eq!(data.len(), 4 + 32 * 5);
        assert_eq!(decode_u256(&data[36..68]).unwrap(), U256::from(64u64));
    }
}
