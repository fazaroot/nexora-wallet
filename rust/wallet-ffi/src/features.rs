//! Fitur v1.1.0: kontak + cek penerima (address poisoning),
//! approval manager (list/check/revoke), riwayat harga CoinGecko,
//! dan riwayat total portfolio lokal.

use crate::net;
use crate::ops;
use crate::{require_id, require_str, App};
use serde_json::{json, Value};
use wallet_core::{format_units, WalletError, WalletResult};
use wallet_evm::abi;
use wallet_evm::U256;

// ------------------------------------------------------------ kontak

/// Normalisasi nama jaringan kontak ke network_id kanonis.
/// Menerima id ("bnb"), simbol ("BNB"/"BSC"), dan "evm".
pub(crate) fn normalize_contact_network(input: &str) -> WalletResult<String> {
    let lower = input.trim().to_lowercase();
    let id = match lower.as_str() {
        "btc" | "bitcoin" => "bitcoin",
        "ltc" | "litecoin" => "litecoin",
        "eth" | "ethereum" | "erc20" | "erc-20" => "ethereum",
        "bnb" | "bsc" | "bep20" | "bep-20" => "bnb",
        "pol" | "matic" | "polygon" => "polygon",
        "sol" | "solana" => "solana",
        "trx" | "tron" | "trc20" | "trc-20" => "tron",
        "sepolia" => "sepolia",
        "bsc-testnet" | "bsc_testnet" => "bsc-testnet",
        "evm" => "evm",
        other => {
            return Err(WalletError::InvalidInput(format!(
                "jaringan kontak '{other}' tidak dikenal"
            )))
        }
    };
    Ok(id.to_string())
}

fn validate_contact_address(network_id: &str, address: &str) -> WalletResult<String> {
    if network_id == "evm" {
        return wallet_evm::validate_evm_address(address);
    }
    ops::validate_recipient(network_id, address.trim())
}

fn contact_json(contact: &wallet_storage::ContactRecord) -> Value {
    json!({
        "id": contact.id,
        "name": contact.name,
        "address": contact.address,
        "network": contact.network,
        "note": contact.note,
        "created_at": contact.created_at,
    })
}

struct ContactParams {
    name: String,
    address: String,
    network: String,
    note: String,
}

fn parse_contact_params(payload: &Value) -> WalletResult<ContactParams> {
    let name = require_str(payload, "name")?.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(WalletError::InvalidInput("nama kontak wajib 1-64 karakter".into()));
    }
    let network = normalize_contact_network(require_str(payload, "network")?)?;
    let address = validate_contact_address(&network, require_str(payload, "address")?)?;
    let note = payload
        .get("note")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if note.chars().count() > 256 {
        return Err(WalletError::InvalidInput("catatan kontak maksimal 256 karakter".into()));
    }
    Ok(ContactParams {
        name: name.to_string(),
        address,
        network,
        note: note.to_string(),
    })
}

pub fn list_contacts(app: &App) -> WalletResult<Value> {
    let wallet_id = app.session_wallet_id()?;
    let contacts: Vec<Value> = app
        .storage
        .list_contacts(wallet_id)?
        .iter()
        .map(contact_json)
        .collect();
    Ok(json!({ "contacts": contacts }))
}

pub fn add_contact(app: &App, payload: &Value) -> WalletResult<Value> {
    let wallet_id = app.session_wallet_id()?;
    let params = parse_contact_params(payload)?;
    let contact = app.storage.insert_contact(
        wallet_id,
        &params.name,
        &params.address,
        &params.network,
        &params.note,
        &net::now_iso(),
    )?;
    Ok(json!({ "contact": contact_json(&contact) }))
}

pub fn update_contact(app: &App, payload: &Value) -> WalletResult<Value> {
    let wallet_id = app.session_wallet_id()?;
    let id = require_id(payload)?;
    let params = parse_contact_params(payload)?;
    let contact = app.storage.update_contact(
        wallet_id,
        id,
        &params.name,
        &params.address,
        &params.network,
        &params.note,
    )?;
    Ok(json!({ "contact": contact_json(&contact) }))
}

pub fn delete_contact(app: &App, payload: &Value) -> WalletResult<Value> {
    let wallet_id = app.session_wallet_id()?;
    app.storage.delete_contact(wallet_id, require_id(payload)?)?;
    Ok(json!({}))
}

/// Kemiripan address poisoning: beda alamat tapi 6 karakter awal dan
/// 4 karakter akhir sama (case-insensitive).
pub(crate) fn looks_like_poisoning(candidate: &str, known: &str) -> bool {
    let a = candidate.trim().to_lowercase();
    let b = known.trim().to_lowercase();
    if a == b || a.len() < 12 || b.len() < 12 {
        return false;
    }
    a[..6] == b[..6] && a[a.len() - 4..] == b[b.len() - 4..]
}

