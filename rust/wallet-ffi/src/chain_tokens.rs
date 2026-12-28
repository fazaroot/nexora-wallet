//! Token SPL (Solana) dan TRC-20 (TRON) v1.1.0.
//!
//! SPL: daftar dari RPC `getTokenAccountsByOwner` (program klasik +
//! Token-2022), transfer TransferChecked dengan pembuatan ATA
//! penerima (CreateIdempotent) dalam transaksi yang sama bila perlu.
//! TRC-20: daftar dari TronGrid + USDT selalu dicek on-chain;
//! kirim via triggerSmartContract, signing lokal atas txID.

use crate::net;
use crate::ops;
use crate::{require_str, App};
use serde_json::{json, Value};
use wallet_core::{format_units, parse_units, WalletError, WalletResult};

// ---------------------------------------------------------------- SPL

/// Registry mint dikenal (nama/simbol resmi publik). Mint di luar
/// daftar ditampilkan sebagai mint singkat, tidak dikarang.
fn known_spl_mint(mint: &str) -> Option<(&'static str, &'static str)> {
    match mint {
        "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v" => Some(("USDC", "USD Coin")),
        "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB" => Some(("USDT", "Tether USD")),
        "So11111111111111111111111111111111111111112" => Some(("wSOL", "Wrapped SOL")),
        "DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263" => Some(("BONK", "Bonk")),
        "JUPyiwrYJFskUPiHa7hkeR8VUtAeFoSYbKedZNsDvCN" => Some(("JUP", "Jupiter")),
        "HZ1JovNiVvGrGNiiYvEozEVgZ58xaU3RKwX8eACQBCt3" => Some(("PYTH", "Pyth Network")),
        "4k3Dyjzvzp8eMZWUXbBCjEvwSkkk59S5iCNLY3QrkX6R" => Some(("RAY", "Raydium")),
        _ => None,
    }
}

fn short_mint(mint: &str) -> String {
    if mint.len() > 10 {
        format!("{}…{}", &mint[..4], &mint[mint.len() - 4..])
    } else {
        mint.to_string()
    }
}

struct SplToken {
    mint: String,
    symbol: String,
    name: String,
    decimals: u8,
    balance_raw: String,
    token_account: String,
    program_id: String,
    error: Option<String>,
}

impl SplToken {
    fn to_json(&self) -> Value {
        json!({
            "mint": self.mint,
            "symbol": self.symbol,
            "name": self.name,
            "decimals": self.decimals,
            "balance_raw": self.balance_raw,
            "balance_display": format_units(&self.balance_raw, self.decimals),
            "token_account": self.token_account,
            "program_id": self.program_id,
            "error": self.error,
        })
    }
}

fn fetch_spl_tokens_for_program(
    app: &App,
    owner: &str,
    program_id: &str,
) -> WalletResult<Vec<SplToken>> {
    let rpc = app.rpc_urls("solana")?;
    let result = net::json_rpc_urls(
        &rpc,
        "getTokenAccountsByOwner",
        json!([
            owner,
            { "programId": program_id },
            { "encoding": "jsonParsed" }
        ]),
    )?;
    let accounts = result
        .get("value")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut tokens = Vec::new();
    for account in accounts {
        let token_account = account
            .get("pubkey")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let info = account
            .get("account")
            .and_then(|a| a.get("data"))
            .and_then(|d| d.get("parsed"))
            .and_then(|p| p.get("info"))
            .cloned()
            .unwrap_or(json!({}));
        let mint = info.get("mint").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if mint.is_empty() {
            continue;
        }
        let token_amount = info.get("tokenAmount").cloned().unwrap_or(json!({}));
        let balance_raw = token_amount
            .get("amount")
            .and_then(|v| v.as_str())
            .unwrap_or("0")
            .to_string();
        let decimals = token_amount
            .get("decimals")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u8;
        let (symbol, name) = match known_spl_mint(&mint) {
            Some((symbol, name)) => (symbol.to_string(), name.to_string()),
            None => (short_mint(&mint), "Token SPL".to_string()),
        };
        tokens.push(SplToken {
            mint,
            symbol,
            name,
            decimals,
            balance_raw,
            token_account,
            program_id: program_id.to_string(),
            error: None,
        });
    }
    Ok(tokens)
}

