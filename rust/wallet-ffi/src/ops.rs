//! Operasi jaringan nyata: portfolio/balance, send, history,
//! custom token + inspector, swap DEX V2.
//!
//! Semua angka berasal dari RPC/API publik saat dipanggil; kegagalan
//! ditampilkan sebagai error per aset, bukan angka karangan.

use crate::net;
use crate::{require_str, App};
use serde_json::{json, Value};
use std::collections::HashMap;
use wallet_core::{format_units, parse_units, WalletError, WalletResult};
use wallet_evm::abi;
use wallet_evm::tx::{EvmTx, FeeKind};
use wallet_evm::U256;
use zeroize::Zeroizing;

// ------------------------------------------------------------ util umum

pub(crate) fn explorer_tx_url(network_id: &str, tx_hash: &str) -> Option<String> {
    wallet_networks::network_by_id(network_id)
        .map(|n| format!("{}{}", n.explorer_tx_url, tx_hash))
}

fn gwei_to_wei(gwei: u64) -> U256 {
    U256::from(gwei) * U256::from(1_000_000_000u64)
}

pub(crate) fn format_wei_as_native(wei: U256, decimals: u8) -> String {
    format_units(&wei.to_string(), decimals)
}

/// Peringatan address poisoning: alamat tujuan mirip (awal+akhir sama)
/// dengan alamat yang dikenal tapi tidak identik.
pub(crate) fn poisoning_warnings(app: &App, seed: &[u8; 64], to: &str) -> Vec<String> {
    let mut known: Vec<String> = app
        .addresses_for_seed(seed)
        .map(|list| list.into_iter().map(|a| a.address).collect())
        .unwrap_or_default();
    for token in wallet_networks::KNOWN_TOKENS {
        known.push(token.contract_address.to_string());
    }
    if let Ok(tokens) = app.session_custom_tokens() {
        for token in tokens {
            known.push(token.contract_address);
        }
    }
    let mut warnings = Vec::new();
    let to_lower = to.to_lowercase();
    for candidate in known {
        let cand_lower = candidate.to_lowercase();
        if cand_lower == to_lower || to_lower.len() < 12 || cand_lower.len() < 12 {
            continue;
        }
        if to_lower[..6] == cand_lower[..6]
            && to_lower[to_lower.len() - 4..] == cand_lower[cand_lower.len() - 4..]
        {
            warnings.push(format!(
                "PERINGATAN address poisoning: alamat tujuan mirip {candidate} (awal dan akhir sama) tapi tidak identik. Periksa setiap karakter."
            ));
        }
    }
    warnings
}

pub(crate) fn network_warnings(network_id: &str, contract_address: Option<&str>) -> Vec<String> {
    let mut warnings = Vec::new();
    if wallet_networks::is_testnet(network_id) {
        warnings.push("Ini jaringan TESTNET: aset tidak bernilai nyata.".to_string());
    } else {
        warnings.push(
            "Ini jaringan MAINNET: transaksi nyata dan tidak bisa dibatalkan. Uji dulu di testnet bila ragu."
                .to_string(),
        );
    }
    if wallet_networks::is_evm_network(network_id) {
        warnings.push(
            "Alamat EVM yang sama berlaku di Ethereum/BSC/Polygon; pastikan jaringan tujuan sesuai yang diminta penerima, terutama untuk USDT (BEP-20 vs ERC-20 vs Polygon berbeda jaringan)."
                .to_string(),
        );
    }
    if let Some(contract) = contract_address {
        for known in wallet_networks::KNOWN_TOKENS {
            if known.contract_address.eq_ignore_ascii_case(contract)
                && known.network_id != network_id
            {
                warnings.push(format!(
                    "PERINGATAN: contract ini adalah USDT resmi jaringan {}, tapi kamu mengirim di jaringan {}. Periksa kembali.",
                    known.network_id, network_id
                ));
            }
        }
    }
    warnings
}

// ------------------------------------------------------------- harga USD

fn fetch_prices_usd() -> HashMap<String, f64> {
    let mut prices = HashMap::new();
    let url = "https://api.coingecko.com/api/v3/simple/price?ids=bitcoin,litecoin,ethereum,binancecoin,polygon-ecosystem-token,solana,tron,tether&vs_currencies=usd";
    if let Ok(response) = net::get_json(url) {
        let mapping = [
            ("bitcoin", "BTC"),
            ("litecoin", "LTC"),
            ("ethereum", "ETH"),
            ("binancecoin", "BNB"),
            ("polygon-ecosystem-token", "POL"),
            ("solana", "SOL"),
            ("tron", "TRX"),
            ("tether", "USDT"),
        ];
        for (id, symbol) in mapping {
            if let Some(price) = response
                .get(id)
                .and_then(|v| v.get("usd"))
                .and_then(|v| v.as_f64())
            {
                prices.insert(symbol.to_string(), price);
            }
        }
    }
    prices
}

fn usd_value(
    prices: &HashMap<String, f64>,
    symbol: &str,
    balance_display: &Option<String>,
) -> Option<f64> {
    let price = prices.get(symbol)?;
    let amount: f64 = balance_display.as_ref()?.parse().ok()?;
    Some(price * amount)
}

// ------------------------------------------------------------ EVM helpers

pub(crate) fn evm_call(rpc: &[String], to: &str, data: &[u8]) -> WalletResult<Vec<u8>> {
    evm_call_from_value(rpc, None, to, U256::ZERO, data)
}

/// eth_call dengan from+value (simulasi Signing Guard, tanpa state
/// override). Revert muncul sebagai error InvalidInput berisi alasan.
pub(crate) fn evm_call_from_value(
    rpc: &[String],
    from: Option<&str>,
    to: &str,
    value: U256,
    data: &[u8],
) -> WalletResult<Vec<u8>> {
    let mut call = json!({
        "to": to,
        "value": format!("0x{value:x}"),
        "data": format!("0x{}", hex::encode(data)),
    });
    if let Some(from) = from {
        call["from"] = json!(from);
    }
    let result = net::json_rpc_urls(rpc, "eth_call", json!([call, "latest"]))?;
    let text = result
        .as_str()
        .ok_or_else(|| WalletError::InvalidInput("eth_call result bukan string".into()))?;
    hex::decode(text.strip_prefix("0x").unwrap_or(text))
        .map_err(|_| WalletError::InvalidInput("eth_call result bukan hex".into()))
}

fn evm_native_balance(rpc: &[String], address: &str) -> WalletResult<U256> {
    let result = net::json_rpc_urls(rpc, "eth_getBalance", json!([address, "latest"]))?;
    net::parse_hex_u256(&result)
}

pub(crate) fn evm_token_balance(rpc: &[String], contract: &str, owner: &str) -> WalletResult<U256> {
    let owner_bytes = abi::parse_address(owner)?;
    let data = abi::balance_of_data(&owner_bytes);
    let output = evm_call(rpc, contract, &data)?;
    abi::decode_u256(&output)
}

pub(crate) fn evm_fee_kind(app: &App, network_id: &str, rpc: &[String]) -> WalletResult<FeeKind> {
    let gas_price_result = net::json_rpc_urls(rpc, "eth_gasPrice", json!([]))?;
    let gas_price = net::parse_hex_u256(&gas_price_result)?;
    match network_id {
        // BSC (dan testnet-nya) memakai legacy gasPrice.
        "bnb" | "bsc-testnet" => Ok(FeeKind::Legacy { gas_price }),
        _ => {
            // EIP-1559: priority fee dari RPC bila tersedia.
            let priority = net::json_rpc_urls(rpc, "eth_maxPriorityFeePerGas", json!([]))
                .and_then(|v| net::parse_hex_u256(&v))
                .unwrap_or_else(|_| {
                    if network_id == "polygon" {
                        gwei_to_wei(30)
                    } else {
                        U256::from(1_500_000_000u64)
                    }
                });
            // maxFee = gasPrice saat ini (yang sudah termasuk base+priority
            // menurut node) + buffer 25% untuk kenaikan base fee.
            let max_fee = gas_price + gas_price / U256::from(4u64) + priority;
            let _ = app;
            Ok(FeeKind::Eip1559 {
                max_priority_fee: priority,
                max_fee,
            })
        }
    }
}

pub(crate) fn evm_estimate_gas(
    rpc: &[String],
    from: &str,
    to: &str,
    value: U256,
    data: &[u8],
) -> WalletResult<u64> {
    let result = net::json_rpc_urls(
        rpc,
        "eth_estimateGas",
        json!([{
            "from": from,
            "to": to,
            "value": format!("0x{:x}", value),
            "data": format!("0x{}", hex::encode(data)),
        }]),
    )?;
    let estimate = net::parse_hex_u128(&result)? as u64;
    // Buffer 20% agar tidak out-of-gas karena perubahan state.
    Ok(estimate + estimate / 5)
}

fn evm_nonce(rpc: &[String], address: &str) -> WalletResult<u64> {
    let result = net::json_rpc_urls(
        rpc,
        "eth_getTransactionCount",
        json!([address, "pending"]),
    )?;
    Ok(net::parse_hex_u128(&result)? as u64)
}

