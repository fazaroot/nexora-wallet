//! Gasless USDT via Pimlico ERC-20 Paymaster (v1.2.0).
//!
//! Pengguna tanpa koin native mengirim USDT; Pimlico membayar gas
//! native dan memotong ongkos dari USDT yang sama dalam satu
//! UserOperation ERC-4337 (EntryPoint 0.8) dari EOA yang didelegasikan
//! EIP-7702 ke Simple7702Account. Aplikasi tidak menalangi gas dan
//! tidak ada deposit gas dari kita; markup Pimlico (10% pay-as-you-go)
//! tercermin di exchangeRate quote.
//!
//! Keamanan:
//! - API key Pimlico milik pengguna, hanya dikirim ke api.pimlico.io,
//!   tidak di-log, tidak ikut backup.
//! - Delegasi hanya ke Simple7702 implementation yang dikenal;
//!   delegasi asing = blokir. Delegasi pertama wajib pengakuan
//!   eksplisit + password (ditegakkan di sini, bukan hanya UI).
//! - Approval ke paymaster persis maxCost quote, tidak pernah
//!   unlimited (dummy approval max hanya di calldata estimasi yang
//!   tidak pernah ditandatangani/dikirim).
//! - Signing lokal; private key/frasa tidak pernah keluar perangkat.

use crate::net;
use crate::ops;
use crate::{require_str, App};
use serde_json::{json, Value};
use wallet_core::{format_units, parse_units, WalletError, WalletResult};
use wallet_evm::aa::{
    self, AaCall, Authorization7702, DelegationStatus, PackedUserOp,
    ENTRY_POINT_08, PIMLICO_ERC20_PAYMASTER_08, SIMPLE_7702_IMPLEMENTATION,
};
use wallet_evm::abi;
use wallet_evm::U256;

pub struct GaslessChain {
    pub network_id: &'static str,
    pub chain_id: u64,
    pub token: &'static str,
    pub decimals: u8,
}

/// USDT resmi yang didukung ERC-20 Paymaster Pimlico (docs supported
/// tokens, diverifikasi 2026-12-29 termasuk alamat BSC persis).
pub const GASLESS_CHAINS: &[GaslessChain] = &[
    GaslessChain {
        network_id: "bnb",
        chain_id: 56,
        token: "0x55d398326f99059fF775485246999027B3197955",
        decimals: 18,
    },
    GaslessChain {
        network_id: "ethereum",
        chain_id: 1,
        token: "0xdAC17F958D2ee523a2206206994597C13D831ec7",
        decimals: 6,
    },
    GaslessChain {
        network_id: "polygon",
        chain_id: 137,
        token: "0xc2132D05D31c914a87C6611C10748AEb04B58e8F",
        decimals: 6,
    },
];

fn gasless_chain(network_id: &str) -> WalletResult<&'static GaslessChain> {
    GASLESS_CHAINS
        .iter()
        .find(|c| c.network_id == network_id)
        .ok_or_else(|| {
            WalletError::InvalidInput(format!(
                "gasless Pimlico hanya untuk USDT di BNB Smart Chain, Ethereum, dan Polygon; jaringan '{network_id}' tidak didukung"
            ))
        })
}

// ------------------------------------------------------------ Pimlico RPC

fn pimlico_url(chain_id: u64, api_key: &str) -> String {
    // API key divalidasi charset aman saat disimpan.
    format!("https://api.pimlico.io/v2/{chain_id}/rpc?apikey={api_key}")
}

/// Petakan kegagalan HTTP Pimlico ke pesan spesifik. Body respons
/// tidak pernah diteruskan mentah; API key tidak pernah muncul.
pub fn pimlico_http_error(status: u16) -> WalletError {
    match status {
        401 => WalletError::Network(
            "Pimlico menolak API key (HTTP 401). Periksa API key Pimlico di Pengaturan; \
             pastikan key aktif dan tidak ada spasi saat menempel."
                .into(),
        ),
        403 => WalletError::Network(
            "Pimlico menolak permintaan (HTTP 403). Kemungkinan plan akun Pimlico-mu belum \
             mencakup mainnet/ERC-20 Paymaster: plan gratis hanya testnet, mainnet butuh \
             pay-as-you-go (kartu terdaftar di dashboard Pimlico)."
                .into(),
        ),
        429 => WalletError::Network(
            "Pimlico membatasi permintaan (HTTP 429 / rate limit atau kredit habis). \
             Coba lagi beberapa saat lagi atau periksa kuota di dashboard Pimlico."
                .into(),
        ),
        500..=599 => WalletError::Network(format!(
            "Server Pimlico sedang bermasalah (HTTP {status}). Coba lagi beberapa saat lagi, \
             atau kirim biasa bila punya koin native untuk gas."
        )),
        _ => WalletError::Network(format!(
            "Pimlico tidak merespons dengan benar (HTTP {status}). Coba lagi beberapa saat lagi."
        )),
    }
}

