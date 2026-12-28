//! Hashing EIP-712 typed data v4 untuk `eth_signTypedData_v4`
//! (WalletConnect).
//!
//! Tipe yang didukung: `address`, `bool`, `string`, `bytes`,
//! `bytes1..32`, `uint8..256`, `int8..256` (termasuk alias
//! `uint`/`int`), array dinamis `T[]` dan tetap `T[k]`, serta struct
//! bersarang yang terdaftar di `types`. Tipe lain (mis. `fixed`,
//! tuple) ditolak dengan error jujur — tidak pernah tanda tangan
//! membabi buta atas data yang tidak dipahami.

use crate::keccak256;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use wallet_core::{WalletError, WalletResult};

#[derive(Debug, Clone)]
struct Field {
    name: String,
    ty: String,
}

type Types = HashMap<String, Vec<Field>>;

fn invalid(message: impl Into<String>) -> WalletError {
    WalletError::InvalidInput(format!("typed data tidak didukung: {}", message.into()))
}

/// Hitung hash akhir EIP-712: keccak(0x1901 || domainSeparator || hashStruct(message)).
pub fn typed_data_hash(typed_data: &Value) -> WalletResult<[u8; 32]> {
    let types = parse_types(typed_data)?;
    let primary_type = typed_data
        .get("primaryType")
        .and_then(|v| v.as_str())
        .ok_or_else(|| invalid("primaryType wajib ada"))?;
    if primary_type == "EIP712Domain" {
        return Err(invalid("primaryType tidak boleh EIP712Domain"));
    }
    let domain = typed_data.get("domain").cloned().unwrap_or(Value::Null);
    let message = typed_data
        .get("message")
        .ok_or_else(|| invalid("message wajib ada"))?;

    let domain_separator = domain_separator(&types, &domain)?;
    let message_hash = hash_struct(&types, primary_type, message)?;
    let mut data = Vec::with_capacity(2 + 32 + 32);
    data.extend_from_slice(&[0x19, 0x01]);
    data.extend_from_slice(&domain_separator);
    data.extend_from_slice(&message_hash);
    Ok(keccak256(&data))
}

/// Tanda tangani typed data; kembalikan (signature 0x.., alamat).
pub fn sign_typed_data(
    seed: &[u8; 64],
    typed_data: &Value,
) -> WalletResult<(String, String)> {
    let hash = typed_data_hash(typed_data)?;
    let (signature, address) = crate::sign_hash(seed, &hash)?;
    Ok((format!("0x{}", hex::encode(signature)), address))
}

fn parse_types(typed_data: &Value) -> WalletResult<Types> {
    let raw = typed_data
        .get("types")
        .and_then(|v| v.as_object())
        .ok_or_else(|| invalid("types wajib objek"))?;
    let mut types = Types::new();
    for (name, fields) in raw {
        let fields = fields
            .as_array()
            .ok_or_else(|| invalid(format!("types.{name} wajib array")))?;
        let mut parsed = Vec::new();
        for field in fields {
            let field_name = field
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| invalid(format!("field di {name} tanpa name")))?;
            let field_type = field
                .get("type")
                .and_then(|v| v.as_str())
                .ok_or_else(|| invalid(format!("field {name}.{field_name} tanpa type")))?;
            parsed.push(Field {
                name: field_name.to_string(),
                ty: field_type.trim().to_string(),
            });
        }
        types.insert(name.clone(), parsed);
    }
    Ok(types)
}

/// Tipe dasar dari tipe array: "Person[]" -> "Person", "uint256[3]" -> "uint256".
fn base_type(ty: &str) -> &str {
    match ty.find('[') {
        Some(idx) => &ty[..idx],
        None => ty,
    }
}

fn is_atomic(ty: &str) -> bool {
    ty == "address"
        || ty == "bool"
        || ty == "string"
        || ty == "bytes"
        || parse_int_type(ty).is_some()
        || parse_bytes_n(ty).is_some()
}

/// (signed, bits) untuk uintN/intN/uint/int.
fn parse_int_type(ty: &str) -> Option<(bool, u32)> {
    let (signed, rest) = if let Some(rest) = ty.strip_prefix("uint") {
        (false, rest)
    } else if let Some(rest) = ty.strip_prefix("int") {
        (true, rest)
    } else {
        return None;
    };
    if rest.is_empty() {
        return Some((signed, 256));
    }
    let bits: u32 = rest.parse().ok()?;
    if bits == 0 || bits > 256 || bits % 8 != 0 {
        return None;
    }
    Some((signed, bits))
}