fn fetch_all_spl_tokens(app: &App, owner: &str) -> WalletResult<Vec<SplToken>> {
    let classic = fetch_spl_tokens_for_program(app, owner, wallet_solana::TOKEN_PROGRAM_ID);
    let token2022 =
        fetch_spl_tokens_for_program(app, owner, wallet_solana::TOKEN_2022_PROGRAM_ID);
    match (classic, token2022) {
        (Ok(mut a), Ok(b)) => {
            a.extend(b);
            Ok(a)
        }
        (Ok(a), Err(_)) => Ok(a),
        (Err(_), Ok(b)) => Ok(b),
        (Err(e), Err(_)) => Err(e),
    }
}

pub fn spl_tokens(app: &App) -> WalletResult<Value> {
    let seed = app.session_seed()?;
    let owner = wallet_solana::address_from_seed(&seed)?;
    let mut tokens = fetch_all_spl_tokens(app, &owner)?;
    // Saldo bukan-nol dulu; batasi 200 agar payload wajar.
    tokens.sort_by(|a, b| {
        let a_zero = a.balance_raw == "0";
        let b_zero = b.balance_raw == "0";
        a_zero.cmp(&b_zero).then(a.symbol.cmp(&b.symbol))
    });
    tokens.truncate(200);
    Ok(json!({
        "tokens": tokens.iter().map(|t| t.to_json()).collect::<Vec<_>>(),
    }))
}

struct SplSendParams {
    token: SplToken,
    to: String,
    amount_raw: u64,
    amount_display: String,
    needs_ata: bool,
    ata_rent_lamports: u64,
    sol_balance_lamports: u64,
}

fn spl_send_params(app: &App, payload: &Value) -> WalletResult<SplSendParams> {
    let seed = app.session_seed()?;
    let owner = wallet_solana::address_from_seed(&seed)?;
    let mint = require_str(payload, "mint")?.trim().to_string();
    wallet_solana::validate_solana_address(&mint)?;
    let to = wallet_solana::validate_solana_address(require_str(payload, "to")?)?;
    let amount = require_str(payload, "amount")?.trim().to_string();
    let token = fetch_all_spl_tokens(app, &owner)?
        .into_iter()
        .find(|t| t.mint == mint)
        .ok_or_else(|| {
            WalletError::InvalidInput(format!(
                "token SPL dengan mint {mint} tidak ditemukan di wallet ini"
            ))
        })?;
    let amount_raw_text = parse_units(&amount, token.decimals)?;
    let amount_raw: u64 = amount_raw_text
        .parse()
        .map_err(|_| WalletError::InvalidInput("jumlah token terlalu besar".into()))?;
    if amount_raw == 0 {
        return Err(WalletError::InvalidInput("jumlah harus lebih dari 0".into()));
    }
    let balance_raw: u64 = token.balance_raw.parse().unwrap_or(0);
    if balance_raw < amount_raw {
        return Err(WalletError::InvalidInput(format!(
            "saldo {} tidak cukup: punya {}",
            token.symbol,
            format_units(&token.balance_raw, token.decimals)
        )));
    }
    // ATA penerima sudah ada?
    let destination_ata =
        wallet_solana::associated_token_address(&to, &mint, &token.program_id)?;
    let rpc = app.rpc_urls("solana")?;
    let account_info = net::json_rpc_urls(
        &rpc,
        "getAccountInfo",
        json!([destination_ata, { "encoding": "base64" }]),
    )?;
    let needs_ata = account_info.get("value").map(|v| v.is_null()).unwrap_or(true);
    let ata_rent_lamports = if needs_ata {
        net::json_rpc_urls(&rpc, "getMinimumBalanceForRentExemption", json!([165]))
            .ok()
            .and_then(|v| v.as_u64())
            .unwrap_or(wallet_solana::ATA_RENT_LAMPORTS_FALLBACK)
    } else {
        0
    };
    let sol_balance_lamports: u64 = ops::fetch_native_balance(app, "solana", &owner)?
        .parse()
        .unwrap_or(0);
    Ok(SplSendParams {
        amount_display: format!(
            "{} {}",
            format_units(&amount_raw_text, token.decimals),
            token.symbol
        ),
        token,
        to,
        amount_raw,
        needs_ata,
        ata_rent_lamports,
        sol_balance_lamports,
    })
}