/// Petakan error JSON-RPC Pimlico/bundler ke pesan spesifik.
pub fn pimlico_rpc_error(method: &str, message: &str) -> WalletError {
    let clean = wallet_core::sanitize_external_error(message);
    let lower = message.to_lowercase();
    if lower.contains("api key") || lower.contains("unauthorized") {
        return pimlico_http_error(401);
    }
    if lower.contains("not supported") || lower.contains("unsupported") {
        return WalletError::Network(format!(
            "Pimlico menyatakan permintaan ini tidak didukung di jaringan/token ini ({clean}). \
             Kirim biasa bila punya koin native untuk gas."
        ));
    }
    if lower.contains("insufficient") || lower.contains("balance") {
        return WalletError::InvalidInput(format!(
            "Saldo USDT tidak cukup untuk jumlah kirim + ongkos gas menurut Pimlico ({clean}). \
             Kurangi jumlah kirim agar sisa saldo menutup ongkos."
        ));
    }
    WalletError::Network(format!(
        "Pimlico/bundler menolak {method}: {clean}. Quote bisa kedaluwarsa (10 menit); \
         buat pratinjau baru lalu coba lagi, atau kirim biasa bila punya koin native."
    ))
}

fn pimlico_rpc(chain_id: u64, api_key: &str, method: &str, params: Value) -> WalletResult<Value> {
    let url = pimlico_url(chain_id, api_key);
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params,
    });
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(10))
        .timeout_read(std::time::Duration::from_secs(30))
        .timeout_write(std::time::Duration::from_secs(10))
        .user_agent(concat!("NEXORA-Wallet/", env!("CARGO_PKG_VERSION")))
        .build();
    let response = match agent.post(&url).send_json(request) {
        Ok(response) => response,
        Err(ureq::Error::Status(code, _)) => return Err(pimlico_http_error(code)),
        Err(ureq::Error::Transport(t)) => {
            return Err(WalletError::Network(format!(
                "Koneksi ke Pimlico gagal ({}). Periksa internet, lalu coba lagi.",
                wallet_core::sanitize_external_error(&t.to_string())
            )))
        }
    };
    let body: Value = response.into_json().map_err(|_| {
        WalletError::Network("Respons Pimlico tidak terbaca. Coba lagi.".into())
    })?;
    if let Some(error) = body.get("error") {
        let message = error
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("error tidak dikenal");
        return Err(pimlico_rpc_error(method, message));
    }
    body.get("result").cloned().ok_or_else(|| {
        WalletError::Network(format!("Pimlico {method} memberi respons kosong."))
    })
}

// --------------------------------------------------------------- helpers

fn hex_quantity(value: U256) -> String {
    format!("0x{value:x}")
}

fn parse_hex_field(value: &Value, field: &str) -> WalletResult<U256> {
    let text = value
        .get(field)
        .ok_or_else(|| WalletError::Network(format!("Respons Pimlico tanpa field {field}.")))?;
    net::parse_hex_u256(text)
        .map_err(|_| WalletError::Network(format!("Field {field} dari Pimlico tidak valid.")))
}

#[derive(Debug, Clone)]
pub struct TokenQuote {
    pub paymaster: String,
    pub post_op_gas: U256,
    pub exchange_rate: U256,
}

/// Parse hasil pimlico_getTokenQuotes; quote absen = token tidak
/// didukung. Paymaster wajib sama dengan ERC-20 Paymaster EP 0.8 yang
/// dikenal, selain itu blokir (jangan approve spender asing).
pub fn parse_token_quote(result: &Value, token: &str) -> WalletResult<TokenQuote> {
    let quotes = result
        .get("quotes")
        .and_then(|q| q.as_array())
        .ok_or_else(|| WalletError::Network("Respons quote Pimlico tidak valid.".into()))?;
    let quote = quotes
        .iter()
        .find(|q| {
            q.get("token")
                .and_then(|t| t.as_str())
                .map(|t| t.eq_ignore_ascii_case(token))
                .unwrap_or(false)
        })
        .ok_or_else(|| {
            WalletError::Network(
                "Pimlico tidak memberi quote untuk USDT di jaringan ini (token mungkin \
                 tidak didukung untuk akun/plan-mu). Kirim biasa bila punya koin native."
                    .into(),
            )
        })?;
    let paymaster = quote
        .get("paymaster")
        .and_then(|p| p.as_str())
        .ok_or_else(|| WalletError::Network("Quote Pimlico tanpa alamat paymaster.".into()))?
        .to_string();
    if !paymaster.eq_ignore_ascii_case(PIMLICO_ERC20_PAYMASTER_08) {
        return Err(WalletError::InvalidInput(format!(
            "DIBLOKIR Signing Guard: paymaster dari quote ({paymaster}) bukan ERC-20 Paymaster \
             Pimlico EntryPoint 0.8 yang dikenal ({PIMLICO_ERC20_PAYMASTER_08}). \
             Transaksi tidak dilanjutkan."
        )));
    }
    Ok(TokenQuote {
        paymaster: wallet_evm::validate_evm_address(&paymaster)?,
        post_op_gas: parse_hex_field(quote, "postOpGas")?,
        exchange_rate: parse_hex_field(quote, "exchangeRate")?,
    })
}

fn delegation_status(rpc: &[String], sender: &str) -> WalletResult<DelegationStatus> {
    let result = net::json_rpc_urls(rpc, "eth_getCode", json!([sender, "latest"]))?;
    let text = result
        .as_str()
        .ok_or_else(|| WalletError::Network("eth_getCode result bukan string".into()))?;
    let code = hex::decode(text.strip_prefix("0x").unwrap_or(text))
        .map_err(|_| WalletError::Network("eth_getCode result bukan hex".into()))?;
    Ok(aa::parse_delegation_code(&code))
}

fn entry_point_nonce(rpc: &[String], sender: &[u8; 20]) -> WalletResult<U256> {
    let data = aa::entry_point_get_nonce_data(sender);
    let output = ops::evm_call(rpc, ENTRY_POINT_08, &data)?;
    abi::decode_u256(&output)
}