fn parse_bytes_n(ty: &str) -> Option<usize> {
    let rest = ty.strip_prefix("bytes")?;
    if rest.is_empty() {
        return None; // "bytes" dinamis, bukan bytesN
    }
    let n: usize = rest.parse().ok()?;
    if (1..=32).contains(&n) {
        Some(n)
    } else {
        None
    }
}

/// Kumpulkan dependensi struct (transitif) untuk encodeType.
fn collect_dependencies(
    types: &Types,
    ty: &str,
    found: &mut BTreeSet<String>,
) -> WalletResult<()> {
    let fields = types
        .get(ty)
        .ok_or_else(|| invalid(format!("tipe struct '{ty}' tidak ada di types")))?;
    for field in fields {
        let base = base_type(&field.ty);
        if types.contains_key(base) && !found.contains(base) {
            found.insert(base.to_string());
            collect_dependencies(types, base, found)?;
        } else if !types.contains_key(base) && !is_atomic(base) {
            return Err(invalid(format!(
                "tipe '{}' pada {}.{} tidak dikenal",
                field.ty, ty, field.name
            )));
        }
    }
    Ok(())
}

/// encodeType: tipe utama dulu, dependensi terurut alfabet.
fn encode_type(types: &Types, primary: &str) -> WalletResult<String> {
    if !types.contains_key(primary) {
        return Err(invalid(format!("tipe struct '{primary}' tidak ada di types")));
    }
    let mut deps = BTreeSet::new();
    collect_dependencies(types, primary, &mut deps)?;
    deps.remove(primary);
    let mut out = String::new();
    for name in std::iter::once(primary.to_string()).chain(deps) {
        let fields = &types[&name];
        out.push_str(&name);
        out.push('(');
        let parts: Vec<String> = fields
            .iter()
            .map(|f| format!("{} {}", f.ty, f.name))
            .collect();
        out.push_str(&parts.join(","));
        out.push(')');
    }
    Ok(out)
}

fn type_hash(types: &Types, primary: &str) -> WalletResult<[u8; 32]> {
    Ok(keccak256(encode_type(types, primary)?.as_bytes()))
}

fn hash_struct(types: &Types, ty: &str, value: &Value) -> WalletResult<[u8; 32]> {
    let fields = types
        .get(ty)
        .ok_or_else(|| invalid(format!("tipe struct '{ty}' tidak ada di types")))?;
    let object = value
        .as_object()
        .ok_or_else(|| invalid(format!("nilai struct {ty} wajib objek")))?;
    let mut data = Vec::new();
    data.extend_from_slice(&type_hash(types, ty)?);
    for field in fields {
        let field_value = object.get(&field.name).ok_or_else(|| {
            invalid(format!("field {}.{} hilang dari message/domain", ty, field.name))
        })?;
        data.extend_from_slice(&encode_value(types, &field.ty, field_value)?);
    }
    Ok(keccak256(&data))
}

fn domain_separator(types: &Types, domain: &Value) -> WalletResult<[u8; 32]> {
    if types.contains_key("EIP712Domain") {
        if domain.is_null() {
            return Err(invalid("domain wajib ada"));
        }
        return hash_struct(types, "EIP712Domain", domain);
    }
    // Tanpa definisi EIP712Domain: susun dari field domain yang ada,
    // urutan kanonis EIP-712.
    let object = domain
        .as_object()
        .ok_or_else(|| invalid("domain wajib objek"))?;
    let canonical: [(&str, &str); 5] = [
        ("name", "string"),
        ("version", "string"),
        ("chainId", "uint256"),
        ("verifyingContract", "address"),
        ("salt", "bytes32"),
    ];
    let mut fields = Vec::new();
    for (name, ty) in canonical {
        if object.contains_key(name) {
            fields.push(Field { name: name.to_string(), ty: ty.to_string() });
        }
    }
    if fields.is_empty() {
        return Err(invalid("domain kosong"));
    }
    let mut with_domain = types.clone();
    with_domain.insert("EIP712Domain".to_string(), fields);
    hash_struct(&with_domain, "EIP712Domain", domain)
}