pub fn check_recipient(app: &App, payload: &Value) -> WalletResult<Value> {
    let address_input = require_str(payload, "address")?.trim();
    let network = normalize_contact_network(require_str(payload, "network")?)?;
    let validated = validate_contact_address(&network, address_input);
    let valid = validated.is_ok();
    // Kontak wallet sesi; bila terkunci, kontak wallet aktif terakhir
    // (alamat kontak bukan secret, dan peringatan poisoning justru
    // penting sebelum pengguna terlanjur percaya alamat palsu).
    let wallet_id = app
        .session_wallet_id()
        .ok()
        .or_else(|| app.storage.active_wallet_id().ok().flatten());
    let mut known_contact: Option<String> = None;
    let mut similar_contact: Option<String> = None;
    let mut poisoning_warning: Option<String> = None;
    if let Some(wallet_id) = wallet_id {
        if let Ok(contacts) = app.storage.list_contacts(wallet_id) {
            for contact in contacts.iter().filter(|c| c.network == network) {
                if contact.address.eq_ignore_ascii_case(address_input) {
                    known_contact = Some(contact.name.clone());
                    break;
                }
                if similar_contact.is_none()
                    && looks_like_poisoning(address_input, &contact.address)
                {
                    similar_contact = Some(contact.name.clone());
                    poisoning_warning = Some(format!(
                        "PERINGATAN address poisoning: alamat ini mirip kontak '{}' ({}) di awal dan akhir, tapi TIDAK identik. Periksa setiap karakter sebelum mengirim.",
                        contact.name, contact.address
                    ));
                }
            }
        }
    }
    if known_contact.is_some() {
        similar_contact = None;
        poisoning_warning = None;
    }
    Ok(json!({
        "valid": valid,
        "poisoning_warning": poisoning_warning,
        "similar_contact": similar_contact,
        "known_contact": known_contact,
    }))
}

// ------------------------------------------------------------ approvals

struct ApprovalItem {
    id: i64,
    network_id: String,
    token: String,
    token_symbol: String,
    spender: String,
    spender_label: String,
    source: &'static str,
}

/// Simbol + desimal token: registry dikenal, custom token sesi,
/// lalu metadata on-chain.
fn token_symbol_decimals(
    app: &App,
    network_id: &str,
    token: &str,
    rpc: &[String],
) -> WalletResult<(String, u8)> {
    for known in wallet_networks::KNOWN_TOKENS {
        if known.network_id == network_id && known.contract_address.eq_ignore_ascii_case(token) {
            return Ok((known.symbol.to_string(), known.decimals));
        }
    }
    if let Ok(customs) = app.session_custom_tokens() {
        for custom in customs {
            if custom.network == network_id
                && custom.contract_address.eq_ignore_ascii_case(token)
            {
                if let (Some(symbol), Some(decimals)) = (custom.symbol, custom.decimals) {
                    return Ok((symbol, decimals));
                }
            }
        }
    }
    let metadata = ops::fetch_token_metadata(rpc, token)?;
    Ok((metadata.symbol, metadata.decimals))
}