fn eoa_nonce(rpc: &[String], sender: &str) -> WalletResult<u64> {
    let result = net::json_rpc_urls(rpc, "eth_getTransactionCount", json!([sender, "latest"]))?;
    Ok(net::parse_hex_u128(&result)? as u64)
}

fn token_allowance(
    rpc: &[String],
    token: &str,
    owner: &[u8; 20],
    spender: &[u8; 20],
) -> WalletResult<U256> {
    let output = ops::evm_call(rpc, token, &abi::allowance_data(owner, spender))?;
    abi::decode_u256(&output)
}

fn auth_json(auth: &Authorization7702) -> Value {
    json!({
        "address": wallet_evm::to_checksum_address(&auth.address),
        "chainId": format!("0x{:x}", auth.chain_id),
        "nonce": format!("0x{:x}", auth.nonce),
        "r": format!("0x{}", hex::encode(auth.r)),
        "s": format!("0x{}", hex::encode(auth.s)),
        "v": format!("0x{:x}", 27 + auth.y_parity),
        "yParity": format!("0x{:x}", auth.y_parity),
    })
}

fn user_op_json(
    op: &PackedUserOp,
    sender: &str,
    signature: &[u8],
    auth: Option<&Authorization7702>,
    needs_factory: bool,
) -> Value {
    let mut value = json!({
        "sender": sender,
        "nonce": hex_quantity(op.nonce),
        "callData": format!("0x{}", hex::encode(&op.call_data)),
        "callGasLimit": hex_quantity(op.call_gas_limit),
        "verificationGasLimit": hex_quantity(op.verification_gas_limit),
        "preVerificationGas": hex_quantity(op.pre_verification_gas),
        "maxFeePerGas": hex_quantity(op.max_fee_per_gas),
        "maxPriorityFeePerGas": hex_quantity(op.max_priority_fee_per_gas),
        "signature": format!("0x{}", hex::encode(signature)),
    });
    if let Some(paymaster) = op.paymaster {
        value["paymaster"] = json!(wallet_evm::to_checksum_address(&paymaster));
        value["paymasterVerificationGasLimit"] =
            json!(hex_quantity(op.paymaster_verification_gas_limit));
        value["paymasterPostOpGasLimit"] =
            json!(hex_quantity(op.paymaster_post_op_gas_limit));
        value["paymasterData"] = json!(format!("0x{}", hex::encode(&op.paymaster_data)));
    }
    if needs_factory {
        value["factory"] = json!("0x7702");
        value["factoryData"] = json!("0x");
    }
    if let Some(auth) = auth {
        value["eip7702Auth"] = auth_json(auth);
    }
    value
}

/// Signature dummy valid-format untuk estimasi (kunci uji publik,
/// bukan kunci pengguna; tidak pernah dipakai untuk broadcast).
fn dummy_signature() -> Vec<u8> {
    let key = wallet_crypto::SigningKey::from_slice(&[0x46u8; 32]).unwrap();
    aa::sign_hash(&[0x11u8; 32], &key).unwrap()
}

fn dummy_authorization(chain_id: u64, nonce: u64) -> Authorization7702 {
    let key = wallet_crypto::SigningKey::from_slice(&[0x46u8; 32]).unwrap();
    let implementation = abi::parse_address(SIMPLE_7702_IMPLEMENTATION).unwrap();
    aa::sign_authorization(chain_id, implementation, nonce, &key).unwrap()
}

// --------------------------------------------------------------- prepare

struct GaslessParams {
    network_id: String,
    to: String,
    amount: String,
}

fn parse_params(payload: &Value) -> WalletResult<GaslessParams> {
    let network_id = require_str(payload, "network_id")?.to_string();
    let chain = gasless_chain(&network_id)?;
    if let Some(contract) = payload
        .get("contract_address")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        if !contract.eq_ignore_ascii_case(chain.token) {
            return Err(WalletError::InvalidInput(
                "gasless hanya untuk USDT resmi jaringan ini; contract token lain tidak didukung"
                    .into(),
            ));
        }
    }
    Ok(GaslessParams {
        network_id,
        to: require_str(payload, "to")?.trim().to_string(),
        amount: require_str(payload, "amount")?.trim().to_string(),
    })
}

struct Prepared {
    chain: &'static GaslessChain,
    sender: String,
    to: String,
    amount_raw: U256,
    balance_raw: U256,
    max_fee_raw: U256,
    quote: TokenQuote,
    op: PackedUserOp,
    eoa_nonce: u64,
    needs_delegation: bool,
}