/// encodeData satu nilai -> 32 byte.
fn encode_value(types: &Types, ty: &str, value: &Value) -> WalletResult<[u8; 32]> {
    // Array: T[] atau T[k] (termasuk bersarang T[][]).
    if let Some(open) = ty.rfind('[') {
        if !ty.ends_with(']') {
            return Err(invalid(format!("tipe array '{ty}' rusak")));
        }
        let inner = &ty[..open];
        let size_text = &ty[open + 1..ty.len() - 1];
        let items = value
            .as_array()
            .ok_or_else(|| invalid(format!("nilai {ty} wajib array")))?;
        if !size_text.is_empty() {
            let expected: usize = size_text
                .parse()
                .map_err(|_| invalid(format!("ukuran array '{ty}' rusak")))?;
            if items.len() != expected {
                return Err(invalid(format!(
                    "array {ty} berisi {} elemen, harus {expected}",
                    items.len()
                )));
            }
        }
        let mut data = Vec::new();
        for item in items {
            data.extend_from_slice(&encode_value(types, inner, item)?);
        }
        return Ok(keccak256(&data));
    }

    // Struct bersarang.
    if types.contains_key(ty) {
        return hash_struct(types, ty, value);
    }

    match ty {
        "address" => {
            let text = value
                .as_str()
                .ok_or_else(|| invalid("address wajib string 0x"))?;
            let bytes = crate::abi::parse_address(text)
                .map_err(|_| invalid(format!("address '{text}' tidak valid")))?;
            Ok(crate::abi::encode_address_word(&bytes))
        }
        "bool" => {
            let flag = value
                .as_bool()
                .ok_or_else(|| invalid("bool wajib true/false"))?;
            let mut word = [0u8; 32];
            word[31] = flag as u8;
            Ok(word)
        }
        "string" => {
            let text = value
                .as_str()
                .ok_or_else(|| invalid("string wajib teks"))?;
            Ok(keccak256(text.as_bytes()))
        }
        "bytes" => {
            let bytes = parse_hex_bytes(value)?;
            Ok(keccak256(&bytes))
        }
        _ => {
            if let Some(n) = parse_bytes_n(ty) {
                let bytes = parse_hex_bytes(value)?;
                if bytes.len() != n {
                    return Err(invalid(format!(
                        "{ty} harus {n} byte, dapat {} byte",
                        bytes.len()
                    )));
                }
                let mut word = [0u8; 32];
                word[..n].copy_from_slice(&bytes);
                return Ok(word);
            }
            if let Some((signed, bits)) = parse_int_type(ty) {
                return encode_int(value, signed, bits, ty);
            }
            Err(invalid(format!("tipe '{ty}' tidak didukung")))
        }
    }
}

fn parse_hex_bytes(value: &Value) -> WalletResult<Vec<u8>> {
    let text = value
        .as_str()
        .ok_or_else(|| invalid("bytes wajib string hex 0x"))?;
    let stripped = text.strip_prefix("0x").unwrap_or(text);
    if stripped.is_empty() {
        return Ok(Vec::new());
    }
    hex::decode(stripped).map_err(|_| invalid("bytes bukan hex valid"))
}

/// Integer dari JSON number / string desimal / string hex 0x,
/// menjadi word 32 byte two's complement dengan cek rentang.
fn encode_int(value: &Value, signed: bool, bits: u32, ty: &str) -> WalletResult<[u8; 32]> {
    let (negative, magnitude) = parse_int_magnitude(value)?;
    if negative && !signed {
        return Err(invalid(format!("{ty} tidak boleh negatif")));
    }
    // magnitude: 32 byte big-endian.
    let word = if negative {
        // Two's complement: invert + 1.
        let mut w = magnitude;
        for byte in w.iter_mut() {
            *byte = !*byte;
        }
        let mut carry = 1u16;
        for byte in w.iter_mut().rev() {
            let sum = *byte as u16 + carry;
            *byte = (sum & 0xff) as u8;
            carry = sum >> 8;
        }
        w
    } else {
        magnitude
    };
    // Cek rentang: bit di atas `bits` harus sign-extension yang konsisten.
    if bits < 256 {
        let sign_bit_set = {
            let byte_index = 31 - ((bits - 1) / 8) as usize;
            let bit_index = (bits - 1) % 8;
            word[byte_index] & (1u8 << bit_index) != 0
        };
        if signed && negative != sign_bit_set {
            return Err(invalid(format!("nilai di luar rentang {ty}")));
        }
        if !signed && sign_bit_set && bits < 256 {
            // Untuk uintN, bit tertinggi yang boleh adalah bits-1;
            // pemeriksaan di bawah menangkap bit di atasnya.
        }
        for bit in bits..256 {
            let byte_index = 31 - (bit / 8) as usize;
            let bit_index = bit % 8;
            let set = word[byte_index] & (1u8 << bit_index) != 0;
            let expected = signed && negative;
            if set != expected {
                return Err(invalid(format!("nilai di luar rentang {ty}")));
            }
        }
    }
    Ok(word)
}