/// Bangun JSON satu approval; kegagalan RPC masuk `error`, bukan
/// menggagalkan seluruh daftar.
fn approval_json(app: &App, item: &ApprovalItem) -> Value {
    let network_name = wallet_networks::network_by_id(&item.network_id)
        .map(|n| n.name)
        .unwrap_or("EVM");
    let base = |allowance_raw: Option<String>,
                allowance_display: Option<String>,
                unlimited: bool,
                symbol: String,
                error: Option<String>| {
        json!({
            "id": item.id,
            "network_id": item.network_id,
            "network_name": network_name,
            "token": item.token,
            "token_symbol": symbol,
            "spender": item.spender,
            "spender_label": item.spender_label,
            "allowance_raw": allowance_raw,
            "allowance_display": allowance_display,
            "unlimited": unlimited,
            "source": item.source,
            "error": error,
        })
    };
    // Catatan lama dengan checksum/format alamat tidak valid ditandai
    // error per item, bukan menggagalkan daftar / memanggil RPC.
    for (label, address) in [("token", &item.token), ("spender", &item.spender)] {
        if let Err(e) = wallet_evm::validate_evm_address(address) {
            return base(
                None,
                None,
                false,
                item.token_symbol.clone(),
                Some(format!(
                    "Catatan approval tidak valid: alamat {label} {address} gagal validasi ({e}).                      Catatan ini diabaikan untuk revoke; periksa manual di explorer bila ragu."
                )),
            );
        }
    }
    let seed = match app.session_seed() {
        Ok(seed) => seed,
        Err(e) => {
            return base(None, None, false, item.token_symbol.clone(), Some(e.to_string()))
        }
    };
    let owner = match wallet_evm::address_from_seed(&seed) {
        Ok(owner) => owner,
        Err(e) => {
            return base(None, None, false, item.token_symbol.clone(), Some(e.to_string()))
        }
    };
    let rpc = match app.rpc_urls(&item.network_id) {
        Ok(rpc) => rpc,
        Err(e) => {
            return base(None, None, false, item.token_symbol.clone(), Some(e.to_string()))
        }
    };
    let allowance = (|| -> WalletResult<U256> {
        let owner_bytes = abi::parse_address(&owner)?;
        let spender_bytes = abi::parse_address(&item.spender)?;
        let output = ops::evm_call(
            &rpc,
            &item.token,
            &abi::allowance_data(&owner_bytes, &spender_bytes),
        )?;
        abi::decode_u256(&output)
    })();
    match allowance {
        Ok(value) => {
            let (symbol, decimals) =
                token_symbol_decimals(app, &item.network_id, &item.token, &rpc)
                    .unwrap_or_else(|_| {
                        (
                            if item.token_symbol.is_empty() {
                                "TOKEN".to_string()
                            } else {
                                item.token_symbol.clone()
                            },
                            18,
                        )
                    });
            let unlimited = value == U256::MAX;
            let display = if unlimited {
                format!("Unlimited {symbol}")
            } else {
                format!("{} {symbol}", format_units(&value.to_string(), decimals))
            };
            base(
                Some(value.to_string()),
                Some(display),
                unlimited,
                symbol,
                None,
            )
        }
        Err(e) => base(
            None,
            None,
            false,
            item.token_symbol.clone(),
            Some(e.to_string()),
        ),
    }
}

/// Spender router dikenal untuk USDT resmi + custom token jaringan itu.
fn known_router_items(app: &App) -> Vec<ApprovalItem> {
    let mut items = Vec::new();
    let mut synthetic_id = 0i64;
    for dex in wallet_networks::DEX_CONFIGS {
        let mut tokens: Vec<(String, String)> = wallet_networks::KNOWN_TOKENS
            .iter()
            .filter(|t| t.network_id == dex.network_id)
            .map(|t| (t.contract_address.to_string(), t.symbol.to_string()))
            .collect();
        if let Ok(customs) = app.session_custom_tokens() {
            for custom in customs.iter().filter(|c| c.network == dex.network_id) {
                tokens.push((
                    custom.contract_address.clone(),
                    custom.symbol.clone().unwrap_or_else(|| "TOKEN".into()),
                ));
            }
        }
        for (token, symbol) in tokens {
            synthetic_id -= 1;
            items.push(ApprovalItem {
                id: synthetic_id,
                network_id: dex.network_id.to_string(),
                token,
                token_symbol: symbol,
                spender: dex.router.to_string(),
                spender_label: format!("{} Router", dex.dex_name),
                source: "router dikenal",
            });
        }
    }
    items
}

pub fn list_approvals(app: &App) -> WalletResult<Value> {
    let wallet_id = app.session_wallet_id()?;
    let mut items: Vec<ApprovalItem> = app
        .storage
        .list_recorded_approvals(wallet_id)?
        .into_iter()
        .map(|record| ApprovalItem {
            id: record.id,
            network_id: record.network_id,
            token: wallet_evm::validate_evm_address(&record.token)
                .unwrap_or(record.token),
            token_symbol: record.token_symbol,
            spender: wallet_evm::validate_evm_address(&record.spender)
                .unwrap_or(record.spender),
            spender_label: if record.spender_label.is_empty() {
                "Spender tercatat".to_string()
            } else {
                record.spender_label
            },
            source: "tercatat",
        })
        .collect();
    // Router dikenal yang belum tercatat.
    for known in known_router_items(app) {
        let duplicate = items.iter().any(|item| {
            item.network_id == known.network_id
                && item.token.eq_ignore_ascii_case(&known.token)
                && item.spender.eq_ignore_ascii_case(&known.spender)
        });
        if !duplicate {
            items.push(known);
        }
    }
    let approvals: Vec<Value> = items.iter().map(|item| approval_json(app, item)).collect();
    Ok(json!({ "approvals": approvals }))
}