pub fn spl_send_preview(app: &App, payload: &Value) -> WalletResult<Value> {
    let params = spl_send_params(app, payload)?;
    let fee_lamports = 5000u64;
    let total_sol_needed = fee_lamports + params.ata_rent_lamports;
    let mut warnings = vec![
        "Ini jaringan MAINNET Solana: transaksi nyata dan tidak bisa dibatalkan.".to_string(),
    ];
    if params.needs_ata {
        warnings.push(format!(
            "Penerima belum punya token account untuk token ini; akan dibuat dalam transaksi yang sama dengan rent {} SOL (dibayar pengirim, tidak kembali).",
            format_units(&params.ata_rent_lamports.to_string(), 9)
        ));
    }
    if params.sol_balance_lamports < total_sol_needed {
        return Err(WalletError::InvalidInput(format!(
            "saldo SOL untuk fee{} tidak cukup: punya {} SOL, butuh {} SOL",
            if params.needs_ata { " + rent ATA" } else { "" },
            format_units(&params.sol_balance_lamports.to_string(), 9),
            format_units(&total_sol_needed.to_string(), 9),
        )));
    }
    Ok(json!({
        "mint": params.token.mint,
        "symbol": params.token.symbol,
        "to": params.to,
        "amount_display": params.amount_display,
        "fee_display": format!("{} SOL", format_units(&fee_lamports.to_string(), 9)),
        "needs_ata": params.needs_ata,
        "ata_rent_display": if params.needs_ata {
            json!(format!("{} SOL", format_units(&params.ata_rent_lamports.to_string(), 9)))
        } else {
            Value::Null
        },
        "warnings": warnings,
    }))
}

pub fn spl_send_execute(app: &App, payload: &Value) -> WalletResult<Value> {
    let password = require_str(payload, "password")?;
    let seed = app.seed_from_password(password)?;
    let params = spl_send_params(app, payload)?;
    let rpc = app.rpc_urls("solana")?;
    let blockhash_result = net::json_rpc_urls(
        &rpc,
        "getLatestBlockhash",
        json!([{ "commitment": "finalized" }]),
    )?;
    let blockhash = blockhash_result
        .get("value")
        .and_then(|v| v.get("blockhash"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| WalletError::InvalidInput("RPC tanpa blockhash".into()))?;
    let tx = wallet_solana::build_spl_transfer_tx(
        &seed,
        &params.token.mint,
        &params.token.program_id,
        &params.token.token_account,
        &params.to,
        params.amount_raw,
        params.token.decimals,
        params.needs_ata,
        blockhash,
    )?;
    let result = net::json_rpc_urls(
        &rpc,
        "sendTransaction",
        json!([net::base64_encode(&tx), { "encoding": "base64" }]),
    )?;
    let signature = result
        .as_str()
        .ok_or_else(|| WalletError::InvalidInput("sendTransaction tanpa signature".into()))?
        .to_string();
    app.record_transaction(
        "solana",
        &signature,
        "out",
        params.amount_display.clone(),
        format!(
            "{} SOL{}",
            format_units("5000", 9),
            if params.needs_ata { " + rent ATA" } else { "" }
        ),
    )?;
    Ok(json!({
        "tx_hash": signature,
        "explorer_url": ops::explorer_tx_url("solana", &signature),
        "status": "pending",
    }))
}

// ---------------------------------------------------------------- TRC-20

struct Trc20Token {
    contract: String,
    symbol: String,
    name: String,
    decimals: u8,
    balance_raw: String,
    error: Option<String>,
}

impl Trc20Token {
    fn to_json(&self) -> Value {
        json!({
            "contract": self.contract,
            "symbol": self.symbol,
            "name": self.name,
            "decimals": self.decimals,
            "balance_raw": self.balance_raw,
            "balance_display": format_units(&self.balance_raw, self.decimals),
            "error": self.error,
        })
    }
}

/// Panggilan constant contract TronGrid; kembalikan word hasil pertama.
fn tron_constant_call(
    app: &App,
    owner: &str,
    contract: &str,
    function_selector: &str,
    parameter_hex: &str,
) -> WalletResult<Vec<u8>> {
    let bases = app.rpc_urls("tron")?;
    let response = net::post_json_path_urls(
        &bases,
        "/wallet/triggerconstantcontract",
        &json!({
            "owner_address": owner,
            "contract_address": contract,
            "function_selector": function_selector,
            "parameter": parameter_hex,
            "visible": true,
        }),
    )?;
    if let Some(error) = response
        .get("result")
        .and_then(|r| r.get("message"))
        .and_then(|m| m.as_str())
    {
        // Pesan TronGrid kadang hex; sanitasi sebelum tampil.
        return Err(WalletError::Network(format!(
            "TronGrid menolak panggilan contract: {}",
            wallet_core::sanitize_external_error(error)
        )));
    }
    let result_hex = response
        .get("constant_result")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|v| v.as_str())
        .ok_or_else(|| WalletError::Network("TronGrid tanpa constant_result".into()))?;
    hex::decode(result_hex)
        .map_err(|_| WalletError::Network("constant_result TronGrid bukan hex".into()))
}