/// (negatif, magnitude 32 byte BE). Menolak overflow > 256 bit.
fn parse_int_magnitude(value: &Value) -> WalletResult<(bool, [u8; 32])> {
    if let Some(n) = value.as_u64() {
        let mut word = [0u8; 32];
        word[24..].copy_from_slice(&n.to_be_bytes());
        return Ok((false, word));
    }
    if let Some(n) = value.as_i64() {
        return Ok((n < 0, {
            let mut word = [0u8; 32];
            word[24..].copy_from_slice(&n.unsigned_abs().to_be_bytes());
            word
        }));
    }
    let text = value
        .as_str()
        .ok_or_else(|| invalid("integer wajib angka atau string desimal/hex"))?
        .trim();
    let (negative, rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let mut word = [0u8; 32];
    if let Some(hex_text) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        if hex_text.is_empty() || hex_text.len() > 64 {
            return Err(invalid("integer hex tidak wajar"));
        }
        let padded = format!("{:0>64}", hex_text);
        let bytes = hex::decode(&padded).map_err(|_| invalid("integer hex tidak valid"))?;
        word.copy_from_slice(&bytes);
        return Ok((negative, word));
    }
    if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_digit()) {
        return Err(invalid("integer desimal tidak valid"));
    }
    // Akumulasi desimal ke 32 byte dengan cek overflow.
    for digit in rest.bytes() {
        let mut carry = (digit - b'0') as u32;
        for byte in word.iter_mut().rev() {
            let cur = *byte as u32 * 10 + carry;
            *byte = (cur & 0xff) as u8;
            carry = cur >> 8;
        }
        if carry > 0 {
            return Err(invalid("integer melebihi 256 bit"));
        }
    }
    Ok((negative, word))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mail_typed_data() -> Value {
        // Contoh kanonis EIP-712 (Ether Mail).
        json!({
            "types": {
                "EIP712Domain": [
                    {"name": "name", "type": "string"},
                    {"name": "version", "type": "string"},
                    {"name": "chainId", "type": "uint256"},
                    {"name": "verifyingContract", "type": "address"}
                ],
                "Person": [
                    {"name": "name", "type": "string"},
                    {"name": "wallet", "type": "address"}
                ],
                "Mail": [
                    {"name": "from", "type": "Person"},
                    {"name": "to", "type": "Person"},
                    {"name": "contents", "type": "string"}
                ]
            },
            "primaryType": "Mail",
            "domain": {
                "name": "Ether Mail",
                "version": "1",
                "chainId": 1,
                "verifyingContract": "0xCcCCccccCCCCcCCCCCCcCcCccCcCCCcCcccccccC"
            },
            "message": {
                "from": {"name": "Cow", "wallet": "0x9858EfFD232B4033E47d90003D41EC34EcaEda94"},
                "to": {"name": "Bob", "wallet": "0xbBbBBBBbbBBBbbbBbbBbbbbBBbBbbbbBbBbbBBbB"},
                "contents": "Hello, Bob!"
            }
        })
    }

    #[test]
    fn encode_type_orders_dependencies() {
        let types = parse_types(&mail_typed_data()).unwrap();
        assert_eq!(
            encode_type(&types, "Mail").unwrap(),
            "Mail(Person from,Person to,string contents)Person(string name,address wallet)"
        );
        assert_eq!(
            encode_type(&types, "EIP712Domain").unwrap(),
            "EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)"
        );
    }

    #[test]
    fn hash_struct_matches_manual_composition() {
        // Komposisi manual independen: typeHash || encodeData field.
        let typed = json!({
            "types": {
                "EIP712Domain": [{"name": "name", "type": "string"}],
                "Simple": [
                    {"name": "amount", "type": "uint256"},
                    {"name": "active", "type": "bool"},
                    {"name": "note", "type": "string"}
                ]
            },
            "primaryType": "Simple",
            "domain": {"name": "Nexora"},
            "message": {"amount": "1000", "active": true, "note": "halo"}
        });
        let types = parse_types(&typed).unwrap();
        let manual_domain = {
            let mut data = Vec::new();
            data.extend_from_slice(&keccak256(b"EIP712Domain(string name)"));
            data.extend_from_slice(&keccak256(b"Nexora"));
            keccak256(&data)
        };
        assert_eq!(domain_separator(&types, &typed["domain"]).unwrap(), manual_domain);
        let manual_message = {
            let mut data = Vec::new();
            data.extend_from_slice(&keccak256(b"Simple(uint256 amount,bool active,string note)"));
            let mut amount = [0u8; 32];
            amount[30] = 0x03;
            amount[31] = 0xe8; // 1000
            data.extend_from_slice(&amount);
            let mut active = [0u8; 32];
            active[31] = 1;
            data.extend_from_slice(&active);
            data.extend_from_slice(&keccak256(b"halo"));
            keccak256(&data)
        };
        assert_eq!(
            hash_struct(&types, "Simple", &typed["message"]).unwrap(),
            manual_message
        );
        let mut final_data = vec![0x19, 0x01];
        final_data.extend_from_slice(&manual_domain);
        final_data.extend_from_slice(&manual_message);
        assert_eq!(typed_data_hash(&typed).unwrap(), keccak256(&final_data));
    }

    #[test]
    fn sign_typed_data_recovers_address() {
        let seed = wallet_crypto::mnemonic_to_seed(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
        )
        .unwrap();
        let typed = mail_typed_data();
        let (signature, address) = sign_typed_data(&seed, &typed).unwrap();
        assert_eq!(address, "0x9858EfFD232B4033E47d90003D41EC34EcaEda94");
        let bytes = hex::decode(signature.strip_prefix("0x").unwrap()).unwrap();
        let hash = typed_data_hash(&typed).unwrap();
        let sig = k256::ecdsa::Signature::from_slice(&bytes[..64]).unwrap();
        let recid = k256::ecdsa::RecoveryId::from_byte(bytes[64] - 27).unwrap();
        let recovered =
            k256::ecdsa::VerifyingKey::recover_from_prehash(&hash, &sig, recid).unwrap();
        let key = wallet_crypto::derive_secp256k1(&seed, crate::DERIVATION_PATH).unwrap();
        assert_eq!(recovered, *key.verifying_key());
    }

    #[test]
    fn arrays_and_int_variants() {
        let typed = json!({
            "types": {
                "EIP712Domain": [{"name": "chainId", "type": "uint256"}],
                "Batch": [
                    {"name": "amounts", "type": "uint256[]"},
                    {"name": "delta", "type": "int128"},
                    {"name": "tag", "type": "bytes4"},
                    {"name": "recipients", "type": "address[2]"}
                ]
            },
            "primaryType": "Batch",
            "domain": {"chainId": "0x38"},
            "message": {
                "amounts": [1, "2", "0x3"],
                "delta": "-5",
                "tag": "0xdeadbeef",
                "recipients": [
                    "0x9858EfFD232B4033E47d90003D41EC34EcaEda94",
                    "0xbBbBBBBbbBBBbbbBbbBbbbbBBbBbbbbBbBbbBBbB"
                ]
            }
        });
        assert!(typed_data_hash(&typed).is_ok());
        // int128 negatif word = two's complement.
        let word = encode_int(&json!("-5"), true, 128, "int128").unwrap();
        assert_eq!(&word[..16], &[0xffu8; 16]);
        assert_eq!(word[31], 0xfb);
        // Di luar rentang ditolak.
        assert!(encode_int(&json!("256"), false, 8, "uint8").is_err());
        assert!(encode_int(&json!("-1"), false, 256, "uint256").is_err());
        assert!(encode_int(&json!("128"), true, 8, "int8").is_err());
        assert!(encode_int(&json!("-128"), true, 8, "int8").is_ok());
    }

    #[test]
    fn unsupported_types_rejected_honestly() {
        let typed = json!({
            "types": {
                "EIP712Domain": [{"name": "name", "type": "string"}],
                "Weird": [{"name": "x", "type": "fixed128x18"}]
            },
            "primaryType": "Weird",
            "domain": {"name": "Nexora"},
            "message": {"x": "1.5"}
        });
        assert!(typed_data_hash(&typed).is_err());
        // Field hilang ditolak.
        let missing = json!({
            "types": {
                "EIP712Domain": [{"name": "name", "type": "string"}],
                "Simple": [{"name": "amount", "type": "uint256"}]
            },
            "primaryType": "Simple",
            "domain": {"name": "Nexora"},
            "message": {}
        });
        assert!(typed_data_hash(&missing).is_err());
    }

    #[test]
    fn domain_without_eip712domain_type() {
        let typed = json!({
            "types": {
                "Simple": [{"name": "amount", "type": "uint256"}]
            },
            "primaryType": "Simple",
            "domain": {"name": "Nexora", "chainId": 56},
            "message": {"amount": 7}
        });
        assert!(typed_data_hash(&typed).is_ok());
    }
}