fn parse_approval_params(payload: &Value) -> WalletResult<(String, String, String)> {
    let network_id = require_str(payload, "network_id")?.to_string();
    if !wallet_networks::is_evm_network(&network_id) {
        return Err(WalletError::InvalidInput(format!(
            "approval hanya untuk jaringan EVM, bukan '{network_id}'"
        )));
    }
    let token = wallet_evm::validate_evm_address(require_str(payload, "token")?)?;
    let spender = wallet_evm::validate_evm_address(require_str(payload, "spender")?)?;
    Ok((network_id, token, spender))
}

fn spender_label_for(network_id: &str, spender: &str) -> String {
    if let Some(dex) = wallet_networks::dex_for_network(network_id) {
        if dex.router.eq_ignore_ascii_case(spender) {
            return format!("{} Router", dex.dex_name);
        }
    }
    "Spender tidak dikenal".to_string()
}

pub fn check_approval(app: &App, payload: &Value) -> WalletResult<Value> {
    let wallet_id = app.session_wallet_id()?;
    let (network_id, token, spender) = parse_approval_params(payload)?;
    // Bila tercatat lokal, pakai id + label catatannya.
    let recorded = app
        .storage
        .list_recorded_approvals(wallet_id)?
        .into_iter()
        .find(|a| {
            a.network_id == network_id
                && a.token.eq_ignore_ascii_case(&token)
                && a.spender.eq_ignore_ascii_case(&spender)
        });
    let item = match recorded {
        Some(record) => ApprovalItem {
            id: record.id,
            network_id,
            token,
            token_symbol: record.token_symbol,
            spender,
            spender_label: if record.spender_label.is_empty() {
                spender_label_for(&record.network_id, &record.spender)
            } else {
                record.spender_label
            },
            source: "tercatat",
        },
        None => ApprovalItem {
            id: 0,
            spender_label: spender_label_for(&network_id, &spender),
            network_id,
            token,
            token_symbol: String::new(),
            spender,
            source: "router dikenal",
        },
    };
    Ok(json!({ "approval": approval_json(app, &item) }))
}

pub fn revoke_preview(app: &App, payload: &Value) -> WalletResult<Value> {
    let seed = app.session_seed()?;
    let (network_id, token, spender) = parse_approval_params(payload)?;
    let network = wallet_networks::network_by_id(&network_id).unwrap();
    let rpc = app.rpc_urls(&network_id)?;
    let owner = wallet_evm::address_from_seed(&seed)?;
    let (symbol, decimals) = token_symbol_decimals(app, &network_id, &token, &rpc)?;
    let allowance_output = ops::evm_call(
        &rpc,
        &token,
        &abi::allowance_data(&abi::parse_address(&owner)?, &abi::parse_address(&spender)?),
    )?;
    let allowance = abi::decode_u256(&allowance_output)?;
    // Estimasi gas approve(spender, 0).
    let data = abi::approve_data(&abi::parse_address(&spender)?, U256::ZERO);
    let gas_limit = ops::evm_estimate_gas(&rpc, &owner, &token, U256::ZERO, &data)?;
    let fee_kind = ops::evm_fee_kind(app, &network_id, &rpc)?;
    let price = match fee_kind {
        wallet_evm::tx::FeeKind::Legacy { gas_price } => gas_price,
        wallet_evm::tx::FeeKind::Eip1559 { max_fee, .. } => max_fee,
    };
    let max_fee = U256::from(gas_limit) * price;
    let mut warnings = ops::network_warnings(&network_id, None);
    if allowance.is_zero() {
        warnings.push(
            "Allowance spender ini sudah 0; revoke tidak mengubah apa pun tapi tetap membayar gas."
                .to_string(),
        );
    }
    if allowance == U256::MAX {
        warnings.push(
            "Allowance saat ini UNLIMITED: spender bisa memindahkan seluruh saldo token ini kapan pun sampai di-revoke."
                .to_string(),
        );
    }
    Ok(json!({
        "network_name": network.name,
        "token": token,
        "token_symbol": symbol,
        "spender": spender,
        "allowance_display": if allowance == U256::MAX {
            format!("Unlimited {symbol}")
        } else {
            format!("{} {symbol}", format_units(&allowance.to_string(), decimals))
        },
        "fee_display": format!(
            "maks {} {} (gas {})",
            ops::format_wei_as_native(max_fee, 18),
            network.symbol,
            gas_limit
        ),
        "warnings": warnings,
    }))
}