/// Siapkan UserOperation gasless lengkap (quote + estimasi + final
/// callData + paymasterData) dengan authorization dummy, agar
/// authorization asli pengguna tidak bocor ke Pimlico sebelum
/// pengakuan delegasi + password + batas ongkos lolos di execute.
fn prepare(
    app: &App,
    seed: &[u8; 64],
    params: &GaslessParams,
) -> WalletResult<Prepared> {
    let chain = gasless_chain(&params.network_id)?;
    let api_key = app.pimlico_api_key();
    if api_key.is_empty() {
        return Err(WalletError::InvalidInput(
            "Fitur gasless belum aktif: isi API key Pimlico di Pengaturan terlebih dahulu. \
             Tanpa API key, kirim biasa tetap bisa bila punya koin native untuk gas."
                .into(),
        ));
    }
    let to = wallet_evm::validate_evm_address(&params.to)?;
    let amount_raw_text = parse_units(&params.amount, chain.decimals)?;
    let amount_raw = U256::from_str_radix(&amount_raw_text, 10)
        .map_err(|_| WalletError::InvalidInput("jumlah tidak valid".into()))?;
    if amount_raw.is_zero() {
        return Err(WalletError::InvalidInput("jumlah harus lebih dari 0".into()));
    }
    let sender = wallet_evm::address_from_seed(seed)?;
    let sender_bytes = abi::parse_address(&sender)?;
    let token_bytes = abi::parse_address(chain.token)?;
    let to_bytes = abi::parse_address(&to)?;
    let rpc = app.rpc_urls(chain.network_id)?;

    let delegation = delegation_status(&rpc, &sender)?;
    if let DelegationStatus::Unknown(detail) = &delegation {
        return Err(WalletError::InvalidInput(format!(
            "DIBLOKIR Signing Guard: alamatmu di jaringan ini terdelegasi ke {detail}, \
             bukan Simple7702Account yang dikenal ({SIMPLE_7702_IMPLEMENTATION}). \
             Gasless tidak dilanjutkan. Cabut delegasi itu dulu (Pengaturan) atau periksa \
             apakah kamu pernah menandatangani upgrade akun di aplikasi lain."
        )));
    }
    let needs_delegation = delegation == DelegationStatus::None;

    let balance_raw = ops::evm_token_balance(&rpc, chain.token, &sender)?;
    if balance_raw < amount_raw {
        return Err(WalletError::InvalidInput(format!(
            "saldo USDT tidak cukup: punya {} USDT, mau kirim {} USDT (belum termasuk ongkos gas)",
            format_units(&balance_raw.to_string(), chain.decimals),
            format_units(&amount_raw.to_string(), chain.decimals)
        )));
    }

    // Harga gas bundler (wajib dari Pimlico agar op diterima).
    let gas_price = pimlico_rpc(
        chain.chain_id,
        &api_key,
        "pimlico_getUserOperationGasPrice",
        json!([]),
    )?;
    let fast = gas_price
        .get("fast")
        .cloned()
        .ok_or_else(|| WalletError::Network("Respons harga gas Pimlico tidak valid.".into()))?;
    let max_fee_per_gas = parse_hex_field(&fast, "maxFeePerGas")?;
    let max_priority_fee_per_gas = parse_hex_field(&fast, "maxPriorityFeePerGas")?;

    // Quote token.
    let quote_result = pimlico_rpc(
        chain.chain_id,
        &api_key,
        "pimlico_getTokenQuotes",
        json!([
            { "tokens": [chain.token] },
            ENTRY_POINT_08,
            format!("0x{:x}", chain.chain_id)
        ]),
    )?;
    let quote = parse_token_quote(&quote_result, chain.token)?;
    let paymaster_bytes = abi::parse_address(&quote.paymaster)?;

    let nonce = entry_point_nonce(&rpc, &sender_bytes)?;
    let eoa_nonce_value = eoa_nonce(&rpc, &sender)?;
    let implementation = abi::parse_address(SIMPLE_7702_IMPLEMENTATION)?;
    let auth = if needs_delegation {
        Some(dummy_authorization(chain.chain_id, eoa_nonce_value))
    } else {
        None
    };

    let transfer_call = AaCall {
        target: token_bytes,
        value: U256::ZERO,
        data: abi::transfer_data(&to_bytes, amount_raw),
    };
    // Dummy approval max HANYA untuk estimasi gas; calldata ini tidak
    // pernah ditandatangani atau dikirim.
    let dummy_calls = vec![
        AaCall {
            target: token_bytes,
            value: U256::ZERO,
            data: abi::approve_data(&paymaster_bytes, U256::MAX),
        },
        transfer_call.clone(),
    ];

    let mut op = PackedUserOp {
        sender: sender_bytes,
        nonce,
        init_code_for_hash: if needs_delegation {
            implementation.to_vec()
        } else {
            Vec::new()
        },
        call_data: aa::encode_execute_batch(&dummy_calls),
        max_fee_per_gas,
        max_priority_fee_per_gas,
        ..Default::default()
    };

    // Stub paymaster untuk estimasi.
    let stub = pimlico_rpc(
        chain.chain_id,
        &api_key,
        "pm_getPaymasterStubData",
        json!([
            user_op_json(&op, &sender, &dummy_signature(), auth.as_ref(), needs_delegation),
            ENTRY_POINT_08,
            format!("0x{:x}", chain.chain_id),
            { "token": chain.token }
        ]),
    )?;
    apply_paymaster_fields(&mut op, &stub)?;

    // Estimasi gas.
    let estimate = pimlico_rpc(
        chain.chain_id,
        &api_key,
        "eth_estimateUserOperationGas",
        json!([
            user_op_json(&op, &sender, &dummy_signature(), auth.as_ref(), needs_delegation),
            ENTRY_POINT_08
        ]),
    )?;
    op.pre_verification_gas = parse_hex_field(&estimate, "preVerificationGas")?;
    op.verification_gas_limit = parse_hex_field(&estimate, "verificationGasLimit")?;
    op.call_gas_limit = parse_hex_field(&estimate, "callGasLimit")?;
    if let Ok(value) = parse_hex_field(&estimate, "paymasterVerificationGasLimit") {
        op.paymaster_verification_gas_limit = value;
    }
    if let Ok(value) = parse_hex_field(&estimate, "paymasterPostOpGasLimit") {
        op.paymaster_post_op_gas_limit = value;
    }

    let max_fee_raw = aa::max_cost_in_token(
        op.pre_verification_gas,
        op.verification_gas_limit,
        op.call_gas_limit,
        op.paymaster_verification_gas_limit,
        op.paymaster_post_op_gas_limit,
        quote.post_op_gas,
        max_fee_per_gas,
        quote.exchange_rate,
    );
    if balance_raw < amount_raw + max_fee_raw {
        let max_send = balance_raw.saturating_sub(max_fee_raw);
        return Err(WalletError::InvalidInput(format!(
            "saldo USDT tidak cukup untuk kirim + ongkos gas: punya {} USDT, kirim {} USDT, \
             ongkos gas maks {} USDT. Jumlah kirim maksimum saat ini sekitar {} USDT \
             (saldo dikurangi ongkos).",
            format_units(&balance_raw.to_string(), chain.decimals),
            format_units(&amount_raw.to_string(), chain.decimals),
            format_units(&max_fee_raw.to_string(), chain.decimals),
            format_units(&max_send.to_string(), chain.decimals)
        )));
    }

    // Final calls: approval persis maxCost bila allowance kurang.
    // USDT gaya Tether: allowance nonzero -> approve 0 dulu.
    let allowance = token_allowance(&rpc, chain.token, &sender_bytes, &paymaster_bytes)?;
    let mut final_calls = Vec::new();
    if allowance < max_fee_raw {
        if !allowance.is_zero() {
            final_calls.push(AaCall {
                target: token_bytes,
                value: U256::ZERO,
                data: abi::approve_data(&paymaster_bytes, U256::ZERO),
            });
        }
        final_calls.push(AaCall {
            target: token_bytes,
            value: U256::ZERO,
            data: abi::approve_data(&paymaster_bytes, max_fee_raw),
        });
    }
    final_calls.push(transfer_call);
    op.call_data = aa::encode_execute_batch(&final_calls);

    // Paymaster data final (quote terkunci, valid 10 menit).
    let paymaster_data = pimlico_rpc(
        chain.chain_id,
        &api_key,
        "pm_getPaymasterData",
        json!([
            user_op_json(&op, &sender, &dummy_signature(), auth.as_ref(), needs_delegation),
            ENTRY_POINT_08,
            format!("0x{:x}", chain.chain_id),
            { "token": chain.token }
        ]),
    )?;
    apply_paymaster_fields(&mut op, &paymaster_data)?;
    if op.paymaster != Some(paymaster_bytes) {
        return Err(WalletError::InvalidInput(
            "DIBLOKIR Signing Guard: paymaster final berbeda dari quote. Transaksi tidak dilanjutkan."
                .into(),
        ));
    }

    Ok(Prepared {
        chain,
        sender,
        to,
        amount_raw,
        balance_raw,
        max_fee_raw,
        quote,
        op,
        eoa_nonce: eoa_nonce_value,
        needs_delegation,
    })
}