fn tron_token_metadata(
    app: &App,
    owner: &str,
    contract: &str,
) -> WalletResult<(String, String, u8)> {
    if contract == wallet_tron::USDT_TRC20_CONTRACT {
        return Ok((
            "USDT".to_string(),
            "Tether USD (TRC-20)".to_string(),
            wallet_tron::USDT_TRC20_DECIMALS,
        ));
    }
    let symbol_bytes = tron_constant_call(app, owner, contract, "symbol()", "")?;
    let symbol = wallet_evm::abi::decode_string(&symbol_bytes)
        .map_err(|_| WalletError::InvalidInput("contract tidak menjawab symbol()".into()))?;
    let name = tron_constant_call(app, owner, contract, "name()", "")
        .and_then(|bytes| wallet_evm::abi::decode_string(&bytes))
        .unwrap_or_else(|_| symbol.clone());
    let decimals_bytes = tron_constant_call(app, owner, contract, "decimals()", "")?;
    if decimals_bytes.len() < 32 {
        return Err(WalletError::InvalidInput("decimals() contract tidak valid".into()));
    }
    let decimals = decimals_bytes[31];
    if decimals > 36 {
        return Err(WalletError::InvalidInput("decimals token tidak wajar".into()));
    }
    Ok((symbol, name, decimals))
}

fn tron_token_balance(app: &App, owner: &str, contract: &str) -> WalletResult<String> {
    let parameter = wallet_tron::balance_of_parameter_hex(owner)?;
    let word = tron_constant_call(app, owner, contract, "balanceOf(address)", &parameter)?;
    if word.len() < 32 {
        return Err(WalletError::Network("balanceOf TRC-20 tidak valid".into()));
    }
    wallet_tron::u256_word_to_decimal(&word[..32])
}