pub fn revoke_execute(app: &App, payload: &Value) -> WalletResult<Value> {
    let (network_id, token, spender) = parse_approval_params(payload)?;
    let password = require_str(payload, "password")?;
    let seed = app.seed_from_password(password)?;
    let rpc = app.rpc_urls(&network_id)?;
    let (symbol, _decimals) =
        token_symbol_decimals(app, &network_id, &token, &rpc).unwrap_or(("TOKEN".into(), 18));
    let data = abi::approve_data(&abi::parse_address(&spender)?, U256::ZERO);
    let (tx_hash, max_fee) =
        ops::evm_send_signed(app, &network_id, &rpc, &seed, &token, U256::ZERO, data)?;
    let network = wallet_networks::network_by_id(&network_id).unwrap();
    // Catat approval (agar tetap terlihat dengan allowance 0) + riwayat.
    let _ = app.storage.record_approval(
        app.session_wallet_id()?,
        &network_id,
        &token,
        &symbol,
        &spender,
        &spender_label_for(&network_id, &spender),
        &net::now_iso(),
    );
    app.record_transaction(
        &network_id,
        &tx_hash,
        "revoke",
        format!("Revoke approval {symbol}"),
        format!("maks {} {}", ops::format_wei_as_native(max_fee, 18), network.symbol),
    )?;
    Ok(json!({
        "tx_hash": tx_hash,
        "explorer_url": ops::explorer_tx_url(&network_id, &tx_hash),
        "status": "pending",
    }))
}

// ------------------------------------------------------------ harga

fn coingecko_id(symbol: &str) -> Option<&'static str> {
    match symbol.to_uppercase().as_str() {
        "BTC" => Some("bitcoin"),
        "LTC" => Some("litecoin"),
        "ETH" => Some("ethereum"),
        "BNB" => Some("binancecoin"),
        "POL" => Some("polygon-ecosystem-token"),
        "SOL" => Some("solana"),
        "TRX" => Some("tron"),
        "USDT" => Some("tether"),
        _ => None,
    }
}

/// Hari OHLC CoinGecko yang didukung; snap ke nilai didukung
/// terkecil yang >= days (1/7/30 persis untuk pilihan UI).
pub(crate) fn coingecko_ohlc_days(days: u64) -> u64 {
    for supported in [1u64, 7, 14, 30, 90, 180, 365] {
        if days <= supported {
            return supported;
        }
    }
    365
}

fn downsample_points(points: Vec<Value>, max_points: usize) -> Vec<Value> {
    if points.len() <= max_points {
        return points;
    }
    let step = points.len() as f64 / max_points as f64;
    let mut sampled = Vec::with_capacity(max_points + 1);
    let mut index = 0.0;
    while (index as usize) < points.len() {
        sampled.push(points[index as usize].clone());
        index += step;
    }
    if sampled.last() != points.last() {
        if let Some(last) = points.last() {
            sampled.push(last.clone());
        }
    }
    sampled
}