fn apply_paymaster_fields(op: &mut PackedUserOp, result: &Value) -> WalletResult<()> {
    if let Some(paymaster) = result.get("paymaster").and_then(|p| p.as_str()) {
        if !paymaster.eq_ignore_ascii_case(PIMLICO_ERC20_PAYMASTER_08) {
            return Err(WalletError::InvalidInput(format!(
                "DIBLOKIR Signing Guard: paymaster {paymaster} bukan ERC-20 Paymaster Pimlico \
                 EntryPoint 0.8 yang dikenal. Transaksi tidak dilanjutkan."
            )));
        }
        op.paymaster = Some(abi::parse_address(paymaster)?);
    }
    if let Some(data) = result.get("paymasterData").and_then(|d| d.as_str()) {
        op.paymaster_data = hex::decode(data.strip_prefix("0x").unwrap_or(data))
            .map_err(|_| WalletError::Network("paymasterData Pimlico bukan hex.".into()))?;
    }
    if let Ok(value) = parse_hex_field(result, "paymasterVerificationGasLimit") {
        op.paymaster_verification_gas_limit = value;
    }
    if let Ok(value) = parse_hex_field(result, "paymasterPostOpGasLimit") {
        op.paymaster_post_op_gas_limit = value;
    }
    Ok(())
}

fn prepared_json(app: &App, seed: &[u8; 64], prepared: &Prepared) -> Value {
    let chain = prepared.chain;
    let network = wallet_networks::network_by_id(chain.network_id).unwrap();
    let total = prepared.amount_raw + prepared.max_fee_raw;
    let remaining = prepared.balance_raw.saturating_sub(total);
    let mut warnings = ops::network_warnings(chain.network_id, Some(chain.token));
    warnings.extend(ops::poisoning_warnings(app, seed, &prepared.to));
    warnings.push(
        "Gasless Pimlico: ongkos gas dipotong dari USDT yang sama (maksimum sesuai quote; \
         biaya aktual bisa lebih kecil). Quote berlaku 10 menit; bila ongkos naik melewati \
         maksimum ini, transaksi dibatalkan dan kamu diminta pratinjau ulang."
            .to_string(),
    );
    if prepared.needs_delegation {
        warnings.push(format!(
            "Delegasi EIP-7702 pertama di jaringan ini: alamatmu tetap sama, tetapi akunmu \
             akan didelegasikan ke kontrak smart account Simple7702Account \
             ({SIMPLE_7702_IMPLEMENTATION}) agar paymaster bisa membayar gas. Delegasi ini \
             menetap sampai kamu mencabutnya di Pengaturan (butuh sedikit koin native). \
             Jangan pernah menyetujui delegasi ke alamat lain dari situs/aplikasi mana pun."
        ));
    }
    json!({
        "network_id": chain.network_id,
        "network_name": network.name,
        "symbol": "USDT",
        "from": prepared.sender,
        "to": prepared.to,
        "amount_display": format_units(&prepared.amount_raw.to_string(), chain.decimals),
        "fee_display": format!(
            "maks {} USDT (gas dipotong dari USDT, tanpa {})",
            format_units(&prepared.max_fee_raw.to_string(), chain.decimals),
            network.symbol
        ),
        "total_display": format!(
            "maks {} USDT",
            format_units(&total.to_string(), chain.decimals)
        ),
        "warnings": warnings,
        "gasless": true,
        "fee_raw": prepared.max_fee_raw.to_string(),
        "fee_display_raw": format_units(&prepared.max_fee_raw.to_string(), chain.decimals),
        "total_raw": total.to_string(),
        "balance_raw": prepared.balance_raw.to_string(),
        "balance_display": format_units(&prepared.balance_raw.to_string(), chain.decimals),
        "remaining_display": format_units(&remaining.to_string(), chain.decimals),
        "quote_expires_in_seconds": 600,
        "needs_delegation": prepared.needs_delegation,
        "delegation_implementation": SIMPLE_7702_IMPLEMENTATION,
        "paymaster": prepared.quote.paymaster,
        "entry_point": ENTRY_POINT_08,
    })
}