pub fn trc20_tokens(app: &App) -> WalletResult<Value> {
    let seed = app.session_seed()?;
    let owner = wallet_tron::address_from_seed(&seed)?;
    let bases = app.rpc_urls("tron")?;
    // Daftar token dari akun TronGrid (bisa kosong untuk akun baru).
    let mut balances: Vec<(String, String)> = Vec::new();
    if let Ok(info) = net::get_json_path_urls(&bases, &format!("/v1/accounts/{owner}")) {
        if let Some(account) = info
            .get("data")
            .and_then(|d| d.as_array())
            .and_then(|arr| arr.first())
        {
            if let Some(trc20) = account.get("trc20").and_then(|v| v.as_array()) {
                for entry in trc20 {
                    if let Some(map) = entry.as_object() {
                        for (contract, balance) in map {
                            let balance_text = balance
                                .as_str()
                                .map(|s| s.to_string())
                                .or_else(|| balance.as_u64().map(|n| n.to_string()))
                                .unwrap_or_else(|| "0".to_string());
                            balances.push((contract.clone(), balance_text));
                        }
                    }
                }
            }
        }
    }
    // USDT TRC-20 selalu dicek on-chain, walau belum ada di daftar akun.
    if !balances
        .iter()
        .any(|(contract, _)| contract == wallet_tron::USDT_TRC20_CONTRACT)
    {
        match tron_token_balance(app, &owner, wallet_tron::USDT_TRC20_CONTRACT) {
            Ok(balance) => balances.push((wallet_tron::USDT_TRC20_CONTRACT.to_string(), balance)),
            Err(e) => {
                return Ok(json!({
                    "tokens": [{
                        "contract": wallet_tron::USDT_TRC20_CONTRACT,
                        "symbol": "USDT",
                        "name": "Tether USD (TRC-20)",
                        "decimals": wallet_tron::USDT_TRC20_DECIMALS,
                        "balance_raw": "0",
                        "balance_display": "0",
                        "error": e.to_string(),
                    }],
                }));
            }
        }
    }
    let mut tokens = Vec::new();
    for (contract, balance_raw) in balances {
        match tron_token_metadata(app, &owner, &contract) {
            Ok((symbol, name, decimals)) => tokens.push(Trc20Token {
                contract,
                symbol,
                name,
                decimals,
                balance_raw,
                error: None,
            }),
            Err(e) => tokens.push(Trc20Token {
                symbol: short_mint(&contract),
                name: "Token TRC-20".to_string(),
                contract,
                decimals: 0,
                balance_raw,
                error: Some(format!(
                    "metadata token tidak terbaca: {e}. Saldo ditampilkan dalam satuan raw."
                )),
            }),
        }
    }
    // USDT dulu, lalu saldo bukan-nol.
    tokens.sort_by(|a, b| {
        let a_usdt = a.contract == wallet_tron::USDT_TRC20_CONTRACT;
        let b_usdt = b.contract == wallet_tron::USDT_TRC20_CONTRACT;
        b_usdt
            .cmp(&a_usdt)
            .then((a.balance_raw == "0").cmp(&(b.balance_raw == "0")))
    });
    Ok(json!({
        "tokens": tokens.iter().map(|t| t.to_json()).collect::<Vec<_>>(),
    }))
}

struct Trc20SendParams {
    contract: String,
    symbol: String,
    decimals: u8,
    to: String,
    amount_raw: String,
    amount_display: String,
    parameter_hex: String,
    estimated_energy: Option<u64>,
    estimated_fee_sun: u64,
    trx_balance_sun: u64,
    warnings: Vec<String>,
}