/// Parse market_chart CoinGecko -> (points, volumes). t dalam detik.
pub(crate) fn parse_market_chart(response: &Value) -> (Vec<Value>, Vec<Value>) {
    let parse_series = |key: &str, value_key: &str, positive: bool| -> Vec<Value> {
        response
            .get(key)
            .and_then(|v| v.as_array())
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| {
                        let pair = entry.as_array()?;
                        let t_ms = pair.first()?.as_f64()?;
                        let value = pair.get(1)?.as_f64()?;
                        if !value.is_finite() || (positive && value <= 0.0) || value < 0.0 {
                            return None;
                        }
                        Some(json!({ "t": (t_ms / 1000.0) as i64, value_key: value }))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    (
        downsample_points(parse_series("prices", "price", true), 200),
        downsample_points(parse_series("total_volumes", "volume", false), 200),
    )
}

/// Parse /ohlc CoinGecko: [[t_ms, open, high, low, close], ...].
pub(crate) fn parse_ohlc(response: &Value) -> Vec<Value> {
    response
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let row = entry.as_array()?;
                    if row.len() < 5 {
                        return None;
                    }
                    let t_ms = row[0].as_f64()?;
                    let open = row[1].as_f64()?;
                    let high = row[2].as_f64()?;
                    let low = row[3].as_f64()?;
                    let close = row[4].as_f64()?;
                    if ![open, high, low, close]
                        .iter()
                        .all(|v| v.is_finite() && *v > 0.0)
                    {
                        return None;
                    }
                    Some(json!({
                        "t": (t_ms / 1000.0) as i64,
                        "open": open,
                        "high": high,
                        "low": low,
                        "close": close,
                    }))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Gabung hasil market_chart + ohlc. Salah satu gagal tidak
/// menggagalkan semuanya selama data lain ada; semua gagal/kosong =
/// error jujur. Mengembalikan (response, lengkap?).
pub(crate) fn combine_price_history(
    symbol: &str,
    days: u64,
    market: WalletResult<Value>,
    ohlc: WalletResult<Value>,
) -> WalletResult<(Value, bool)> {
    let (points, volumes, market_error) = match &market {
        Ok(response) => {
            let (points, volumes) = parse_market_chart(response);
            (points, volumes, None)
        }
        Err(e) => (Vec::new(), Vec::new(), Some(e.to_string())),
    };
    let (candles, ohlc_error) = match &ohlc {
        Ok(response) => (parse_ohlc(response), None),
        Err(e) => (Vec::new(), Some(e.to_string())),
    };
    let has_market = !points.is_empty() || !volumes.is_empty();
    let has_candles = !candles.is_empty();
    if !has_market && !has_candles {
        return Err(WalletError::Network(format!(
            "Riwayat harga {symbol} tidak tersedia dari CoinGecko. \
             market_chart: {}. ohlc: {}.",
            market_error.unwrap_or_else(|| "data kosong".into()),
            ohlc_error.unwrap_or_else(|| "data kosong".into())
        )));
    }
    let complete = has_market && has_candles;
    Ok((
        json!({
            "symbol": symbol,
            "days": days,
            "points": points,
            "candles": candles,
            "volumes": volumes,
            "source": "CoinGecko",
        }),
        complete,
    ))
}

pub fn price_history(app: &App, payload: &Value) -> WalletResult<Value> {
    let symbol = require_str(payload, "symbol")?.trim().to_uppercase();
    let coin_id = coingecko_id(&symbol).ok_or_else(|| {
        WalletError::InvalidInput(format!("simbol '{symbol}' tidak didukung untuk riwayat harga"))
    })?;
    let days = payload
        .get("days")
        .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)))
        .unwrap_or(7);
    if days == 0 || days > 365 {
        return Err(WalletError::InvalidInput("days harus 1-365".into()));
    }
    // Cache per symbol+days di settings agar tidak kena rate-limit
    // CoinGecko: lengkap 10 menit, parsial (satu sumber gagal) 2 menit.
    // Cache format lama (tanpa candles/volumes) dianggap miss.
    let cache_key = format!("price_history_{symbol}_{days}");
    if let Ok(Some(cached)) = app.storage.get_setting(&cache_key) {
        if let Ok(parsed) = serde_json::from_str::<Value>(&cached) {
            let fetched_at = parsed.get("fetched_at").and_then(|v| v.as_u64()).unwrap_or(0);
            let complete = parsed.get("complete").and_then(|v| v.as_bool()).unwrap_or(false);
            let ttl = if complete { 600 } else { 120 };
            if net::now_unix().saturating_sub(fetched_at) < ttl {
                if let Some(response) = parsed.get("response") {
                    if response.get("candles").is_some() && response.get("volumes").is_some() {
                        return Ok(response.clone());
                    }
                }
            }
        }
    }
    let market_url = format!(
        "https://api.coingecko.com/api/v3/coins/{coin_id}/market_chart?vs_currency=usd&days={days}"
    );
    let ohlc_url = format!(
        "https://api.coingecko.com/api/v3/coins/{coin_id}/ohlc?vs_currency=usd&days={}",
        coingecko_ohlc_days(days)
    );
    // Sekuensial + retry 429/5xx di net; satu gagal tidak membatalkan lain.
    let market = net::get_json_with_headers(&market_url, &[]);
    let ohlc = net::get_json_with_headers(&ohlc_url, &[]);
    let (response, complete) = combine_price_history(&symbol, days, market, ohlc)?;
    let cache_value = json!({
        "fetched_at": net::now_unix(),
        "complete": complete,
        "response": response,
    });
    let _ = app.storage.set_setting(&cache_key, &cache_value.to_string());
    Ok(response)
}