pub fn gasless_preview(app: &App, payload: &Value) -> WalletResult<Value> {
    let seed = app.session_seed()?;
    let params = parse_params(payload)?;
    let prepared = prepare(app, &seed, &params)?;
    Ok(prepared_json(app, &seed, &prepared))
}

pub fn gasless_execute(app: &App, payload: &Value) -> WalletResult<Value> {
    let params = parse_params(payload)?;
    let password = require_str(payload, "password")?;
    let seed = app.seed_from_password(password)?;
    let approved_max_fee = payload
        .get("approved_max_fee_raw")
        .and_then(|v| v.as_str())
        .and_then(|s| U256::from_str_radix(s, 10).ok());
    let delegation_ack = payload
        .get("delegation_acknowledged")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    // Cek delegasi dulu sebelum prepare mahal: pengakuan wajib.
    let chain = gasless_chain(&params.network_id)?;
    let sender = wallet_evm::address_from_seed(&seed)?;
    let rpc = app.rpc_urls(chain.network_id)?;
    let delegation = delegation_status(&rpc, &sender)?;
    if delegation == DelegationStatus::None && !delegation_ack {
        return Err(WalletError::InvalidInput(
            "Delegasi EIP-7702 pertama wajib pengakuan eksplisit: baca penjelasan delegasi \
             di pratinjau, centang pengakuannya, lalu kirim lagi. Delegasi tidak pernah \
             dilakukan diam-diam."
                .into(),
        ));
    }
    if let DelegationStatus::Unknown(detail) = &delegation {
        return Err(WalletError::InvalidInput(format!(
            "DIBLOKIR Signing Guard: delegasi asing terdeteksi ({detail}). Gasless dibatalkan."
        )));
    }

    let key = wallet_crypto::derive_secp256k1(&seed, wallet_evm::DERIVATION_PATH)?;
    // Prepare dengan auth dummy dulu: authorization asli hanya dibuat
    // dan dikirim ke Pimlico setelah batas ongkos yang disetujui lolos.
    let mut prepared = prepare(app, &seed, &params)?;
    if let Some(cap) = approved_max_fee {
        if prepared.max_fee_raw > cap {
            return Err(WalletError::InvalidInput(format!(
                "Ongkos gas naik melewati maksimum yang kamu setujui (sekarang maks {} USDT, \
                 disetujui {} USDT). Transaksi dibatalkan; buat pratinjau baru untuk melihat \
                 quote terbaru.",
                format_units(&prepared.max_fee_raw.to_string(), chain.decimals),
                format_units(&cap.to_string(), chain.decimals)
            )));
        }
    }

    let implementation = abi::parse_address(SIMPLE_7702_IMPLEMENTATION)?;
    let auth = if prepared.needs_delegation {
        let auth = aa::sign_authorization(
            chain.chain_id,
            implementation,
            prepared.eoa_nonce,
            &key,
        )?;
        // Minta paymasterData final dengan authorization asli (yang
        // dummy hanya untuk estimasi/cek batas ongkos).
        let api_key = app.pimlico_api_key();
        let paymaster_data = pimlico_rpc(
            chain.chain_id,
            &api_key,
            "pm_getPaymasterData",
            json!([
                user_op_json(
                    &prepared.op,
                    &prepared.sender,
                    &dummy_signature(),
                    Some(&auth),
                    true
                ),
                ENTRY_POINT_08,
                format!("0x{:x}", chain.chain_id),
                { "token": chain.token }
            ]),
        )?;
        apply_paymaster_fields(&mut prepared.op, &paymaster_data)?;
        Some(auth)
    } else {
        None
    };
    let signature = prepared.op.sign(chain.chain_id, &key)?;
    let api_key = app.pimlico_api_key();
    let user_op_hash = pimlico_rpc(
        chain.chain_id,
        &api_key,
        "eth_sendUserOperation",
        json!([
            user_op_json(
                &prepared.op,
                &prepared.sender,
                &signature,
                auth.as_ref(),
                prepared.needs_delegation
            ),
            ENTRY_POINT_08
        ]),
    )?;
    let user_op_hash = user_op_hash
        .as_str()
        .ok_or_else(|| WalletError::Network("Pimlico tanpa userOpHash.".into()))?
        .to_string();

    // Catat approval paymaster (persis maxCost) di Approval Manager.
    let _ = app.storage.record_approval(
        app.session_wallet_id()?,
        chain.network_id,
        chain.token,
        "USDT",
        &prepared.quote.paymaster,
        "Pimlico ERC-20 Paymaster (gasless)",
        &net::now_iso(),
    );

    // Poll receipt; success:false tetap kegagalan walau ada hash.
    let mut tx_hash: Option<String> = None;
    let mut status = "pending".to_string();
    let mut actual_fee_raw = prepared.max_fee_raw;
    for _ in 0..45 {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let receipt = pimlico_rpc(
            chain.chain_id,
            &api_key,
            "eth_getUserOperationReceipt",
            json!([user_op_hash]),
        );
        let receipt = match receipt {
            Ok(value) if !value.is_null() => value,
            _ => continue,
        };
        let success = receipt
            .get("success")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        tx_hash = receipt
            .get("receipt")
            .and_then(|r| r.get("transactionHash"))
            .and_then(|h| h.as_str())
            .map(|h| h.to_string());
        if !success {
            return Err(WalletError::Network(format!(
                "Transaksi gasless masuk jaringan tetapi GAGAL dieksekusi (revert). \
                 USDT tidak terkirim; ongkos gas tetap bisa terpotong. Tx: {}",
                tx_hash.clone().unwrap_or_else(|| user_op_hash.clone())
            )));
        }
        status = "confirmed".to_string();
        if let Ok(actual_gas_cost) = parse_hex_field(&receipt, "actualGasCost") {
            let effective = receipt
                .get("receipt")
                .and_then(|r| parse_hex_field(r, "effectiveGasPrice").ok())
                .unwrap_or(prepared.op.max_fee_per_gas);
            actual_fee_raw = ((actual_gas_cost + prepared.quote.post_op_gas * effective)
                * prepared.quote.exchange_rate)
                / U256::from(1_000_000_000_000_000_000u64);
            if actual_fee_raw > prepared.max_fee_raw {
                actual_fee_raw = prepared.max_fee_raw;
            }
        }
        break;
    }

    let fee_display = format!(
        "{} USDT (gasless Pimlico)",
        format_units(&actual_fee_raw.to_string(), chain.decimals)
    );
    let record_hash = tx_hash.clone().unwrap_or_else(|| user_op_hash.clone());
    app.record_transaction_detailed(
        chain.network_id,
        &record_hash,
        "out",
        format!(
            "{} USDT",
            format_units(&prepared.amount_raw.to_string(), chain.decimals)
        ),
        fee_display.clone(),
        &prepared.sender,
        &prepared.to,
        &prepared.amount_raw.to_string(),
        "USDT",
        Some(chain.decimals),
    )?;

    Ok(json!({
        "tx_hash": record_hash,
        "user_op_hash": user_op_hash,
        "explorer_url": tx_hash
            .as_deref()
            .and_then(|hash| ops::explorer_tx_url(chain.network_id, hash)),
        "status": status,
        "gasless": true,
        "fee_display": fee_display,
        "fee_raw": actual_fee_raw.to_string(),
        "needs_delegation": prepared.needs_delegation,
    }))
}