/// Harga energy/bandwidth + resource akun untuk estimasi fee TRON.
fn tron_fee_estimate(
    app: &App,
    owner: &str,
    contract: &str,
    parameter_hex: &str,
) -> (Option<u64>, u64, Vec<String>) {
    let mut warnings = Vec::new();
    let bases = match app.rpc_urls("tron") {
        Ok(bases) => bases,
        Err(_) => return (None, 0, warnings),
    };
    // Estimasi energy via triggerconstantcontract transfer.
    let mut estimated_energy: Option<u64> = None;
    if let Ok(response) = net::post_json_path_urls(
        &bases,
        "/wallet/triggerconstantcontract",
        &json!({
            "owner_address": owner,
            "contract_address": contract,
            "function_selector": "transfer(address,uint256)",
            "parameter": parameter_hex,
            "visible": true,
        }),
    ) {
        estimated_energy = response.get("energy_used").and_then(|v| v.as_u64());
    }
    // Harga chain: getEnergyFee (sun/energy), getTransactionFee (sun/bandwidth).
    let mut energy_price_sun: u64 = 420;
    let mut bandwidth_price_sun: u64 = 1000;
    if let Ok(params) = net::get_json_path_urls(&bases, "/wallet/getchainparameters") {
        if let Some(list) = params.get("chainParameter").and_then(|v| v.as_array()) {
            for entry in list {
                let key = entry.get("key").and_then(|v| v.as_str()).unwrap_or("");
                let value = entry.get("value").and_then(|v| v.as_u64()).unwrap_or(0);
                match key {
                    "getEnergyFee" if value > 0 => energy_price_sun = value,
                    "getTransactionFee" if value > 0 => bandwidth_price_sun = value,
                    _ => {}
                }
            }
        }
    }
    // Resource akun: energy/bandwidth gratis yang tersedia.
    let (mut energy_available, mut bandwidth_available) = (0u64, 0u64);
    if let Ok(resource) = net::post_json_path_urls(
        &bases,
        "/wallet/getaccountresource",
        &json!({ "address": owner, "visible": true }),
    ) {
        let get = |key: &str| resource.get(key).and_then(|v| v.as_u64()).unwrap_or(0);
        energy_available = get("EnergyLimit").saturating_sub(get("EnergyUsed"));
        bandwidth_available = get("freeNetLimit")
            .saturating_sub(get("freeNetUsed"))
            + get("NetLimit").saturating_sub(get("NetUsed"));
    }
    // Bandwidth transaksi TRC-20 umumnya ~350.
    let bandwidth_needed = 350u64;
    let energy_needed = estimated_energy.unwrap_or(65_000);
    if estimated_energy.is_none() {
        warnings.push(
            "Estimasi energy dari TronGrid tidak tersedia; fee memakai perkiraan umum transfer TRC-20."
                .to_string(),
        );
    }
    let energy_shortfall = energy_needed.saturating_sub(energy_available);
    let bandwidth_shortfall = bandwidth_needed.saturating_sub(bandwidth_available);
    let fee_sun = energy_shortfall * energy_price_sun
        + bandwidth_shortfall * bandwidth_price_sun;
    if energy_available == 0 && bandwidth_available == 0 {
        warnings.push(
            "Akun tidak punya energy/bandwidth gratis (belum stake TRX); fee dibakar dari saldo TRX."
                .to_string(),
        );
    }
    (estimated_energy, fee_sun, warnings)
}

fn trc20_send_params(app: &App, payload: &Value) -> WalletResult<Trc20SendParams> {
    let seed = app.session_seed()?;
    let owner = wallet_tron::address_from_seed(&seed)?;
    let contract = wallet_tron::validate_tron_address(require_str(payload, "contract")?)?;
    let to = wallet_tron::validate_tron_address(require_str(payload, "to")?)?;
    let amount = require_str(payload, "amount")?.trim().to_string();
    let (symbol, _name, decimals) = tron_token_metadata(app, &owner, &contract)?;
    let amount_raw = parse_units(&amount, decimals)?;
    if amount_raw == "0" {
        return Err(WalletError::InvalidInput("jumlah harus lebih dari 0".into()));
    }
    let balance_raw = tron_token_balance(app, &owner, &contract)?;
    // Bandingkan sebagai integer desimal (panjang lalu leksikografis).
    let balance_cmp = balance_raw
        .trim_start_matches('0')
        .len()
        .cmp(&amount_raw.trim_start_matches('0').len())
        .then_with(|| {
            balance_raw
                .trim_start_matches('0')
                .cmp(amount_raw.trim_start_matches('0'))
        });
    if balance_cmp == std::cmp::Ordering::Less {
        return Err(WalletError::InvalidInput(format!(
            "saldo {symbol} tidak cukup: punya {}",
            format_units(&balance_raw, decimals)
        )));
    }
    let parameter_hex = wallet_tron::transfer_parameter_hex(&to, &amount_raw)?;
    let (estimated_energy, estimated_fee_sun, mut warnings) =
        tron_fee_estimate(app, &owner, &contract, &parameter_hex);
    let trx_balance_sun: u64 = ops::fetch_native_balance(app, "tron", &owner)?
        .parse()
        .unwrap_or(0);
    warnings.insert(
        0,
        "Ini jaringan MAINNET TRON: transaksi nyata dan tidak bisa dibatalkan.".to_string(),
    );
    if trx_balance_sun < estimated_fee_sun {
        warnings.push(format!(
            "PERINGATAN: saldo TRX {} mungkin tidak cukup untuk fee estimasi {} TRX; transaksi bisa gagal. Isi TRX dulu.",
            format_units(&trx_balance_sun.to_string(), 6),
            format_units(&estimated_fee_sun.to_string(), 6),
        ));
    }
    Ok(Trc20SendParams {
        amount_display: format!("{} {}", format_units(&amount_raw, decimals), symbol),
        contract,
        symbol,
        decimals,
        to,
        amount_raw,
        parameter_hex,
        estimated_energy,
        estimated_fee_sun,
        trx_balance_sun,
        warnings,
    })
}