/// Kirim transaksi EVM yang sudah dibangun: sign lokal + broadcast.
pub(crate) fn evm_send_signed(
    app: &App,
    network_id: &str,
    rpc: &[String],
    seed: &[u8; 64],
    to: &str,
    value: U256,
    data: Vec<u8>,
) -> WalletResult<(String, U256)> {
    let network = wallet_networks::network_by_id(network_id)
        .ok_or_else(|| WalletError::InvalidInput(format!("jaringan '{network_id}' tidak dikenal")))?;
    let chain_id = network
        .chain_id
        .ok_or_else(|| WalletError::InvalidInput("bukan jaringan EVM".into()))?;
    let from = wallet_evm::address_from_seed(seed)?;
    let gas_limit = evm_estimate_gas(rpc, &from, to, value, &data)?;
    let fee = evm_fee_kind(app, network_id, rpc)?;
    let tx = EvmTx {
        chain_id,
        nonce: evm_nonce(rpc, &from)?,
        to: abi::parse_address(to)?,
        value,
        data,
        gas_limit,
        fee,
    };
    let max_fee = tx.max_fee_wei();
    let key = wallet_crypto::derive_secp256k1(seed, wallet_evm::DERIVATION_PATH)?;
    let raw = tx.sign(&key)?;
    let result = net::json_rpc_urls(
        rpc,
        "eth_sendRawTransaction",
        json!([format!("0x{}", hex::encode(raw))]),
    )?;
    let tx_hash = result
        .as_str()
        .ok_or_else(|| WalletError::InvalidInput("broadcast tanpa tx hash".into()))?
        .to_string();
    Ok((tx_hash, max_fee))
}

fn evm_receipt_status(rpc: &[String], tx_hash: &str) -> WalletResult<Option<String>> {
    let result = net::json_rpc_urls(rpc, "eth_getTransactionReceipt", json!([tx_hash]))?;
    if result.is_null() {
        return Ok(None);
    }
    let status = result.get("status").and_then(|v| v.as_str()).unwrap_or("0x0");
    Ok(Some(if status == "0x1" { "confirmed" } else { "failed" }.to_string()))
}