// -------------------------------------------------------- status & revoke

pub fn gasless_status(app: &App) -> WalletResult<Value> {
    let seed = app.session_seed()?;
    let sender = wallet_evm::address_from_seed(&seed)?;
    let mut chains = Vec::new();
    for chain in GASLESS_CHAINS {
        let network = wallet_networks::network_by_id(chain.network_id).unwrap();
        let (delegation, error) = match app
            .rpc_urls(chain.network_id)
            .and_then(|rpc| delegation_status(&rpc, &sender))
        {
            Ok(DelegationStatus::None) => ("none".to_string(), Value::Null),
            Ok(DelegationStatus::Known) => ("known".to_string(), Value::Null),
            Ok(DelegationStatus::Unknown(detail)) => {
                ("unknown".to_string(), json!(detail))
            }
            Err(e) => ("error".to_string(), json!(e.to_string())),
        };
        chains.push(json!({
            "network_id": chain.network_id,
            "network_name": network.name,
            "chain_id": chain.chain_id,
            "token": chain.token,
            "delegation": delegation,
            "delegation_detail": error,
        }));
    }
    Ok(json!({
        "configured": !app.pimlico_api_key().is_empty(),
        "address": sender,
        "implementation": SIMPLE_7702_IMPLEMENTATION,
        "entry_point": ENTRY_POINT_08,
        "paymaster": PIMLICO_ERC20_PAYMASTER_08,
        "chains": chains,
    }))
}