pub fn trc20_send_preview(app: &App, payload: &Value) -> WalletResult<Value> {
    let params = trc20_send_params(app, payload)?;
    let _ = params.decimals;
    let _ = params.amount_raw;
    Ok(json!({
        "contract": params.contract,
        "symbol": params.symbol,
        "to": params.to,
        "amount_display": params.amount_display,
        "fee_display": format!(
            "estimasi {} TRX (energy/bandwidth; saldo TRX {} TRX)",
            format_units(&params.estimated_fee_sun.to_string(), 6),
            format_units(&params.trx_balance_sun.to_string(), 6),
        ),
        "estimated_energy": params.estimated_energy,
        "warnings": params.warnings,
    }))
}

pub fn trc20_send_execute(app: &App, payload: &Value) -> WalletResult<Value> {
    let password = require_str(payload, "password")?;
    let seed = app.seed_from_password(password)?;
    let params = trc20_send_params(app, payload)?;
    let owner = wallet_tron::address_from_seed(&seed)?;
    // fee_limit: 2x estimasi, minimal 10 TRX, maksimal 200 TRX.
    let fee_limit = (params.estimated_fee_sun.saturating_mul(2))
        .clamp(10_000_000, 200_000_000);
    let bases = app.rpc_urls("tron")?;
    let created = net::post_json_path_urls(
        &bases,
        "/wallet/triggersmartcontract",
        &json!({
            "owner_address": owner,
            "contract_address": params.contract,
            "function_selector": "transfer(address,uint256)",
            "parameter": params.parameter_hex,
            "fee_limit": fee_limit,
            "call_value": 0,
            "visible": true,
        }),
    )?;
    let result_ok = created
        .get("result")
        .and_then(|r| r.get("result"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !result_ok {
        let message = created
            .get("result")
            .and_then(|r| r.get("message"))
            .and_then(|m| m.as_str())
            .unwrap_or("triggerSmartContract ditolak");
        return Err(WalletError::Network(format!(
            "TronGrid menolak membuat transaksi TRC-20: {}",
            wallet_core::sanitize_external_error(message)
        )));
    }
    let transaction = created
        .get("transaction")
        .cloned()
        .ok_or_else(|| WalletError::Network("TronGrid tanpa transaction".into()))?;
    let tx_id = transaction
        .get("txID")
        .and_then(|v| v.as_str())
        .ok_or_else(|| WalletError::Network("TronGrid tanpa txID".into()))?
        .to_string();
    // Signing lokal secp256k1 atas hash txID, sama seperti transfer TRX.
    let signature = wallet_tron::sign_tx_id(&seed, &tx_id)?;
    let mut signed = transaction;
    signed["signature"] = json!([signature]);
    let broadcast =
        net::post_json_path_urls(&bases, "/wallet/broadcasttransaction", &signed)?;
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
            "Broadcast TRC-20 ditolak: {}",
            wallet_core::sanitize_external_error(message)
        )));
    }
    app.record_transaction(
        "tron",
        &tx_id,
        "out",
        params.amount_display.clone(),
        format!(
            "estimasi {} TRX (bandwidth/energy)",
            format_units(&params.estimated_fee_sun.to_string(), 6)
        ),
    )?;
    Ok(json!({
        "tx_hash": tx_id,
        "explorer_url": ops::explorer_tx_url("tron", &tx_id),
        "status": "pending",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_spl_registry_and_fallback() {
        assert_eq!(
            known_spl_mint("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"),
            Some(("USDC", "USD Coin"))
        );
        assert_eq!(known_spl_mint("MintTidakDikenal1111111111111111111111111"), None);
        assert_eq!(short_mint("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"), "EPjF…Dt1v");
    }
}