pub fn portfolio_history(app: &App) -> WalletResult<Value> {
    let wallet_id = app.session_wallet_id()?;
    let points: Vec<Value> = app
        .storage
        .list_snapshots(wallet_id)?
        .into_iter()
        .map(|s| json!({ "t": s.t, "total_usd": s.total_usd }))
        .collect();
    Ok(json!({ "points": points }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TEST_MNEMONIC: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    fn unlocked_app() -> App {
        let app = App::in_memory();
        app.handle_command(&json!({
            "cmd": "import_wallet", "mnemonic": TEST_MNEMONIC, "password": "password-uji-123",
        }))
        .unwrap();
        app
    }

    #[test]
    fn contact_crud_and_poisoning_check() {
        let app = unlocked_app();
        let added = app
            .handle_command(&json!({
                "cmd": "add_contact",
                "name": "Budi",
                "address": "0x9858EfFD232B4033E47d90003D41EC34EcaEda94",
                "network": "bnb",
                "note": "teman",
            }))
            .unwrap();
        let contact_id = added["contact"]["id"].as_i64().unwrap();
        assert_eq!(added["contact"]["network"], "bnb");
        let listed = app.handle_command(&json!({"cmd": "list_contacts"})).unwrap();
        assert_eq!(listed["contacts"].as_array().unwrap().len(), 1);

        // Alamat persis kontak: known, tanpa peringatan.
        let exact = app
            .handle_command(&json!({
                "cmd": "check_recipient",
                "address": "0x9858effd232b4033e47d90003d41ec34ecaeda94",
                "network": "BSC",
            }))
            .unwrap();
        assert_eq!(exact["valid"], true);
        assert_eq!(exact["known_contact"], "Budi");
        assert!(exact["poisoning_warning"].is_null());

        // Alamat mirip awal+akhir tapi beda tengah: poisoning.
        let poisoned = app
            .handle_command(&json!({
                "cmd": "check_recipient",
                "address": "0x9858ef0000000000000000000000000000aeda94",
                "network": "bnb",
            }))
            .unwrap();
        assert_eq!(poisoned["valid"], true);
        assert_eq!(poisoned["similar_contact"], "Budi");
        assert!(poisoned["poisoning_warning"]
            .as_str()
            .unwrap()
            .contains("poisoning"));
        assert!(poisoned["known_contact"].is_null());

        // Jaringan beda: kontak bnb tidak memicu peringatan di ethereum.
        let other_network = app
            .handle_command(&json!({
                "cmd": "check_recipient",
                "address": "0x9858ef0000000000000000000000000000aeda94",
                "network": "ethereum",
            }))
            .unwrap();
        assert!(other_network["poisoning_warning"].is_null());

        // Alamat tidak valid.
        let invalid = app
            .handle_command(&json!({
                "cmd": "check_recipient", "address": "0x1234", "network": "bnb",
            }))
            .unwrap();
        assert_eq!(invalid["valid"], false);

        // Update + delete.
        let updated = app
            .handle_command(&json!({
                "cmd": "update_contact", "id": contact_id, "name": "Budi Baru",
                "address": "0x9858EfFD232B4033E47d90003D41EC34EcaEda94",
                "network": "bnb",
            }))
            .unwrap();
        assert_eq!(updated["contact"]["name"], "Budi Baru");
        app.handle_command(&json!({"cmd": "delete_contact", "id": contact_id}))
            .unwrap();
        let listed = app.handle_command(&json!({"cmd": "list_contacts"})).unwrap();
        assert_eq!(listed["contacts"].as_array().unwrap().len(), 0);
        // Kontak alamat rusak ditolak.
        assert!(app
            .handle_command(&json!({
                "cmd": "add_contact", "name": "X", "address": "ngawur", "network": "bnb",
            }))
            .is_err());
    }

    #[test]
    fn poisoning_similarity_rule() {
        let known = "0x9858EfFD232B4033E47d90003D41EC34EcaEda94";
        assert!(!looks_like_poisoning(known, known));
        assert!(looks_like_poisoning(
            "0x9858ef0000000000000000000000000000aeda94",
            known
        ));
        assert!(!looks_like_poisoning(
            "0x1111111111111111111111111111111111111111",
            known
        ));
    }

    #[test]
    fn approval_calldata_encoding() {
        // allowance(owner, spender) + approve(spender, 0) untuk revoke.
        let owner = abi::parse_address("0x9858EfFD232B4033E47d90003D41EC34EcaEda94").unwrap();
        let spender = abi::parse_address("0x10ED43C718714eb63d5aA57B78B54704E256024E").unwrap();
        let allowance = abi::allowance_data(&owner, &spender);
        assert_eq!(hex::encode(&allowance[..4]), "dd62ed3e");
        assert_eq!(allowance.len(), 4 + 64);
        assert_eq!(&allowance[16..36], &owner);
        assert_eq!(&allowance[48..68], &spender);
        let approve_zero = abi::approve_data(&spender, U256::ZERO);
        assert_eq!(hex::encode(&approve_zero[..4]), "095ea7b3");
        assert_eq!(&approve_zero[16..36], &spender);
        assert!(approve_zero[36..68].iter().all(|b| *b == 0), "approve(0) harus nol");
    }

    #[test]
    fn known_router_items_cover_usdt() {
        let app = unlocked_app();
        let items = known_router_items(&app);
        // USDT di bnb/ethereum/polygon ke router masing-masing.
        assert_eq!(items.len(), 3);
        assert!(items.iter().any(|i| {
            i.network_id == "bnb"
                && i.spender == "0x10ED43C718714eb63d5aA57B78B54704E256024E"
                && i.source == "router dikenal"
        }));
        assert!(items.iter().any(|i| i.network_id == "ethereum"));
        assert!(items.iter().any(|i| i.network_id == "polygon"));
    }

    #[test]
    fn portfolio_history_empty_then_snapshot() {
        let app = unlocked_app();
        let empty = app.handle_command(&json!({"cmd": "portfolio_history"})).unwrap();
        assert_eq!(empty["points"].as_array().unwrap().len(), 0);
        let wallet_id = app.session_wallet_id().unwrap();
        app.storage.record_snapshot(wallet_id, 1_700_000_000, 42.5).unwrap();
        let history = app.handle_command(&json!({"cmd": "portfolio_history"})).unwrap();
        assert_eq!(history["points"][0]["t"], 1_700_000_000);
        assert_eq!(history["points"][0]["total_usd"], 42.5);
    }

    #[test]
    fn price_history_rejects_unknown_symbol() {
        let app = unlocked_app();
        assert!(app
            .handle_command(&json!({"cmd": "price_history", "symbol": "DOGE", "days": 7}))
            .is_err());
        assert!(app
            .handle_command(&json!({"cmd": "price_history", "symbol": "BTC", "days": 0}))
            .is_err());
    }

    #[test]
    fn price_history_parse_and_partial_failure() {
        assert_eq!(coingecko_ohlc_days(1), 1);
        assert_eq!(coingecko_ohlc_days(7), 7);
        assert_eq!(coingecko_ohlc_days(30), 30);
        assert_eq!(coingecko_ohlc_days(3), 7);
        let market = json!({
            "prices": [[1700000000000i64, 100.0], [1700003600000i64, 101.5]],
            "total_volumes": [[1700000000000i64, 12345.0], [1700003600000i64, 23456.0]]
        });
        let ohlc = json!([[1700000000000i64, 99.0, 102.0, 98.0, 101.0]]);
        let (response, complete) =
            combine_price_history("BTC", 7, Ok(market.clone()), Ok(ohlc.clone())).unwrap();
        assert!(complete);
        assert_eq!(response["symbol"], "BTC");
        assert_eq!(response["days"], 7);
        assert_eq!(response["points"][0]["t"], 1700000000);
        assert_eq!(response["points"][1]["price"], 101.5);
        assert_eq!(response["volumes"][0]["volume"], 12345.0);
        assert_eq!(response["candles"][0]["open"], 99.0);
        assert_eq!(response["candles"][0]["close"], 101.0);

        // market_chart gagal, ohlc ada: tetap sukses parsial.
        let (response, complete) = combine_price_history(
            "BTC",
            1,
            Err(WalletError::Network("HTTP 429".into())),
            Ok(ohlc),
        )
        .unwrap();
        assert!(!complete);
        assert_eq!(response["candles"].as_array().unwrap().len(), 1);
        assert_eq!(response["points"].as_array().unwrap().len(), 0);

        // ohlc gagal, market ada: tetap sukses parsial.
        let (response, complete) = combine_price_history(
            "BTC",
            30,
            Ok(market),
            Err(WalletError::Network("HTTP 500".into())),
        )
        .unwrap();
        assert!(!complete);
        assert_eq!(response["points"].as_array().unwrap().len(), 2);
        assert_eq!(response["volumes"].as_array().unwrap().len(), 2);
        assert_eq!(response["candles"].as_array().unwrap().len(), 0);

        // Semua gagal: error jujur menyebut kedua sumber.
        let err = combine_price_history(
            "BTC",
            7,
            Err(WalletError::Network("HTTP 429".into())),
            Err(WalletError::Network("HTTP 500".into())),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("market_chart"), "{err}");
        assert!(err.contains("ohlc"), "{err}");
    }

    #[test]
    fn approval_invalid_checksum_record_marked_not_fatal() {
        let app = unlocked_app();
        let item = ApprovalItem {
            id: 99,
            network_id: "polygon".into(),
            token: "0xc2132D05D31c914a87C6611C10748AEb04B58e8F".into(),
            token_symbol: "USDT".into(),
            // Checksum rusak (kapital dibalik dari alamat valid).
            spender: "0xA5e0829cACed8fFdd4dE3C43696C57f7d7a678FF".into(),
            spender_label: "Spender tercatat".into(),
            source: "tercatat",
        };
        let value = approval_json(&app, &item);
        assert!(value["allowance_raw"].is_null());
        assert!(
            value["error"].as_str().unwrap().contains("tidak valid"),
            "{}",
            value["error"]
        );
    }
}