/// Cabut delegasi EIP-7702 (authorization ke alamat nol) lewat
/// transaksi type-4. Butuh koin native untuk gas; error jujur bila
/// saldo native tidak cukup.
pub fn gasless_revoke_delegation(app: &App, payload: &Value) -> WalletResult<Value> {
    let network_id = require_str(payload, "network_id")?.to_string();
    let chain = gasless_chain(&network_id)?;
    let password = require_str(payload, "password")?;
    let seed = app.seed_from_password(password)?;
    let sender = wallet_evm::address_from_seed(&seed)?;
    let sender_bytes = abi::parse_address(&sender)?;
    let rpc = app.rpc_urls(chain.network_id)?;
    let delegation = delegation_status(&rpc, &sender)?;
    if delegation == DelegationStatus::None {
        return Err(WalletError::InvalidInput(
            "Alamat ini belum terdelegasi di jaringan tersebut; tidak ada yang perlu dicabut."
                .into(),
        ));
    }
    let network = wallet_networks::network_by_id(chain.network_id).unwrap();
    let fee_kind = ops::evm_fee_kind(app, chain.network_id, &rpc)?;
    let (max_priority, max_fee) = match fee_kind {
        wallet_evm::tx::FeeKind::Legacy { gas_price } => (gas_price, gas_price),
        wallet_evm::tx::FeeKind::Eip1559 {
            max_priority_fee,
            max_fee,
        } => (max_priority_fee, max_fee),
    };
    let gas_limit: u64 = 60_000;
    let needed = U256::from(gas_limit) * max_fee;
    let native_balance = {
        let result = net::json_rpc_urls(&rpc, "eth_getBalance", json!([sender, "latest"]))?;
        net::parse_hex_u256(&result)?
    };
    if native_balance < needed {
        return Err(WalletError::InvalidInput(format!(
            "Mencabut delegasi butuh sedikit {} untuk gas: punya {}, butuh maks {}. \
             Isi {} receh dulu, lalu cabut lagi. Delegasi yang ada tetap aman selama \
             hanya Simple7702Account yang dikenal.",
            network.symbol,
            ops::format_wei_as_native(native_balance, 18),
            ops::format_wei_as_native(needed, 18),
            network.symbol
        )));
    }
    let tx_nonce = eoa_nonce(&rpc, &sender)?;
    let key = wallet_crypto::derive_secp256k1(&seed, wallet_evm::DERIVATION_PATH)?;
    // Authorization dari sender sendiri: nonce auth = tx nonce + 1.
    let auth = aa::sign_authorization(chain.chain_id, [0u8; 20], tx_nonce + 1, &key)?;
    let raw = aa::sign_revoke_delegation_tx(
        chain.chain_id,
        tx_nonce,
        max_priority,
        max_fee,
        gas_limit,
        sender_bytes,
        &auth,
        &key,
    )?;
    let result = net::json_rpc_urls(
        &rpc,
        "eth_sendRawTransaction",
        json!([format!("0x{}", hex::encode(raw))]),
    )?;
    let tx_hash = result
        .as_str()
        .ok_or_else(|| WalletError::Network("Broadcast revoke tanpa tx hash.".into()))?
        .to_string();
    Ok(json!({
        "tx_hash": tx_hash,
        "explorer_url": ops::explorer_tx_url(chain.network_id, &tx_hash),
        "status": "pending",
        "network_id": chain.network_id,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_parsing_and_paymaster_guard() {
        let result = json!({
            "quotes": [{
                "paymaster": PIMLICO_ERC20_PAYMASTER_08,
                "token": "0x55d398326f99059fF775485246999027B3197955",
                "postOpGas": "0x7530",
                "exchangeRate": "0x1f4",
                "exchangeRateNativeToUsd": "0x1",
                "balanceSlot": "0x0",
                "allowanceSlot": "0x0"
            }]
        });
        let quote =
            parse_token_quote(&result, "0x55d398326f99059fF775485246999027B3197955").unwrap();
        assert_eq!(quote.post_op_gas, U256::from(30_000u64));
        assert_eq!(quote.exchange_rate, U256::from(500u64));

        // Token tidak ada di quote -> error spesifik.
        assert!(parse_token_quote(&result, "0xdAC17F958D2ee523a2206206994597C13D831ec7").is_err());

        // Paymaster asing -> blokir.
        let foreign = json!({
            "quotes": [{
                "paymaster": "0x1111111111111111111111111111111111111111",
                "token": "0x55d398326f99059fF775485246999027B3197955",
                "postOpGas": "0x1",
                "exchangeRate": "0x1"
            }]
        });
        let err = parse_token_quote(&foreign, "0x55d398326f99059fF775485246999027B3197955")
            .unwrap_err()
            .to_string();
        assert!(err.contains("DIBLOKIR"), "{err}");
    }

    #[test]
    fn error_mapping_specific() {
        assert!(pimlico_http_error(401).to_string().contains("API key"));
        assert!(pimlico_http_error(403).to_string().contains("pay-as-you-go"));
        assert!(pimlico_http_error(429).to_string().contains("429"));
        assert!(pimlico_http_error(503).to_string().contains("Pimlico"));
        assert!(pimlico_rpc_error("pm_getPaymasterData", "AA21 didn't pay prefund")
            .to_string()
            .contains("kedaluwarsa"));
    }

    #[test]
    fn supported_chains_exact_usdt() {
        assert_eq!(GASLESS_CHAINS.len(), 3);
        assert_eq!(
            gasless_chain("bnb").unwrap().token,
            "0x55d398326f99059fF775485246999027B3197955"
        );
        assert_eq!(gasless_chain("bnb").unwrap().decimals, 18);
        assert_eq!(gasless_chain("ethereum").unwrap().decimals, 6);
        assert_eq!(gasless_chain("polygon").unwrap().decimals, 6);
        assert!(gasless_chain("tron").is_err());
        assert!(gasless_chain("solana").is_err());
    }

    #[test]
    fn user_op_json_shape() {
        let op = PackedUserOp {
            sender: [0x22; 20],
            nonce: U256::from(3u64),
            call_data: vec![0xab],
            ..Default::default()
        };
        let value = user_op_json(&op, "0x2222222222222222222222222222222222222222", &[1u8; 65], None, true);
        assert_eq!(value["factory"], "0x7702");
        assert_eq!(value["nonce"], "0x3");
        assert_eq!(value["callData"], "0xab");
        assert!(value.get("paymaster").is_none());
    }
}