fn wait_evm_receipt(rpc: &[String], tx_hash: &str, timeout_secs: u64) -> WalletResult<String> {
    let start = std::time::Instant::now();
    loop {
        if let Some(status) = evm_receipt_status(rpc, tx_hash)? {
            return Ok(status);
        }
        if start.elapsed().as_secs() >= timeout_secs {
            return Err(WalletError::InvalidInput(format!(
                "transaksi {tx_hash} belum terkonfirmasi dalam {timeout_secs} detik; periksa riwayat/explorer sebelum mencoba lagi"
            )));
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
}

// -------------------------------------------------------------- portfolio

struct AssetRow {
    value: Value,
    usd: Option<f64>,
}

fn asset_json(
    id: &str,
    network_id: &str,
    network_name: &str,
    symbol: &str,
    name: &str,
    kind: &str,
    contract: Option<&str>,
    decimals: u8,
    address: &str,
    balance_raw: Option<String>,
    error: Option<String>,
    prices: &HashMap<String, f64>,
) -> AssetRow {
    let balance_display = balance_raw
        .as_ref()
        .map(|raw| format_units(raw, decimals));
    let usd = if error.is_none() {
        usd_value(prices, symbol, &balance_display)
    } else {
        None
    };
    AssetRow {
        value: json!({
            "id": id,
            "network_id": network_id,
            "network_name": network_name,
            "symbol": symbol,
            "name": name,
            "kind": kind,
            "contract_address": contract,
            "decimals": decimals,
            "address": address,
            "balance_raw": balance_raw,
            "balance_display": balance_display,
            "usd_value": usd,
            "error": error,
        }),
        usd,
    }
}

pub fn get_portfolio(app: &App) -> WalletResult<Value> {
    let seed = app.session_seed()?;
    let prices = fetch_prices_usd();
    let mut assets: Vec<AssetRow> = Vec::new();

    // Native per jaringan.
    for network in wallet_networks::NETWORKS {
        if wallet_networks::is_testnet(network.id) && !app.testnets_enabled() {
            continue;
        }
        let address = app.address_for_network(&seed, network.id)?;
        let (raw, error) = match fetch_native_balance(app, network.id, &address) {
            Ok(raw) => (Some(raw), None),
            Err(e) => (None, Some(e.to_string())),
        };
        assets.push(asset_json(
            &format!("native-{}", network.id),
            network.id,
            network.name,
            network.symbol,
            network.name,
            "native",
            None,
            network.decimals,
            &address,
            raw,
            error,
            &prices,
        ));
    }

    // USDT resmi per jaringan EVM.
    for token in wallet_networks::KNOWN_TOKENS {
        let network = wallet_networks::network_by_id(token.network_id).unwrap();
        let address = app.address_for_network(&seed, token.network_id)?;
        let (raw, error) = match app
            .rpc_urls(token.network_id)
            .and_then(|rpc| evm_token_balance(&rpc, token.contract_address, &address))
        {
            Ok(balance) => (Some(balance.to_string()), None),
            Err(e) => (None, Some(e.to_string())),
        };
        assets.push(asset_json(
            &format!("usdt-{}", token.network_id),
            token.network_id,
            network.name,
            token.symbol,
            token.name,
            "token",
            Some(token.contract_address),
            token.decimals,
            &address,
            raw,
            error,
            &prices,
        ));
    }

    // Custom token.
    for token in app.session_custom_tokens()? {
        let network_name = wallet_networks::network_by_id(&token.network)
            .map(|n| n.name)
            .unwrap_or("EVM");
        let address = app.address_for_network(&seed, &token.network)?;
        let decimals = token.decimals.unwrap_or(18);
        let symbol = token.symbol.clone().unwrap_or_else(|| "TOKEN".to_string());
        let (raw, error) = match app
            .rpc_urls(&token.network)
            .and_then(|rpc| evm_token_balance(&rpc, &token.contract_address, &address))
        {
            Ok(balance) => (Some(balance.to_string()), None),
            Err(e) => (None, Some(e.to_string())),
        };
        assets.push(asset_json(
            &format!("custom-{}", token.id),
            &token.network,
            network_name,
            &symbol,
            &symbol,
            "token",
            Some(&token.contract_address),
            decimals,
            &address,
            raw,
            error,
            &prices,
        ));
    }

    // Observasi saldo untuk deteksi aktivitas tidak biasa (saldo
    // keluar besar tanpa tx lokal). Hanya aset yang berhasil dibaca.
    if let Ok(wallet_id) = app.session_wallet_id() {
        for asset in &assets {
            let value = &asset.value;
            if value["error"].is_string() {
                continue;
            }
            if let (Some(network_id), Some(symbol), Some(balance_raw)) = (
                value["network_id"].as_str(),
                value["symbol"].as_str(),
                value["balance_raw"].as_str(),
            ) {
                let decimals = value["decimals"].as_u64().unwrap_or(18) as u8;
                let contract = value["contract_address"].as_str();
                let _ = app.observe_balance(
                    wallet_id, network_id, symbol, decimals, balance_raw, contract,
                );
            }
        }
    }
    let any_usd = assets.iter().any(|a| a.usd.is_some());
    let total_usd: Option<f64> = if any_usd {
        Some(assets.iter().filter_map(|a| a.usd).sum())
    } else {
        None
    };
    let failed_count = assets.iter().filter(|a| a.value["error"].is_string()).count();
    // Snapshot riwayat portfolio (maks 1 per 5 menit, di storage).
    // Hanya bila total lengkap: total parsial akan menyesatkan grafik.
    if let (Some(total), 0) = (total_usd, failed_count) {
        if let Ok(wallet_id) = app.session_wallet_id() {
            let _ = app
                .storage
                .record_snapshot(wallet_id, net::now_unix() as i64, total);
        }
    }
    let wallet_id = app.session_wallet_id().ok();
    let wallet_name = wallet_id
        .and_then(|id| app.storage.wallet_by_id(id).ok().flatten())
        .map(|w| w.name);
    Ok(json!({
        "wallet_id": wallet_id,
        "wallet_name": wallet_name,
        "assets": assets.into_iter().map(|a| a.value).collect::<Vec<_>>(),
        "total_usd": total_usd,
        "updated_at": net::now_iso(),
        "prices_updated_at": if prices.is_empty() { Value::Null } else { json!(net::now_iso()) },
        // Baru saja dibaca dari jaringan: bukan stale. Sebagian aset
        // gagal = partial, total ditandai tidak lengkap di UI.
        "stale": false,
        "partial": failed_count > 0,
        "failed_count": failed_count,
        "unusual_activity": app.unusual_activity_json(),
    }))
}

pub(crate) fn fetch_native_balance(app: &App, network_id: &str, address: &str) -> WalletResult<String> {
    match network_id {
        "bitcoin" | "litecoin" => {
            let base = app.rpc_urls(network_id)?;
            let info = net::get_json_path_urls(&base, &format!("/address/{address}"))?;
            let chain = info.get("chain_stats").cloned().unwrap_or(json!({}));
            let mempool = info.get("mempool_stats").cloned().unwrap_or(json!({}));
            let funded = chain.get("funded_txo_sum").and_then(|v| v.as_i64()).unwrap_or(0)
                + mempool.get("funded_txo_sum").and_then(|v| v.as_i64()).unwrap_or(0);
            let spent = chain.get("spent_txo_sum").and_then(|v| v.as_i64()).unwrap_or(0)
                + mempool.get("spent_txo_sum").and_then(|v| v.as_i64()).unwrap_or(0);
            Ok((funded - spent).max(0).to_string())
        }
        "solana" => {
            let rpc = app.rpc_urls(network_id)?;
            let result = net::json_rpc_urls(&rpc, "getBalance", json!([address]))?;
            let lamports = result
                .get("value")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| WalletError::InvalidInput("getBalance tanpa value".into()))?;
            Ok(lamports.to_string())
        }
        "tron" => {
            // TronGrid dengan header API key opsional + retry 429/5xx.
            let info = app.tron_get_json(&format!("/v1/accounts/{address}"))?;
            let balance = info
                .get("data")
                .and_then(|d| d.as_array())
                .and_then(|arr| arr.first())
                .and_then(|account| account.get("balance"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            Ok(balance.to_string())
        }
        _ if wallet_networks::is_evm_network(network_id) => {
            let rpc = app.rpc_urls(network_id)?;
            Ok(evm_native_balance(&rpc, address)?.to_string())
        }
        _ => Err(WalletError::InvalidInput(format!(
            "jaringan '{network_id}' tidak dikenal"
        ))),
    }
}

// ------------------------------------------------------------------- send

struct SendParams {
    network_id: String,
    contract_address: Option<String>,
    to: String,
    amount: String,
}

fn parse_send_params(payload: &Value) -> WalletResult<SendParams> {
    Ok(SendParams {
        network_id: require_str(payload, "network_id")?.to_string(),
        contract_address: payload
            .get("contract_address")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string()),
        to: require_str(payload, "to")?.trim().to_string(),
        amount: require_str(payload, "amount")?.trim().to_string(),
    })
}

/// Desimal + simbol aset yang dikirim.
fn send_asset_info(app: &App, params: &SendParams) -> WalletResult<(u8, String)> {
    let network = wallet_networks::network_by_id(&params.network_id).ok_or_else(|| {
        WalletError::InvalidInput(format!("jaringan '{}' tidak dikenal", params.network_id))
    })?;
    if let Some(contract) = &params.contract_address {
        if !wallet_networks::is_evm_network(&params.network_id) {
            return Err(WalletError::InvalidInput(
                "transfer token hanya untuk jaringan EVM".into(),
            ));
        }
        for known in wallet_networks::KNOWN_TOKENS {
            if known.network_id == params.network_id
                && known.contract_address.eq_ignore_ascii_case(contract)
            {
                return Ok((known.decimals, known.symbol.to_string()));
            }
        }
        for token in app.session_custom_tokens()? {
            if token.network == params.network_id
                && token.contract_address.eq_ignore_ascii_case(contract)
            {
                return Ok((
                    token.decimals.unwrap_or(18),
                    token.symbol.unwrap_or_else(|| "TOKEN".into()),
                ));
            }
        }
        // Token belum terdaftar: ambil decimals on-chain.
        let rpc = app.rpc_urls(&params.network_id)?;
        let output = evm_call(&rpc, contract, &abi::simple_call_data("decimals()"))?;
        let decimals = abi::decode_u256(&output)?;
        let decimals: u8 = decimals
            .try_into()
            .map_err(|_| WalletError::InvalidInput("decimals token tidak wajar".into()))?;
        return Ok((decimals, "TOKEN".to_string()));
    }
    Ok((network.decimals, network.symbol.to_string()))
}

pub(crate) fn validate_recipient(network_id: &str, to: &str) -> WalletResult<String> {
    match network_id {
        "bitcoin" => {
            wallet_bitcoin::decode_p2wpkh("bc", to)?;
            Ok(to.to_string())
        }
        "litecoin" => {
            wallet_bitcoin::decode_p2wpkh("ltc", to)?;
            Ok(to.to_string())
        }
        "solana" => wallet_solana::validate_solana_address(to),
        "tron" => wallet_tron::validate_tron_address(to),
        _ if wallet_networks::is_evm_network(network_id) => {
            wallet_evm::validate_evm_address(to)
        }
        _ => Err(WalletError::InvalidInput(format!(
            "jaringan '{network_id}' tidak dikenal"
        ))),
    }
}

fn fetch_utxos(app: &App, network_id: &str, address: &str) -> WalletResult<Vec<wallet_bitcoin::tx::Utxo>> {
    let base = app.rpc_urls(network_id)?;
    let list = net::get_json_path_urls(&base, &format!("/address/{address}/utxo"))?;
    let array = list
        .as_array()
        .ok_or_else(|| WalletError::InvalidInput("respons UTXO bukan array".into()))?;
    let mut utxos = Vec::new();
    for item in array {
        utxos.push(wallet_bitcoin::tx::Utxo {
            txid: item.get("txid").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            vout: item.get("vout").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            value: item.get("value").and_then(|v| v.as_u64()).unwrap_or(0),
            confirmed: item
                .get("status")
                .and_then(|s| s.get("confirmed"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        });
    }
    Ok(utxos)
}

fn fetch_fee_rate_milli(app: &App, network_id: &str) -> WalletResult<u64> {
    let base = app.rpc_urls(network_id)?;
    let fees = net::get_json_path_urls(&base, "/v1/fees/recommended")?;
    // halfHourFee sat/vB (boleh pecahan di sebagian API).
    let rate = fees
        .get("halfHourFee")
        .and_then(|v| v.as_f64())
        .ok_or_else(|| WalletError::InvalidInput("API fee tanpa halfHourFee".into()))?;
    Ok((rate * 1000.0).ceil() as u64)
}

pub fn send_preview(app: &App, payload: &Value) -> WalletResult<Value> {
    let seed = app.session_seed()?;
    let params = parse_send_params(payload)?;
    let to = validate_recipient(&params.network_id, &params.to)?;
    let (decimals, symbol) = send_asset_info(app, &params)?;
    let amount_raw = parse_units(&params.amount, decimals)?;
    if amount_raw == "0" {
        return Err(WalletError::InvalidInput("jumlah harus lebih dari 0".into()));
    }
    let mut warnings = network_warnings(&params.network_id, params.contract_address.as_deref());
    warnings.extend(poisoning_warnings(app, &seed, &to));
    let from = app.address_for_network(&seed, &params.network_id)?;
    if to.eq_ignore_ascii_case(&from) {
        warnings.push("Alamat tujuan adalah alamatmu sendiri.".to_string());
    }
    let network = wallet_networks::network_by_id(&params.network_id).unwrap();

    let (fee_display, total_display) = match params.network_id.as_str() {
        "bitcoin" | "litecoin" => {
            let amount_sat: u64 = amount_raw
                .parse()
                .map_err(|_| WalletError::InvalidInput("jumlah terlalu besar".into()))?;
            let utxos = fetch_utxos(app, &params.network_id, &from)?;
            let fee_rate = fetch_fee_rate_milli(app, &params.network_id)?;
            let (fee, _change, _inputs) =
                wallet_bitcoin::tx::preview_fee(&utxos, amount_sat, fee_rate)?;
            (
                format!("{} {} ({} sat)", format_units(&fee.to_string(), 8), symbol, fee),
                format!(
                    "{} {}",
                    format_units(&(amount_sat + fee).to_string(), 8),
                    symbol
                ),
            )
        }
        "solana" => {
            let balance: u64 = fetch_native_balance(app, "solana", &from)?
                .parse()
                .unwrap_or(0);
            let amount_lamports: u64 = amount_raw.parse().unwrap_or(u64::MAX);
            if balance < amount_lamports + 5000 {
                return Err(WalletError::InvalidInput(format!(
                    "saldo SOL tidak cukup: punya {} SOL, butuh {} SOL + fee 0.000005 SOL",
                    format_units(&balance.to_string(), 9),
                    params.amount
                )));
            }
            (
                "0.000005 SOL".to_string(),
                format!("{} SOL + fee", params.amount),
            )
        }
        "tron" => {
            let balance: u64 = fetch_native_balance(app, "tron", &from)?
                .parse()
                .unwrap_or(0);
            let amount_sun: u64 = amount_raw.parse().unwrap_or(u64::MAX);
            if balance < amount_sun {
                return Err(WalletError::InvalidInput(format!(
                    "saldo TRX tidak cukup: punya {} TRX",
                    format_units(&balance.to_string(), 6)
                )));
            }
            warnings.push(
                "Fee TRON memakai bandwidth/energy; bila tidak cukup, sebagian TRX dibakar sebagai fee oleh jaringan."
                    .to_string(),
            );
            (
                "bandwidth/energy jaringan".to_string(),
                format!("{} TRX + fee jaringan", params.amount),
            )
        }
        _ => {
            // EVM native / token.
            let rpc = app.rpc_urls(&params.network_id)?;
            let amount_u256 = U256::from_str_radix(&amount_raw, 10)
                .map_err(|_| WalletError::InvalidInput("jumlah tidak valid".into()))?;
            let (tx_to, value, data) = if let Some(contract) = &params.contract_address {
                let balance = evm_token_balance(&rpc, contract, &from)?;
                if balance < amount_u256 {
                    return Err(WalletError::InvalidInput(format!(
                        "saldo {} tidak cukup: punya {}",
                        symbol,
                        format_units(&balance.to_string(), decimals)
                    )));
                }
                (
                    contract.clone(),
                    U256::ZERO,
                    abi::transfer_data(&abi::parse_address(&to)?, amount_u256),
                )
            } else {
                let balance = evm_native_balance(&rpc, &from)?;
                if balance < amount_u256 {
                    return Err(WalletError::InvalidInput(format!(
                        "saldo {} tidak cukup: punya {}",
                        symbol,
                        format_wei_as_native(balance, 18)
                    )));
                }
                (to.clone(), amount_u256, Vec::new())
            };
            let gas_limit = evm_estimate_gas(&rpc, &from, &tx_to, value, &data)?;
            let fee_kind = evm_fee_kind(app, &params.network_id, &rpc)?;
            let price = match fee_kind {
                FeeKind::Legacy { gas_price } => gas_price,
                FeeKind::Eip1559 { max_fee, .. } => max_fee,
            };
            let max_fee = U256::from(gas_limit) * price;
            let native_balance = evm_native_balance(&rpc, &from)?;
            let needed = if params.contract_address.is_some() {
                max_fee
            } else {
                amount_u256 + max_fee
            };
            if native_balance < needed {
                return Err(WalletError::InvalidInput(format!(
                    "saldo {} untuk gas tidak cukup: punya {}, butuh maks {}",
                    network.symbol,
                    format_wei_as_native(native_balance, 18),
                    format_wei_as_native(needed, 18)
                )));
            }
            (
                format!(
                    "maks {} {} (gas {})",
                    format_wei_as_native(max_fee, 18),
                    network.symbol,
                    gas_limit
                ),
                if params.contract_address.is_some() {
                    format!("{} {} + fee gas", params.amount, symbol)
                } else {
                    format!(
                        "{} {}",
                        format_wei_as_native(amount_u256 + max_fee, 18),
                        symbol
                    )
                },
            )
        }
    };

    Ok(json!({
        "network_id": params.network_id,
        "network_name": network.name,
        "symbol": symbol,
        "from": from,
        "to": to,
        "amount_display": format!("{} {}", format_units(&amount_raw, decimals), symbol),
        "fee_display": fee_display,
        "total_display": total_display,
        "warnings": warnings,
        "explorer_url": Value::Null,
    }))
}

pub fn send_execute(app: &App, payload: &Value) -> WalletResult<Value> {
    let params = parse_send_params(payload)?;
    let password = require_str(payload, "password")?;
    // Re-auth: password wajib benar sebelum signing apa pun.
    let seed = app.seed_from_password(password)?;
    let to = validate_recipient(&params.network_id, &params.to)?;
    let (decimals, symbol) = send_asset_info(app, &params)?;
    let amount_raw = parse_units(&params.amount, decimals)?;
    if amount_raw == "0" {
        return Err(WalletError::InvalidInput("jumlah harus lebih dari 0".into()));
    }
    let from = app.address_for_network(&seed, &params.network_id)?;

    let (tx_hash, fee_display) = match params.network_id.as_str() {
        "bitcoin" | "litecoin" => {
            let hrp = if params.network_id == "bitcoin" { "bc" } else { "ltc" };
            let path = if params.network_id == "bitcoin" {
                wallet_bitcoin::DERIVATION_PATH
            } else {
                wallet_litecoin::DERIVATION_PATH
            };
            let amount_sat: u64 = amount_raw
                .parse()
                .map_err(|_| WalletError::InvalidInput("jumlah terlalu besar".into()))?;
            let utxos = fetch_utxos(app, &params.network_id, &from)?;
            let fee_rate = fetch_fee_rate_milli(app, &params.network_id)?;
            let key = wallet_crypto::derive_secp256k1(&seed, path)?;
            let own_program = wallet_bitcoin::decode_p2wpkh(hrp, &from)?;
            let to_program = wallet_bitcoin::decode_p2wpkh(hrp, &to)?;
            let built = wallet_bitcoin::tx::build_and_sign(
                &utxos,
                to_program,
                amount_sat,
                own_program,
                fee_rate,
                &key,
            )?;
            let base = app.rpc_urls(&params.network_id)?;
            let broadcast = net::post_text_path_urls(&base, "/tx", &built.raw_hex)?;
            let txid = broadcast.trim().to_string();
            if txid.len() != 64 {
                return Err(WalletError::Network(format!(
                    "Broadcast ditolak API: {}",
                    wallet_core::sanitize_external_error(&txid)
                )));
            }
            (txid, format!("{} {}", format_units(&built.fee.to_string(), 8), symbol))
        }
        "solana" => {
            let lamports: u64 = amount_raw
                .parse()
                .map_err(|_| WalletError::InvalidInput("jumlah terlalu besar".into()))?;
            let rpc = app.rpc_urls("solana")?;
            let blockhash_result =
                net::json_rpc_urls(&rpc, "getLatestBlockhash", json!([{"commitment": "finalized"}]))?;
            let blockhash = blockhash_result
                .get("value")
                .and_then(|v| v.get("blockhash"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| WalletError::InvalidInput("RPC tanpa blockhash".into()))?;
            let tx = wallet_solana::build_transfer_tx(&seed, &to, lamports, blockhash)?;
            let result = net::json_rpc_urls(
                &rpc,
                "sendTransaction",
                json!([net::base64_encode(&tx), {"encoding": "base64"}]),
            )?;
            let signature = result
                .as_str()
                .ok_or_else(|| WalletError::InvalidInput("sendTransaction tanpa signature".into()))?
                .to_string();
            (signature, "0.000005 SOL".to_string())
        }
        "tron" => {
            let amount_sun: u64 = amount_raw
                .parse()
                .map_err(|_| WalletError::InvalidInput("jumlah terlalu besar".into()))?;
            // TronGrid membuat transaksi unsigned; signing lokal di sini.
            let created = app.tron_post_json(
                "/wallet/createtransaction",
                &json!({
                    "owner_address": from,
                    "to_address": to,
                    "amount": amount_sun,
                    "visible": true,
                }),
            )?;
            if let Some(error) = created.get("Error").and_then(|v| v.as_str()) {
                return Err(WalletError::Network(format!(
                    "TronGrid menolak membuat transaksi: {}",
                    wallet_core::sanitize_external_error(error)
                )));
            }
            let tx_id = created
                .get("txID")
                .and_then(|v| v.as_str())
                .ok_or_else(|| WalletError::InvalidInput("TronGrid tanpa txID".into()))?;
            let signature = wallet_tron::sign_tx_id(&seed, tx_id)?;
            let mut signed = created.clone();
            signed["signature"] = json!([signature]);
            let broadcast =
                app.tron_broadcast_json("/wallet/broadcasttransaction", &signed)?;
            let success = broadcast
                .get("result")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !success {
                let message = broadcast
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("broadcast ditolak");
                return Err(WalletError::Network(format!(
                    "Broadcast TRON ditolak: {}",
                    wallet_core::sanitize_external_error(message)
                )));
            }
            (tx_id.to_string(), "bandwidth/energy".to_string())
        }
        _ => {
            let rpc = app.rpc_urls(&params.network_id)?;
            let amount_u256 = U256::from_str_radix(&amount_raw, 10)
                .map_err(|_| WalletError::InvalidInput("jumlah tidak valid".into()))?;
            let (tx_to, value, data) = if let Some(contract) = &params.contract_address {
                (
                    contract.clone(),
                    U256::ZERO,
                    abi::transfer_data(&abi::parse_address(&to)?, amount_u256),
                )
            } else {
                (to.clone(), amount_u256, Vec::new())
            };
            let (hash, max_fee) =
                evm_send_signed(app, &params.network_id, &rpc, &seed, &tx_to, value, data)?;
            let network = wallet_networks::network_by_id(&params.network_id).unwrap();
            (
                hash,
                format!("maks {} {}", format_wei_as_native(max_fee, 18), network.symbol),
            )
        }
    };

    app.record_transaction_detailed(
        &params.network_id,
        &tx_hash,
        "out",
        format!("{} {}", format_units(&amount_raw, decimals), symbol),
        fee_display,
        &from,
        &to,
        &amount_raw,
        &symbol,
        Some(decimals),
    )?;

    Ok(json!({
        "tx_hash": tx_hash,
        "explorer_url": explorer_tx_url(&params.network_id, &tx_hash),
        "status": "pending",
    }))
}

// ---------------------------------------------------------------- history

pub fn get_history(app: &App, refresh: bool) -> WalletResult<Value> {
    let seed = app.session_seed()?;
    let wallet_id = app.session_wallet_id()?;
    if refresh {
        refresh_history(app, &seed, wallet_id);
    }
    // Alamat dikenal untuk filter dust: kontak wallet ini + alamat
    // sendiri semua jaringan. Pengirim di luar itu = tak dikenal.
    let mut known_addresses: Vec<String> = app
        .addresses_for_seed(&seed)
        .map(|list| list.into_iter().map(|a| a.address).collect())
        .unwrap_or_default();
    if let Ok(contacts) = app.storage.list_contacts(wallet_id) {
        known_addresses.extend(contacts.into_iter().map(|c| c.address));
    }
    let transactions: Vec<Value> = app
        .storage
        .list_transactions(wallet_id, 100)?
        .into_iter()
        .map(|tx| {
            // Dust hanya ditandai bila riwayat memuat from + amount_raw;
            // riwayat lokal tanpa from tidak dikarang pengirimnya.
            let decimals = tx.asset_decimals.unwrap_or_else(|| {
                wallet_networks::network_by_id(&tx.network)
                    .map(|n| n.decimals)
                    .unwrap_or(18)
            });
            let symbol = if tx.asset_symbol.is_empty() {
                wallet_networks::network_by_id(&tx.network)
                    .map(|n| n.symbol.to_string())
                    .unwrap_or_default()
            } else {
                tx.asset_symbol.clone()
            };
            let dust = wallet_security::activity::classify_dust(
                &symbol,
                decimals,
                &tx.direction,
                if tx.amount_raw.is_empty() { None } else { Some(tx.amount_raw.as_str()) },
                if tx.from_address.is_empty() { None } else { Some(tx.from_address.as_str()) },
                &known_addresses,
            );
            json!({
                "id": tx.id,
                "network_id": tx.network,
                "tx_hash": tx.tx_hash,
                "direction": tx.direction,
                "amount": tx.amount,
                "fee": tx.fee,
                "status": tx.status,
                "created_at": tx.created_at,
                "explorer_url": explorer_tx_url(&tx.network, &tx.tx_hash),
                "from_address": if tx.from_address.is_empty() {
                    Value::Null
                } else {
                    json!(tx.from_address)
                },
                "to_address": if tx.to_address.is_empty() {
                    Value::Null
                } else {
                    json!(tx.to_address)
                },
                "is_dust": dust.is_dust,
                "spam_label": dust.spam_label,
            })
        })
        .collect();
    let wallet_name = app
        .storage
        .wallet_by_id(wallet_id)
        .ok()
        .flatten()
        .map(|w| w.name);
    Ok(json!({
        "wallet_id": wallet_id,
        "wallet_name": wallet_name,
        "transactions": transactions,
        "unusual_activity": app.unusual_activity_json(),
    }))
}

/// Detail riwayat hasil parse API: (direction, from, to, amount_raw).
pub(crate) type HistoryDetail = (String, String, String, String);

/// Parse tx UTXO mempool.space: arah + pengirim + jumlah dari vin/vout.
pub(crate) fn parse_utxo_history_tx(item: &Value, own_address: &str) -> Option<HistoryDetail> {
    let vin = item.get("vin")?.as_array()?;
    let vout = item.get("vout")?.as_array()?;
    let mut from_own = false;
    let mut first_sender = String::new();
    for input in vin {
        if let Some(prevout) = input.get("prevout") {
            if let Some(address) = prevout.get("scriptpubkey_address").and_then(|v| v.as_str()) {
                if address == own_address {
                    from_own = true;
                } else if first_sender.is_empty() {
                    first_sender = address.to_string();
                }
            }
        }
    }
    let mut received: u64 = 0;
    let mut sent_to_others: u64 = 0;
    let mut first_recipient = String::new();
    for output in vout {
        let address = output
            .get("scriptpubkey_address")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let value = output.get("value").and_then(|v| v.as_u64()).unwrap_or(0);
        if address == own_address {
            received += value;
        } else {
            sent_to_others += value;
            if first_recipient.is_empty() && !address.is_empty() {
                first_recipient = address.to_string();
            }
        }
    }
    if from_own {
        Some((
            "out".into(),
            own_address.to_string(),
            first_recipient,
            sent_to_others.to_string(),
        ))
    } else if received > 0 {
        Some(("in".into(), first_sender, own_address.to_string(), received.to_string()))
    } else {
        None
    }
}

/// Parse tx TRON native dari TronGrid /v1/accounts/{addr}/transactions.
/// Hanya TransferContract yang punya from/to/amount jelas.
pub(crate) fn parse_tron_history_tx(item: &Value, own_address: &str) -> Option<HistoryDetail> {
    let contract = item
        .get("raw_data")?
        .get("contract")?
        .as_array()?
        .first()?;
    if contract.get("type").and_then(|v| v.as_str()) != Some("TransferContract") {
        return None;
    }
    let value = contract.get("parameter")?.get("value")?;
    let owner = value.get("owner_address")?.as_str()?;
    let to = value.get("to_address")?.as_str()?;
    let amount = value
        .get("amount")
        .and_then(|v| {
            v.as_u64()
                .map(|n| n.to_string())
                .or_else(|| v.as_str().map(|s| s.to_string()))
        })?;
    let direction = if owner == own_address {
        "out"
    } else if to == own_address {
        "in"
    } else {
        return None;
    };
    Some((direction.into(), owner.to_string(), to.to_string(), amount))
}

/// Parse tx TRC-20 dari TronGrid /transactions/trc20:
/// (direction, from, to, amount_raw, symbol, decimals).
pub(crate) fn parse_trc20_history_tx(
    item: &Value,
    own_address: &str,
) -> Option<(String, String, String, String, String, u8)> {
    let from = item.get("from")?.as_str()?;
    let to = item.get("to")?.as_str()?;
    let amount = item.get("value").and_then(|v| {
        v.as_str()
            .map(|s| s.to_string())
            .or_else(|| v.as_u64().map(|n| n.to_string()))
    })?;
    let token_info = item.get("token_info").cloned().unwrap_or(json!({}));
    let symbol = token_info
        .get("symbol")
        .and_then(|v| v.as_str())
        .unwrap_or("TRC20")
        .to_string();
    let decimals = token_info
        .get("decimals")
        .and_then(|v| v.as_u64())
        .unwrap_or(6) as u8;
    let direction = if from == own_address {
        "out"
    } else if to == own_address {
        "in"
    } else {
        return None;
    };
    Some((
        direction.into(),
        from.to_string(),
        to.to_string(),
        amount,
        symbol,
        decimals,
    ))
}

/// Perbarui status dari jaringan. Kegagalan per jaringan diabaikan
/// (riwayat lokal tetap ditampilkan), bukan dikarang.
fn refresh_history(app: &App, seed: &[u8; 64], wallet_id: i64) {
    // 1) Receipt EVM untuk tx pending lokal.
    if let Ok(local) = app.storage.list_transactions(wallet_id, 100) {
        for tx in local.iter().filter(|t| t.status == "pending") {
            if wallet_networks::is_evm_network(&tx.network) {
                if let Ok(rpc) = app.rpc_urls(&tx.network) {
                    if let Ok(Some(status)) = evm_receipt_status(&rpc, &tx.tx_hash) {
                        let _ = app.storage.update_transaction_status(
                            wallet_id,
                            &tx.network,
                            &tx.tx_hash,
                            &status,
                        );
                    }
                }
            }
        }
    }
    // 2) Riwayat BTC/LTC dari API publik (dengan from+amount untuk dust).
    for network_id in ["bitcoin", "litecoin"] {
        if let (Ok(address), Ok(base)) = (
            app.address_for_network(seed, network_id),
            app.rpc_urls(network_id),
        ) {
            if let Ok(list) = net::get_json_path_urls(&base, &format!("/address/{address}/txs")) {
                if let Some(array) = list.as_array() {
                    for item in array.iter().take(25) {
                        let txid = item.get("txid").and_then(|v| v.as_str()).unwrap_or("");
                        if txid.is_empty() {
                            continue;
                        }
                        let confirmed = item
                            .get("status")
                            .and_then(|s| s.get("confirmed"))
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let fee = item.get("fee").and_then(|v| v.as_u64()).unwrap_or(0);
                        let symbol = if network_id == "bitcoin" { "BTC" } else { "LTC" };
                        let created_at = item
                            .get("status")
                            .and_then(|s| s.get("block_time"))
                            .and_then(|v| v.as_u64())
                            .map(net::iso_from_unix)
                            .unwrap_or_else(net::now_iso);
                        let detail = parse_utxo_history_tx(item, &address);
                        let (direction, from, to, amount_raw, amount) = match detail {
                            Some((direction, from, to, amount_raw)) => {
                                let amount = format!(
                                    "{} {}",
                                    format_units(&amount_raw, 8),
                                    symbol
                                );
                                (direction, from, to, amount_raw, amount)
                            }
                            None => (
                                "chain".to_string(),
                                String::new(),
                                String::new(),
                                String::new(),
                                format!("lihat explorer ({symbol})"),
                            ),
                        };
                        let _ = app.storage.upsert_transaction(
                            &wallet_storage::TransactionRecord {
                                wallet_id: Some(wallet_id),
                                network: network_id.to_string(),
                                tx_hash: txid.to_string(),
                                direction,
                                amount,
                                fee: format!("{} {}", format_units(&fee.to_string(), 8), symbol),
                                status: if confirmed { "confirmed" } else { "pending" }
                                    .to_string(),
                                created_at,
                                from_address: from,
                                to_address: to,
                                amount_raw,
                                asset_symbol: symbol.to_string(),
                                asset_decimals: Some(8),
                                ..Default::default()
                            },
                        );
                    }
                }
            }
        }
    }
    // 3) Solana signatures. Tanpa getTransaction per signature, from/
    // amount tidak diketahui — tidak dikarang, dust tidak ditandai.
    if let (Ok(address), Ok(rpc)) = (
        app.address_for_network(seed, "solana"),
        app.rpc_urls("solana"),
    ) {
        if let Ok(result) = net::json_rpc_urls(
            &rpc,
            "getSignaturesForAddress",
            json!([address, {"limit": 25}]),
        ) {
            if let Some(array) = result.as_array() {
                for item in array {
                    let signature =
                        item.get("signature").and_then(|v| v.as_str()).unwrap_or("");
                    if signature.is_empty() {
                        continue;
                    }
                    let failed = item.get("err").map(|e| !e.is_null()).unwrap_or(false);
                    let created_at = item
                        .get("blockTime")
                        .and_then(|v| v.as_u64())
                        .map(net::iso_from_unix)
                        .unwrap_or_else(net::now_iso);
                    let _ = app.storage.upsert_transaction(
                        &wallet_storage::TransactionRecord {
                            wallet_id: Some(wallet_id),
                            network: "solana".to_string(),
                            tx_hash: signature.to_string(),
                            direction: "chain".to_string(),
                            amount: "lihat explorer (SOL)".to_string(),
                            fee: "-".to_string(),
                            status: if failed { "failed" } else { "confirmed" }.to_string(),
                            created_at,
                            ..Default::default()
                        },
                    );
                }
            }
        }
    }
    // 4) TRON native + TRC-20 dari TronGrid (header API key + retry).
    if let Ok(address) = app.address_for_network(seed, "tron") {
        if let Ok(info) =
            app.tron_get_json(&format!("/v1/accounts/{address}/transactions?limit=25"))
        {
            if let Some(array) = info.get("data").and_then(|d| d.as_array()) {
                for item in array {
                    let txid = item.get("txID").and_then(|v| v.as_str()).unwrap_or("");
                    if txid.is_empty() {
                        continue;
                    }
                    let created_at = item
                        .get("block_timestamp")
                        .and_then(|v| v.as_u64())
                        .map(|ms| net::iso_from_unix(ms / 1000))
                        .unwrap_or_else(net::now_iso);
                    let detail = parse_tron_history_tx(item, &address);
                    let (direction, from, to, amount_raw, amount) = match detail {
                        Some((direction, from, to, amount_raw)) => {
                            let amount =
                                format!("{} TRX", format_units(&amount_raw, 6));
                            (direction, from, to, amount_raw, amount)
                        }
                        None => (
                            "chain".to_string(),
                            String::new(),
                            String::new(),
                            String::new(),
                            "lihat explorer (TRX)".to_string(),
                        ),
                    };
                    let _ = app.storage.upsert_transaction(
                        &wallet_storage::TransactionRecord {
                            wallet_id: Some(wallet_id),
                            network: "tron".to_string(),
                            tx_hash: txid.to_string(),
                            direction,
                            amount,
                            fee: "-".to_string(),
                            status: "confirmed".to_string(),
                            created_at,
                            from_address: from,
                            to_address: to,
                            amount_raw,
                            asset_symbol: "TRX".to_string(),
                            asset_decimals: Some(6),
                            ..Default::default()
                        },
                    );
                }
            }
        }
        // TRC-20 (termasuk dust USDT dari pengirim tak dikenal).
        if let Ok(info) = app.tron_get_json(&format!(
            "/v1/accounts/{address}/transactions/trc20?limit=25"
        )) {
            if let Some(array) = info.get("data").and_then(|d| d.as_array()) {
                for item in array {
                    let txid = item
                        .get("transaction_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if txid.is_empty() {
                        continue;
                    }
                    let Some((direction, from, to, amount_raw, symbol, decimals)) =
                        parse_trc20_history_tx(item, &address)
                    else {
                        continue;
                    };
                    let created_at = item
                        .get("block_timestamp")
                        .and_then(|v| v.as_u64())
                        .map(|ms| net::iso_from_unix(ms / 1000))
                        .unwrap_or_else(net::now_iso);
                    let _ = app.storage.upsert_transaction(
                        &wallet_storage::TransactionRecord {
                            wallet_id: Some(wallet_id),
                            network: "tron".to_string(),
                            // Suffix kontrak agar tidak bentrok dengan
                            // catatan native tx yang sama.
                            tx_hash: txid.to_string(),
                            direction,
                            amount: format!(
                                "{} {}",
                                format_units(&amount_raw, decimals),
                                symbol
                            ),
                            fee: "-".to_string(),
                            status: "confirmed".to_string(),
                            created_at,
                            from_address: from,
                            to_address: to,
                            amount_raw,
                            asset_symbol: symbol,
                            asset_decimals: Some(decimals),
                            ..Default::default()
                        },
                    );
                }
            }
        }
    }
}

// ------------------------------------------------------- custom token/inspect

pub(crate) struct TokenMetadata {
    pub(crate) name: String,
    pub(crate) symbol: String,
    pub(crate) decimals: u8,
    pub(crate) total_supply: U256,
}

pub(crate) fn fetch_token_metadata(rpc: &[String], contract: &str) -> WalletResult<TokenMetadata> {
    let name = evm_call(rpc, contract, &abi::simple_call_data("name()"))
        .and_then(|out| abi::decode_string(&out))
        .unwrap_or_else(|_| "Token tidak dikenal".to_string());
    let symbol = evm_call(rpc, contract, &abi::simple_call_data("symbol()"))
        .and_then(|out| abi::decode_string(&out))
        .map_err(|_| {
            WalletError::InvalidInput(
                "contract tidak menjawab symbol(); kemungkinan bukan token ERC-20/BEP-20".into(),
            )
        })?;
    let decimals_out = evm_call(rpc, contract, &abi::simple_call_data("decimals()"))?;
    let decimals: u8 = abi::decode_u256(&decimals_out)?
        .try_into()
        .map_err(|_| WalletError::InvalidInput("decimals token tidak wajar".into()))?;
    if decimals > 36 {
        return Err(WalletError::InvalidInput("decimals token tidak wajar".into()));
    }
    let supply_out = evm_call(rpc, contract, &abi::simple_call_data("totalSupply()"))?;
    let total_supply = abi::decode_u256(&supply_out)?;
    Ok(TokenMetadata { name, symbol, decimals, total_supply })
}

pub fn add_custom_token(app: &App, payload: &Value) -> WalletResult<Value> {
    let wallet_id = app.session_wallet_id()?;
    let network = payload
        .get("network_id")
        .or_else(|| payload.get("network"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| WalletError::InvalidInput("network_id wajib ada".into()))?;
    let contract_input = require_str(payload, "contract_address")?;
    let checksummed = wallet_token_manager::validate_custom_token(network, contract_input)?;
    // Lookup metadata on-chain nyata; gagal = tidak disimpan.
    let rpc = app.rpc_urls(network)?;
    let metadata = fetch_token_metadata(&rpc, &checksummed)?;
    let token = app.storage.add_custom_token(wallet_id, network, &checksummed)?;
    app.storage.update_custom_token_metadata(
        token.id,
        Some(&metadata.symbol),
        Some(metadata.decimals),
        false,
        "onchain-metadata",
    )?;
    let saved = app
        .session_custom_tokens()?
        .into_iter()
        .find(|t| t.id == token.id)
        .unwrap_or(token);
    Ok(json!({
        "token": saved,
        "metadata": {
            "name": metadata.name,
            "symbol": metadata.symbol,
            "decimals": metadata.decimals,
            "total_supply_display": format_units(&metadata.total_supply.to_string(), metadata.decimals),
        }
    }))
}

pub fn inspect_token(app: &App, payload: &Value) -> WalletResult<Value> {
    app.session_seed()?;
    let network = payload
        .get("network_id")
        .or_else(|| payload.get("network"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| WalletError::InvalidInput("network_id wajib ada".into()))?;
    let contract_input = require_str(payload, "contract_address")?;
    let contract = wallet_token_manager::validate_custom_token(network, contract_input)?;
    let rpc = app.rpc_urls(network)?;
    let metadata = fetch_token_metadata(&rpc, &contract)?;

    // Bytecode untuk analisis selector statis.
    let code_result = net::json_rpc_urls(&rpc, "eth_getCode", json!([contract, "latest"]))?;
    let code_hex = code_result.as_str().unwrap_or("0x");
    let bytecode = hex::decode(code_hex.strip_prefix("0x").unwrap_or(code_hex))
        .unwrap_or_default();
    let is_contract = !bytecode.is_empty() && bytecode != vec![0u8];

    let has_mint = abi::bytecode_contains_selector(&bytecode, "mint(address,uint256)")
        || abi::bytecode_contains_selector(&bytecode, "mint(uint256)");
    let has_blacklist = abi::bytecode_contains_selector(&bytecode, "blacklist(address)")
        || abi::bytecode_contains_selector(&bytecode, "addBlackList(address)")
        || abi::bytecode_contains_selector(&bytecode, "setBlacklist(address,bool)");
    let pausable = abi::bytecode_contains_selector(&bytecode, "pause()")
        || abi::bytecode_contains_selector(&bytecode, "setPaused(bool)");
    let has_owner_fn = abi::bytecode_contains_selector(&bytecode, "owner()");

    // owner() aktual bila ada.
    let (owner_address, ownership_renounced) = if has_owner_fn {
        match evm_call(&rpc, &contract, &abi::simple_call_data("owner()"))
            .and_then(|out| abi::decode_address(&out))
        {
            Ok(owner) => {
                let renounced = owner == [0u8; 20];
                (
                    Some(wallet_evm::to_checksum_address(&owner)),
                    Some(renounced),
                )
            }
            Err(_) => (None, None),
        }
    } else {
        (None, None)
    };

    // Likuiditas: pair token/wrapped-native di factory DEX jaringan ini.
    let (pair_address, liquidity_exists) = match wallet_networks::dex_for_network(network) {
        Some(dex) => {
            let token_bytes = abi::parse_address(&contract)?;
            let wrapped_bytes = abi::parse_address(dex.wrapped_native)?;
            match evm_call(
                &rpc,
                dex.factory,
                &abi::get_pair_data(&token_bytes, &wrapped_bytes),
            )
            .and_then(|out| abi::decode_address(&out))
            {
                Ok(pair) => {
                    let exists = pair != [0u8; 20];
                    (
                        if exists {
                            Some(wallet_evm::to_checksum_address(&pair))
                        } else {
                            None
                        },
                        Some(exists),
                    )
                }
                Err(_) => (None, None),
            }
        }
        None => (None, None),
    };

    let indicators = wallet_security::ContractIndicators {
        // Verifikasi source via explorer API butuh API key di jaringan
        // utama; tanpa key statusnya jujur "tidak dapat diverifikasi".
        source_verified: None,
        has_mint_function: Some(has_mint),
        has_blacklist_function: Some(has_blacklist),
        pausable: Some(pausable),
        owner_privileges: Some(has_owner_fn && ownership_renounced != Some(true)),
        ownership_renounced,
        // Terkunci/tidak butuh data locker; yang diketahui hanya ada pair.
        liquidity_locked: None,
        top10_holder_percent: None,
        honeypot_indicator: None,
    };
    let mut assessment = wallet_security::assess(
        &indicators,
        "RPC on-chain + analisis selector bytecode (statis)",
    );
    if !is_contract {
        assessment.category = wallet_security::RiskCategory::HighRiskIndicators;
        assessment
            .reasons
            .push("Alamat ini tidak punya bytecode kontrak di jaringan tersebut".to_string());
    }
    assessment.reasons.push(
        "Status verifikasi source di explorer tidak dapat diperiksa tanpa API key; anggap belum terverifikasi."
            .to_string(),
    );
    match liquidity_exists {
        Some(true) => assessment.reasons.push(format!(
            "Pair likuiditas ditemukan di DEX jaringan ini: {}",
            pair_address.clone().unwrap_or_default()
        )),
        Some(false) => assessment
            .reasons
            .push("Tidak ada pair likuiditas token/wrapped-native di DEX utama jaringan ini; token mungkin tidak bisa dijual.".to_string()),
        None => assessment
            .reasons
            .push("Likuiditas tidak dapat diperiksa di jaringan ini.".to_string()),
    }
    assessment.reasons.push(
        "Konsentrasi holder dan honeypot penuh tidak diperiksa (butuh indexer/simulasi khusus); hasil ini bukan jaminan aman."
            .to_string(),
    );

    Ok(json!({
        "network_id": network,
        "contract_address": contract,
        "category": assessment.category.label_id(),
        "reasons": assessment.reasons,
        "source": assessment.source,
        "metadata": {
            "name": metadata.name,
            "symbol": metadata.symbol,
            "decimals": metadata.decimals,
            "total_supply_display": format_units(&metadata.total_supply.to_string(), metadata.decimals),
        },
        "indicators": {
            "is_contract": is_contract,
            "source_verified": Value::Null,
            "has_mint_function": has_mint,
            "has_blacklist_function": has_blacklist,
            "pausable": pausable,
            "has_owner_function": has_owner_fn,
            "owner_address": owner_address,
            "ownership_renounced": ownership_renounced,
            "liquidity_pair": pair_address,
            "liquidity_exists": liquidity_exists,
        },
    }))
}

// ------------------------------------------------------------------- swap

struct SwapParams {
    network_id: String,
    token_in: String,
    token_out: String,
    amount: String,
    slippage_bps: u32,
}

fn parse_swap_params(payload: &Value) -> WalletResult<SwapParams> {
    Ok(SwapParams {
        network_id: require_str(payload, "network_id")?.to_string(),
        token_in: require_str(payload, "token_in")?.trim().to_string(),
        token_out: require_str(payload, "token_out")?.trim().to_string(),
        amount: require_str(payload, "amount")?.trim().to_string(),
        slippage_bps: payload
            .get("slippage_bps")
            .and_then(|v| v.as_u64())
            .unwrap_or(wallet_swap::DEFAULT_SLIPPAGE_BPS as u64) as u32,
    })
}

/// Resolusi token swap: "native" atau contract address.
/// Mengembalikan (contract untuk path, decimals, symbol, is_native).
fn resolve_swap_token(
    app: &App,
    network_id: &str,
    token: &str,
) -> WalletResult<(String, u8, String, bool)> {
    let dex = wallet_networks::dex_for_network(network_id).ok_or_else(|| {
        WalletError::InvalidInput(format!(
            "swap hanya untuk ethereum/bnb/polygon, bukan '{network_id}'"
        ))
    })?;
    let network = wallet_networks::network_by_id(network_id).unwrap();
    if token.eq_ignore_ascii_case("native") {
        return Ok((
            dex.wrapped_native.to_string(),
            18,
            network.symbol.to_string(),
            true,
        ));
    }
    let contract = wallet_evm::validate_evm_address(token)?;
    if contract.eq_ignore_ascii_case(dex.wrapped_native) {
        return Ok((contract, 18, dex.wrapped_symbol.to_string(), false));
    }
    for known in wallet_networks::KNOWN_TOKENS {
        if known.network_id == network_id
            && known.contract_address.eq_ignore_ascii_case(&contract)
        {
            return Ok((contract, known.decimals, known.symbol.to_string(), false));
        }
    }
    for custom in app.session_custom_tokens()? {
        if custom.network == network_id
            && custom.contract_address.eq_ignore_ascii_case(&contract)
        {
            return Ok((
                contract,
                custom.decimals.unwrap_or(18),
                custom.symbol.unwrap_or_else(|| "TOKEN".into()),
                false,
            ));
        }
    }
    let rpc = app.rpc_urls(network_id)?;
    let metadata = fetch_token_metadata(&rpc, &contract)?;
    Ok((contract, metadata.decimals, metadata.symbol, false))
}

struct SwapQuote {
    amount_in_raw: U256,
    amount_out_raw: U256,
    min_received_raw: U256,
    path: Vec<String>,
    price_impact_percent: Option<f64>,
    needs_approval: bool,
    symbol_in: String,
    symbol_out: String,
    decimals_out: u8,
    contract_in: String,
    is_native_in: bool,
    is_native_out: bool,
}

fn swap_quote_internal(app: &App, params: &SwapParams) -> WalletResult<SwapQuote> {
    wallet_swap::validate_slippage(params.slippage_bps)?;
    let dex = wallet_networks::dex_for_network(&params.network_id).ok_or_else(|| {
        WalletError::InvalidInput(format!(
            "swap hanya untuk ethereum/bnb/polygon, bukan '{}'",
            params.network_id
        ))
    })?;
    let seed = app.session_seed()?;
    let from = wallet_evm::address_from_seed(&seed)?;
    let (contract_in, decimals_in, symbol_in, is_native_in) =
        resolve_swap_token(app, &params.network_id, &params.token_in)?;
    let (contract_out, decimals_out, symbol_out, is_native_out) =
        resolve_swap_token(app, &params.network_id, &params.token_out)?;
    if contract_in.eq_ignore_ascii_case(&contract_out) {
        return Err(WalletError::InvalidInput(
            "token asal dan tujuan tidak boleh sama".into(),
        ));
    }
    let amount_raw_text = parse_units(&params.amount, decimals_in)?;
    let amount_in = U256::from_str_radix(&amount_raw_text, 10)
        .map_err(|_| WalletError::InvalidInput("jumlah tidak valid".into()))?;
    if amount_in.is_zero() {
        return Err(WalletError::InvalidInput("jumlah swap harus lebih dari 0".into()));
    }
    wallet_swap::validate_quote_request(&wallet_swap::QuoteRequest {
        network: params.network_id.clone(),
        token_in: contract_in.clone(),
        token_out: contract_out.clone(),
        amount_in: amount_in.try_into().unwrap_or(u128::MAX),
        slippage_bps: params.slippage_bps,
    })?;

    let rpc = app.rpc_urls(&params.network_id)?;
    // Saldo cukup?
    if is_native_in {
        let balance = evm_native_balance(&rpc, &from)?;
        if balance <= amount_in {
            return Err(WalletError::InvalidInput(format!(
                "saldo {} tidak cukup untuk swap + gas: punya {}",
                symbol_in,
                format_wei_as_native(balance, 18)
            )));
        }
    } else {
        let balance = evm_token_balance(&rpc, &contract_in, &from)?;
        if balance < amount_in {
            return Err(WalletError::InvalidInput(format!(
                "saldo {} tidak cukup: punya {}",
                symbol_in,
                format_units(&balance.to_string(), decimals_in)
            )));
        }
    }

    // Kandidat path: langsung, via wrapped native, via USDT.
    let mut candidates: Vec<Vec<String>> = vec![vec![contract_in.clone(), contract_out.clone()]];
    if !contract_in.eq_ignore_ascii_case(dex.wrapped_native)
        && !contract_out.eq_ignore_ascii_case(dex.wrapped_native)
    {
        candidates.push(vec![
            contract_in.clone(),
            dex.wrapped_native.to_string(),
            contract_out.clone(),
        ]);
    }
    if !contract_in.eq_ignore_ascii_case(dex.usdt)
        && !contract_out.eq_ignore_ascii_case(dex.usdt)
    {
        candidates.push(vec![
            contract_in.clone(),
            dex.usdt.to_string(),
            contract_out.clone(),
        ]);
    }

    let mut best: Option<(U256, Vec<String>)> = None;
    let mut last_error = String::new();
    for path in candidates {
        let path_bytes: Vec<[u8; 20]> = path
            .iter()
            .map(|a| abi::parse_address(a))
            .collect::<WalletResult<Vec<_>>>()?;
        match evm_call(
            &rpc,
            dex.router,
            &abi::get_amounts_out_data(amount_in, &path_bytes),
        )
        .and_then(|out| abi::decode_u256_array(&out))
        {
            Ok(amounts) => {
                if let Some(out_amount) = amounts.last() {
                    if !out_amount.is_zero()
                        && best.as_ref().map(|(b, _)| *out_amount > *b).unwrap_or(true)
                    {
                        best = Some((*out_amount, path));
                    }
                }
            }
            Err(e) => last_error = e.to_string(),
        }
    }
    let (amount_out, path) = best.ok_or_else(|| {
        WalletError::InvalidInput(format!(
            "tidak ada likuiditas/quote {} untuk pasangan ini di jaringan {}. {}",
            dex.dex_name, params.network_id, last_error
        ))
    })?;

    let min_received = wallet_swap::minimum_received(
        amount_out.try_into().map_err(|_| {
            WalletError::InvalidInput("jumlah hasil swap terlalu besar".into())
        })?,
        params.slippage_bps,
    )?;
    let min_received_raw = U256::from(min_received);

    // Price impact estimasi: quote 1% jumlah, diskalakan 100x.
    let price_impact_percent = {
        let small = amount_in / U256::from(100u64);
        if small.is_zero() {
            None
        } else {
            let path_bytes: Vec<[u8; 20]> = path
                .iter()
                .map(|a| abi::parse_address(a))
                .collect::<WalletResult<Vec<_>>>()?;
            match evm_call(
                &rpc,
                dex.router,
                &abi::get_amounts_out_data(small, &path_bytes),
            )
            .and_then(|out| abi::decode_u256_array(&out))
            {
                Ok(amounts) => amounts.last().and_then(|small_out| {
                    let expected = *small_out * U256::from(100u64);
                    if expected.is_zero() {
                        None
                    } else {
                        let ratio = amount_out.to_string().parse::<f64>().ok()?
                            / expected.to_string().parse::<f64>().ok()?;
                        Some(((1.0 - ratio) * 100.0).max(0.0))
                    }
                }),
                Err(_) => None,
            }
        }
    };

    let needs_approval = if is_native_in {
        false
    } else {
        let owner = abi::parse_address(&from)?;
        let spender = abi::parse_address(dex.router)?;
        let allowance_out = evm_call(
            &rpc,
            &contract_in,
            &abi::allowance_data(&owner, &spender),
        )?;
        abi::decode_u256(&allowance_out)? < amount_in
    };

    Ok(SwapQuote {
        amount_in_raw: amount_in,
        amount_out_raw: amount_out,
        min_received_raw,
        path,
        price_impact_percent,
        needs_approval,
        symbol_in,
        symbol_out,
        decimals_out,
        contract_in,
        is_native_in,
        is_native_out,
    })
}

pub fn swap_quote(app: &App, payload: &Value) -> WalletResult<Value> {
    let params = parse_swap_params(payload)?;
    let quote = swap_quote_internal(app, &params)?;
    let dex = wallet_networks::dex_for_network(&params.network_id).unwrap();
    let mut warnings = network_warnings(&params.network_id, None);
    if quote.needs_approval {
        warnings.push(format!(
            "Perlu approval {} ke router {} sebesar jumlah swap persis (bukan unlimited) sebelum swap.",
            quote.symbol_in, dex.dex_name
        ));
    }
    if let Some(impact) = quote.price_impact_percent {
        if impact > 5.0 {
            warnings.push(format!(
                "Price impact tinggi sekitar {impact:.2}%; pertimbangkan jumlah lebih kecil."
            ));
        }
    }
    Ok(json!({
        "network_id": params.network_id,
        "dex": dex.dex_name,
        "router": dex.router,
        "symbol_in": quote.symbol_in,
        "symbol_out": quote.symbol_out,
        "amount_in_display": params.amount,
        "amount_out_display": format_units(&quote.amount_out_raw.to_string(), quote.decimals_out),
        "min_received_display": format_units(&quote.min_received_raw.to_string(), quote.decimals_out),
        "price_impact_percent": quote.price_impact_percent,
        "path": quote.path,
        "needs_approval": quote.needs_approval,
        "slippage_bps": params.slippage_bps,
        "warnings": warnings,
    }))
}

pub fn swap_execute(app: &App, payload: &Value) -> WalletResult<Value> {
    let params = parse_swap_params(payload)?;
    let password = require_str(payload, "password")?;
    let seed = app.seed_from_password(password)?;
    let quote = swap_quote_internal(app, &params)?;
    let dex = wallet_networks::dex_for_network(&params.network_id).unwrap();
    let rpc = app.rpc_urls(&params.network_id)?;
    let from = wallet_evm::address_from_seed(&seed)?;
    let from_bytes = abi::parse_address(&from)?;
    let path_bytes: Vec<[u8; 20]> = quote
        .path
        .iter()
        .map(|a| abi::parse_address(a))
        .collect::<WalletResult<Vec<_>>>()?;
    let deadline = U256::from(net::now_unix() + 1200);

    // Approval exact amount bila perlu, tunggu konfirmasi.
    let mut approval_tx_hash: Option<String> = None;
    if quote.needs_approval {
        let router_bytes = abi::parse_address(dex.router)?;
        let data = abi::approve_data(&router_bytes, quote.amount_in_raw);
        let (hash, _fee) = evm_send_signed(
            app,
            &params.network_id,
            &rpc,
            &seed,
            &quote.contract_in,
            U256::ZERO,
            data,
        )?;
        let status = wait_evm_receipt(&rpc, &hash, 180)?;
        if status != "confirmed" {
            return Err(WalletError::InvalidInput(format!(
                "approval gagal di jaringan (tx {hash}); swap tidak dilanjutkan"
            )));
        }
        approval_tx_hash = Some(hash);
        // Catat approval yang dibuat swap ini agar muncul di
        // list_approvals (source "tercatat") dan bisa di-revoke.
        let _ = app.storage.record_approval(
            app.session_wallet_id()?,
            &params.network_id,
            &quote.contract_in,
            &quote.symbol_in,
            dex.router,
            &format!("{} Router", dex.dex_name),
            &net::now_iso(),
        );
    }

    let (signature, amount_in_arg, value) = if quote.is_native_in {
        (
            "swapExactETHForTokensSupportingFeeOnTransferTokens(uint256,address[],address,uint256)",
            None,
            quote.amount_in_raw,
        )
    } else if quote.is_native_out {
        (
            "swapExactTokensForETHSupportingFeeOnTransferTokens(uint256,uint256,address[],address,uint256)",
            Some(quote.amount_in_raw),
            U256::ZERO,
        )
    } else {
        (
            "swapExactTokensForTokensSupportingFeeOnTransferTokens(uint256,uint256,address[],address,uint256)",
            Some(quote.amount_in_raw),
            U256::ZERO,
        )
    };
    let data = abi::swap_data(
        signature,
        amount_in_arg,
        quote.min_received_raw,
        &path_bytes,
        &from_bytes,
        deadline,
    );

    // Simulasi eth_call untuk menangkap revert sebelum broadcast.
    let simulation = net::json_rpc_urls(
        &rpc,
        "eth_call",
        json!([{
            "from": from,
            "to": dex.router,
            "value": format!("0x{:x}", value),
            "data": format!("0x{}", hex::encode(&data)),
        }, "latest"]),
    );
    if let Err(e) = simulation {
        return Err(WalletError::InvalidInput(format!(
            "simulasi swap revert, transaksi tidak dikirim: {e}"
        )));
    }

    let (tx_hash, max_fee) = evm_send_signed(
        app,
        &params.network_id,
        &rpc,
        &seed,
        dex.router,
        value,
        data,
    )?;
    let network = wallet_networks::network_by_id(&params.network_id).unwrap();
    app.record_transaction(
        &params.network_id,
        &tx_hash,
        "swap",
        format!(
            "{} {} -> {} {}",
            params.amount,
            quote.symbol_in,
            format_units(&quote.amount_out_raw.to_string(), quote.decimals_out),
            quote.symbol_out
        ),
        format!("maks {} {}", format_wei_as_native(max_fee, 18), network.symbol),
    )?;

    Ok(json!({
        "tx_hash": tx_hash,
        "approval_tx_hash": approval_tx_hash,
        "explorer_url": explorer_tx_url(&params.network_id, &tx_hash),
        "status": "pending",
    }))
}

// Dipakai mcp_exec untuk network.get_fee.
pub fn network_fee_summary(app: &App, network_id: &str) -> WalletResult<Value> {
    match network_id {
        "bitcoin" | "litecoin" => {
            let base = app.rpc_urls(network_id)?;
            let fees = net::get_json_path_urls(&base, "/v1/fees/recommended")?;
            Ok(json!({ "network_id": network_id, "fees_sat_vb": fees }))
        }
        "solana" => Ok(json!({
            "network_id": network_id,
            "fee_lamports_per_signature": 5000,
            "note": "fee dasar Solana per signature; priority fee bisa menambah",
        })),
        "tron" => Ok(json!({
            "network_id": network_id,
            "note": "TRON memakai bandwidth/energy; kekurangan dibakar dari TRX",
        })),
        _ if wallet_networks::is_evm_network(network_id) => {
            let rpc = app.rpc_urls(network_id)?;
            let gas_price = net::parse_hex_u256(
                &net::json_rpc_urls(&rpc, "eth_gasPrice", json!([]))?,
            )?;
            Ok(json!({
                "network_id": network_id,
                "gas_price_wei": gas_price.to_string(),
                "gas_price_gwei": format_units(&gas_price.to_string(), 9),
            }))
        }
        _ => Err(WalletError::InvalidInput(format!(
            "jaringan '{network_id}' tidak dikenal"
        ))),
    }
}

#[allow(dead_code)]
fn _unused(_: Zeroizing<[u8; 64]>) {}

#[cfg(test)]
mod history_parser_tests {
    use super::*;

    #[test]
    fn utxo_history_parse_in_and_out() {
        let own = "bc1qown";
        let incoming = json!({
            "vin": [{ "prevout": { "scriptpubkey_address": "bc1qasing", "value": 2000 } }],
            "vout": [
                { "scriptpubkey_address": own, "value": 500 },
                { "scriptpubkey_address": "bc1qasing", "value": 1400 }
            ]
        });
        let (direction, from, _to, amount) =
            parse_utxo_history_tx(&incoming, own).unwrap();
        assert_eq!(direction, "in");
        assert_eq!(from, "bc1qasing");
        assert_eq!(amount, "500");
        // 500 sat dari asing = dust BTC.
        assert!(wallet_security::activity::classify_dust(
            "BTC", 8, &direction, Some(&amount), Some(&from), &[]
        )
        .is_dust);

        let outgoing = json!({
            "vin": [{ "prevout": { "scriptpubkey_address": own, "value": 100000 } }],
            "vout": [
                { "scriptpubkey_address": "bc1qtujuan", "value": 90000 },
                { "scriptpubkey_address": own, "value": 9000 }
            ]
        });
        let (direction, from, to, amount) =
            parse_utxo_history_tx(&outgoing, own).unwrap();
        assert_eq!((direction.as_str(), from.as_str(), to.as_str(), amount.as_str()),
                   ("out", own, "bc1qtujuan", "90000"));
    }

    #[test]
    fn tron_and_trc20_history_parse() {
        let own = "TSaya";
        let native = json!({
            "raw_data": { "contract": [{
                "type": "TransferContract",
                "parameter": { "value": {
                    "owner_address": "TAsing", "to_address": own, "amount": 1000
                }}
            }]}
        });
        let (direction, from, _to, amount) =
            parse_tron_history_tx(&native, own).unwrap();
        assert_eq!(direction, "in");
        assert_eq!(from, "TAsing");
        assert_eq!(amount, "1000");
        assert!(wallet_security::activity::classify_dust(
            "TRX", 6, &direction, Some(&amount), Some(&from), &[]
        )
        .is_dust);
        // Contract lain bukan TransferContract: tidak dikarang.
        let other = json!({
            "raw_data": { "contract": [{ "type": "TriggerSmartContract",
                "parameter": { "value": {} } }]}
        });
        assert!(parse_tron_history_tx(&other, own).is_none());

        let trc20 = json!({
            "from": "TAsing", "to": own, "value": "1000",
            "token_info": { "symbol": "USDT", "decimals": 6 }
        });
        let (direction, from, _to, amount, symbol, decimals) =
            parse_trc20_history_tx(&trc20, own).unwrap();
        assert_eq!((direction.as_str(), symbol.as_str(), decimals), ("in", "USDT", 6));
        assert!(wallet_security::activity::classify_dust(
            &symbol, decimals, &direction, Some(&amount), Some(&from), &[]
        )
        .is_dust);
    }
}
