//! Backup terenkripsi (.nexorabackup) dan signing WalletConnect.
//!
//! Backup: payload JSON berisi vault terenkripsi tiap wallet + nama,
//! custom token, kontak, approval tercatat, dan setting non-secret;
//! seluruh payload dienkripsi lagi dengan password backup
//! (Argon2id + AES-256-GCM via wallet-crypto). TIDAK ada mnemonic,
//! private key, password, atau hash token MCP di dalamnya.
//!
//! WalletConnect: personal_sign (EIP-191), sign_typed_data
//! (EIP-712 v4), send_transaction EVM. Semua wajib password re-auth
//! wallet sesi; signing lokal.

use crate::net;
use crate::ops;
use crate::{require_str, validate_wallet_name, App};
use serde_json::{json, Value};
use std::collections::HashMap;
use wallet_core::{WalletError, WalletResult};
use wallet_evm::U256;

const BACKUP_FORMAT: &str = "nexora-wallet-backup";
const BACKUP_VERSION: u64 = 1;
/// Setting non-secret yang ikut backup.
const BACKUP_SETTING_KEYS: &[&str] = &[
    "relay_url",
    "auto_lock_minutes",
    "testnets_enabled",
    "notifications_enabled",
    "background_service_enabled",
    "wc_project_id",
];

// ------------------------------------------------------------ backup

fn backup_payload(app: &App) -> WalletResult<Value> {
    let wallet_blobs = app.storage.all_wallet_blobs()?;
    if wallet_blobs.is_empty() {
        return Err(WalletError::VaultNotFound);
    }
    let index_of: HashMap<i64, usize> = wallet_blobs
        .iter()
        .enumerate()
        .map(|(index, (wallet, _))| (wallet.id, index))
        .collect();
    let wallets: Vec<Value> = wallet_blobs
        .iter()
        .map(|(wallet, blob)| {
            json!({
                "name": wallet.name,
                "created_at": wallet.created_at,
                "blob_base64": net::base64_encode(blob),
            })
        })
        .collect();
    let custom_tokens: Vec<Value> = app
        .storage
        .all_custom_tokens()?
        .into_iter()
        .filter_map(|(wallet_id, token)| {
            Some(json!({
                "wallet_index": index_of.get(&wallet_id)?,
                "network": token.network,
                "contract_address": token.contract_address,
                "symbol": token.symbol,
                "decimals": token.decimals,
                "favorite": token.favorite,
                "verified": token.verified,
                "metadata_status": token.metadata_status,
            }))
        })
        .collect();
    let contacts: Vec<Value> = app
        .storage
        .all_contacts()?
        .into_iter()
        .filter_map(|contact| {
            Some(json!({
                "wallet_index": index_of.get(&contact.wallet_id)?,
                "name": contact.name,
                "address": contact.address,
                "network": contact.network,
                "note": contact.note,
                "created_at": contact.created_at,
            }))
        })
        .collect();
    let approvals: Vec<Value> = app
        .storage
        .all_recorded_approvals()?
        .into_iter()
        .filter_map(|approval| {
            Some(json!({
                "wallet_index": index_of.get(&approval.wallet_id)?,
                "network_id": approval.network_id,
                "token": approval.token,
                "token_symbol": approval.token_symbol,
                "spender": approval.spender,
                "spender_label": approval.spender_label,
                "created_at": approval.created_at,
            }))
        })
        .collect();
    let mut settings = serde_json::Map::new();
    for (key, value) in app.storage.all_settings()? {
        if BACKUP_SETTING_KEYS.contains(&key.as_str()) || key.starts_with("rpc_") {
            settings.insert(key, Value::String(value));
        }
    }
    Ok(json!({
        "format": BACKUP_FORMAT,
        "version": BACKUP_VERSION,
        "created_at": net::now_iso(),
        "wallets": wallets,
        "custom_tokens": custom_tokens,
        "contacts": contacts,
        "approvals": approvals,
        "settings": settings,
    }))
}

pub fn backup_export(app: &App, payload: &Value) -> WalletResult<Value> {
    app.session_seed()?; // wajib unlocked
    let password = require_str(payload, "password")?;
    wallet_core::validate_password(password)?;
    let payload_json = backup_payload(app)?;
    let plaintext = serde_json::to_vec(&payload_json)
        .map_err(|e| WalletError::Crypto(format!("serialisasi backup: {e}")))?;
    let encrypted = wallet_crypto::encrypt_blob(&plaintext, password)?;
    let iso = net::now_iso();
    let stamp = iso.replace(['-', ':'], "").replace('T', "-").trim_end_matches('Z').to_string();
    Ok(json!({
        "filename": format!("nexora-wallet-backup-{stamp}.nexorabackup"),
        "content_base64": net::base64_encode(&encrypted),
    }))
}

/// Dekripsi + validasi payload backup. Password salah -> error jelas.
/// Tidak mengubah state apa pun.
fn decrypt_backup_payload(payload: &Value) -> WalletResult<Value> {
    let content = require_str(payload, "content_base64")?;
    let password = require_str(payload, "password")?;
    let encrypted = net::base64_decode(content).map_err(|_| {
        WalletError::InvalidInput("file backup bukan base64 valid".into())
    })?;
    let plaintext = wallet_crypto::decrypt_blob(&encrypted, password).map_err(|e| match e {
        WalletError::WrongPassword => WalletError::WrongPassword,
        other => WalletError::InvalidInput(format!(
            "file backup tidak dapat dibuka: {other}"
        )),
    })?;
    let parsed: Value = serde_json::from_slice(&plaintext).map_err(|_| {
        WalletError::InvalidInput("isi backup rusak atau bukan backup NEXORA Wallet".into())
    })?;
    if parsed.get("format").and_then(|v| v.as_str()) != Some(BACKUP_FORMAT)
        || parsed.get("version").and_then(|v| v.as_u64()) != Some(BACKUP_VERSION)
    {
        return Err(WalletError::InvalidInput(
            "file ini bukan backup NEXORA Wallet versi yang didukung".into(),
        ));
    }
    let wallets = parsed
        .get("wallets")
        .and_then(|v| v.as_array())
        .filter(|w| !w.is_empty())
        .ok_or_else(|| WalletError::InvalidInput("backup tidak berisi wallet".into()))?;
    // Validasi semua blob SEBELUM mutasi apa pun.
    for wallet in wallets {
        let name = wallet
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| WalletError::InvalidInput("wallet di backup tanpa nama".into()))?;
        validate_wallet_name(name)?;
        let blob_base64 = wallet
            .get("blob_base64")
            .and_then(|v| v.as_str())
            .ok_or_else(|| WalletError::InvalidInput("wallet di backup tanpa vault".into()))?;
        let blob = net::base64_decode(blob_base64).map_err(|_| {
            WalletError::InvalidInput("vault wallet di backup rusak".into())
        })?;
        wallet_crypto::validate_blob_format(&blob).map_err(|e| {
            WalletError::InvalidInput(format!("vault wallet di backup rusak: {e}"))
        })?;
    }
    Ok(parsed)
}

pub fn backup_preview(_app: &App, payload: &Value) -> WalletResult<Value> {
    let parsed = decrypt_backup_payload(payload)?;
    let wallets: Vec<Value> = parsed["wallets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            json!({
                "name": w.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                "created_at": w.get("created_at").and_then(|v| v.as_str()).unwrap_or(""),
            })
        })
        .collect();
    let count = |key: &str| {
        parsed
            .get(key)
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0)
    };
    Ok(json!({
        "wallets": wallets,
        "counts": {
            "wallets": count("wallets"),
            "custom_tokens": count("custom_tokens"),
            "contacts": count("contacts"),
        },
    }))
}

pub fn backup_import(app: &App, payload: &Value) -> WalletResult<Value> {
    let mode = require_str(payload, "mode")?;
    if mode != "add" && mode != "replace" {
        return Err(WalletError::InvalidInput(
            "mode backup_import harus \"add\" atau \"replace\"".into(),
        ));
    }
    // Dekripsi + validasi penuh sebelum mengubah apa pun.
    let parsed = decrypt_backup_payload(payload)?;
    let backup_wallets = parsed["wallets"].as_array().unwrap().clone();

    if mode == "replace" {
        app.lock();
        app.storage.delete_all_wallet_data()?;
    }

    // Nama bentrok (mode add): beri akhiran (2), (3), ...
    let mut used_names: Vec<String> = app
        .storage
        .list_wallets()?
        .into_iter()
        .map(|w| w.name)
        .collect();
    let mut new_wallet_ids: Vec<i64> = Vec::new();
    for wallet in &backup_wallets {
        let base_name = validate_wallet_name(
            wallet.get("name").and_then(|v| v.as_str()).unwrap_or("Wallet"),
        )?;
        let mut name = base_name.clone();
        let mut suffix = 2;
        while used_names.contains(&name) {
            name = format!("{base_name} ({suffix})");
            suffix += 1;
        }
        used_names.push(name.clone());
        let blob = net::base64_decode(
            wallet.get("blob_base64").and_then(|v| v.as_str()).unwrap_or(""),
        )?;
        let created_at = wallet
            .get("created_at")
            .and_then(|v| v.as_str())
            .unwrap_or(&net::now_iso())
            .to_string();
        let id = app.storage.insert_wallet(&name, &blob, &created_at)?;
        new_wallet_ids.push(id);
    }
    let wallet_id_at = |entry: &Value| -> Option<i64> {
        entry
            .get("wallet_index")
            .and_then(|v| v.as_u64())
            .and_then(|index| new_wallet_ids.get(index as usize).copied())
    };

    if let Some(tokens) = parsed.get("custom_tokens").and_then(|v| v.as_array()) {
        for entry in tokens {
            let Some(wallet_id) = wallet_id_at(entry) else { continue };
            let token = wallet_token_manager::CustomToken {
                id: 0,
                network: entry.get("network").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                contract_address: entry
                    .get("contract_address")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                symbol: entry.get("symbol").and_then(|v| v.as_str()).map(|s| s.to_string()),
                decimals: entry.get("decimals").and_then(|v| v.as_u64()).map(|d| d as u8),
                favorite: entry.get("favorite").and_then(|v| v.as_bool()).unwrap_or(false),
                verified: entry.get("verified").and_then(|v| v.as_bool()).unwrap_or(false),
                metadata_status: entry
                    .get("metadata_status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unverified")
                    .to_string(),
            };
            if token.network.is_empty() || token.contract_address.is_empty() {
                continue;
            }
            // Duplikat diabaikan, bukan menggagalkan seluruh import.
            let _ = app.storage.insert_custom_token_full(wallet_id, &token);
        }
    }
    if let Some(contacts) = parsed.get("contacts").and_then(|v| v.as_array()) {
        for entry in contacts {
            let Some(wallet_id) = wallet_id_at(entry) else { continue };
            let _ = app.storage.insert_contact(
                wallet_id,
                entry.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                entry.get("address").and_then(|v| v.as_str()).unwrap_or(""),
                entry.get("network").and_then(|v| v.as_str()).unwrap_or(""),
                entry.get("note").and_then(|v| v.as_str()).unwrap_or(""),
                entry
                    .get("created_at")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&net::now_iso()),
            );
        }
    }
    if let Some(approvals) = parsed.get("approvals").and_then(|v| v.as_array()) {
        for entry in approvals {
            let Some(wallet_id) = wallet_id_at(entry) else { continue };
            let _ = app.storage.record_approval(
                wallet_id,
                entry.get("network_id").and_then(|v| v.as_str()).unwrap_or(""),
                entry.get("token").and_then(|v| v.as_str()).unwrap_or(""),
                entry.get("token_symbol").and_then(|v| v.as_str()).unwrap_or(""),
                entry.get("spender").and_then(|v| v.as_str()).unwrap_or(""),
                entry.get("spender_label").and_then(|v| v.as_str()).unwrap_or(""),
                entry
                    .get("created_at")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&net::now_iso()),
            );
        }
    }
    // Setting hanya dipulihkan pada mode replace; mode add tidak
    // menimpa konfigurasi perangkat yang sedang dipakai.
    if mode == "replace" {
        if let Some(settings) = parsed.get("settings").and_then(|v| v.as_object()) {
            for (key, value) in settings {
                if BACKUP_SETTING_KEYS.contains(&key.as_str()) || key.starts_with("rpc_") {
                    if let Some(text) = value.as_str() {
                        let _ = app.storage.set_setting(key, text);
                    }
                }
            }
        }
    }

    // Sesi dikunci: wajib unlock ulang dengan password wallet.
    app.lock();
    let active_id = new_wallet_ids.first().copied();
    if let Some(id) = active_id {
        app.storage.set_active_wallet(id, &net::now_iso())?;
    }
    Ok(json!({
        "wallets": app.wallets_json()?,
        "active_wallet_id": app.storage.active_wallet_id()?,
    }))
}

// ------------------------------------------------------------ WalletConnect

pub fn wc_personal_sign(app: &App, payload: &Value) -> WalletResult<Value> {
    let message = require_str(payload, "message")?;
    let password = require_str(payload, "password")?;
    let seed = app.seed_from_password(password)?;
    let (signature, address) = wallet_evm::personal_sign(&seed, message.as_bytes())?;
    Ok(json!({ "signature": signature, "address": address }))
}

pub fn wc_sign_typed_data(app: &App, payload: &Value) -> WalletResult<Value> {
    let password = require_str(payload, "password")?;
    let seed = app.seed_from_password(password)?;
    // typed_data_json boleh string JSON atau objek langsung.
    let typed_data = match payload.get("typed_data_json") {
        Some(Value::String(text)) => serde_json::from_str::<Value>(text).map_err(|_| {
            WalletError::InvalidInput("typed_data_json bukan JSON valid".into())
        })?,
        Some(other @ Value::Object(_)) => other.clone(),
        _ => {
            return Err(WalletError::InvalidInput(
                "field 'typed_data_json' wajib ada".into(),
            ))
        }
    };
    let (signature, address) = wallet_evm::eip712::sign_typed_data(&seed, &typed_data)?;
    Ok(json!({ "signature": signature, "address": address }))
}

pub fn wc_send_transaction(app: &App, payload: &Value) -> WalletResult<Value> {
    let network_id = require_str(payload, "network_id")?.to_string();
    if !wallet_networks::is_evm_network(&network_id) {
        return Err(WalletError::InvalidInput(format!(
            "WalletConnect send hanya untuk jaringan EVM, bukan '{network_id}'"
        )));
    }
    let to = wallet_evm::validate_evm_address(require_str(payload, "to")?)?;
    let value_wei = payload
        .get("value_wei")
        .and_then(|v| {
            v.as_str()
                .map(|s| s.to_string())
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_else(|| "0".to_string());
    let value = U256::from_str_radix(value_wei.trim(), 10)
        .map_err(|_| WalletError::InvalidInput("value_wei harus string desimal".into()))?;
    let data_hex = payload
        .get("data")
        .and_then(|v| v.as_str())
        .unwrap_or("0x")
        .trim();
    let data = hex::decode(data_hex.strip_prefix("0x").unwrap_or(data_hex))
        .map_err(|_| WalletError::InvalidInput("data transaksi bukan hex valid".into()))?;
    let password = require_str(payload, "password")?;
    let seed = app.seed_from_password(password)?;
    let rpc = app.rpc_urls(&network_id)?;
    let (tx_hash, max_fee) =
        ops::evm_send_signed(app, &network_id, &rpc, &seed, &to, value, data)?;
    let network = wallet_networks::network_by_id(&network_id).unwrap();
    app.record_transaction(
        &network_id,
        &tx_hash,
        "out",
        format!(
            "{} {} (WalletConnect)",
            ops::format_wei_as_native(value, 18),
            network.symbol
        ),
        format!("maks {} {}", ops::format_wei_as_native(max_fee, 18), network.symbol),
    )?;
    Ok(json!({
        "tx_hash": tx_hash,
        "explorer_url": ops::explorer_tx_url(&network_id, &tx_hash),
        "status": "pending",
    }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use crate::App;

    const TEST_MNEMONIC: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
    const TEST_MNEMONIC_2: &str =
        "legal winner thank year wave sausage worth useful legal winner thank yellow";

    fn app_with_two_wallets() -> App {
        let app = App::in_memory();
        app.handle_command(&json!({
            "cmd": "import_wallet", "mnemonic": TEST_MNEMONIC,
            "password": "password-pertama-1", "name": "Utama",
        }))
        .unwrap();
        app.handle_command(&json!({
            "cmd": "add_contact", "name": "Budi",
            "address": "0x9858EfFD232B4033E47d90003D41EC34EcaEda94", "network": "bnb",
        }))
        .unwrap();
        app.handle_command(&json!({
            "cmd": "import_wallet", "mnemonic": TEST_MNEMONIC_2,
            "password": "password-kedua-2", "name": "Cadangan",
        }))
        .unwrap();
        app
    }

    #[test]
    fn backup_roundtrip_add_and_replace() {
        let app = app_with_two_wallets();
        let exported = app
            .handle_command(&json!({"cmd": "backup_export", "password": "password-backup-9"}))
            .unwrap();
        assert!(exported["filename"].as_str().unwrap().ends_with(".nexorabackup"));
        let content = exported["content_base64"].as_str().unwrap().to_string();
        // Tidak ada mnemonic/password plaintext di file backup.
        let raw = crate::net::base64_decode(&content).unwrap();
        let raw_text = String::from_utf8_lossy(&raw);
        assert!(!raw_text.contains("abandon"));
        assert!(!raw_text.contains("password-pertama"));
        assert!(!raw_text.contains("password-backup"));

        // Preview + password salah.
        assert!(app
            .handle_command(&json!({
                "cmd": "backup_preview", "content_base64": content, "password": "salah-password-1",
            }))
            .is_err());
        let preview = app
            .handle_command(&json!({
                "cmd": "backup_preview", "content_base64": content, "password": "password-backup-9",
            }))
            .unwrap();
        assert_eq!(preview["counts"]["wallets"], 2);
        assert_eq!(preview["counts"]["contacts"], 1);
        assert_eq!(preview["wallets"][0]["name"], "Utama");

        // Import add ke app kosong: wallet + kontak kembali, sesi terkunci.
        let fresh = App::in_memory();
        let imported = fresh
            .handle_command(&json!({
                "cmd": "backup_import", "content_base64": content,
                "password": "password-backup-9", "mode": "add",
            }))
            .unwrap();
        assert_eq!(imported["wallets"].as_array().unwrap().len(), 2);
        assert!(!fresh.is_unlocked(), "setelah import sesi harus terkunci");
        // Unlock wallet pertama dengan password wallet aslinya.
        let unlocked = fresh
            .handle_command(&json!({"cmd": "unlock", "password": "password-pertama-1"}))
            .unwrap();
        assert_eq!(
            unlocked["addresses"][2]["address"],
            "0x9858EfFD232B4033E47d90003D41EC34EcaEda94"
        );
        let contacts = fresh.handle_command(&json!({"cmd": "list_contacts"})).unwrap();
        assert_eq!(contacts["contacts"].as_array().unwrap().len(), 1);

        // Import add lagi: nama bentrok diberi akhiran.
        let added_again = fresh
            .handle_command(&json!({
                "cmd": "backup_import", "content_base64": content,
                "password": "password-backup-9", "mode": "add",
            }))
            .unwrap();
        let names: Vec<&str> = added_again["wallets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"Utama (2)"), "nama: {names:?}");
        assert_eq!(names.len(), 4);

        // Import replace: kembali ke 2 wallet persis dari backup.
        let replaced = fresh
            .handle_command(&json!({
                "cmd": "backup_import", "content_base64": content,
                "password": "password-backup-9", "mode": "replace",
            }))
            .unwrap();
        assert_eq!(replaced["wallets"].as_array().unwrap().len(), 2);
        assert!(!fresh.is_unlocked());
        // Password salah pada import: tidak mengubah apa pun.
        assert!(fresh
            .handle_command(&json!({
                "cmd": "backup_import", "content_base64": content,
                "password": "salah-password-1", "mode": "replace",
            }))
            .is_err());
        assert_eq!(
            fresh.handle_command(&json!({"cmd": "list_wallets"})).unwrap()["wallets"]
                .as_array().unwrap().len(),
            2
        );
    }

    #[test]
    fn backup_export_requires_unlock() {
        let app = app_with_two_wallets();
        app.handle_command(&json!({"cmd": "lock"})).unwrap();
        assert!(app
            .handle_command(&json!({"cmd": "backup_export", "password": "password-backup-9"}))
            .is_err());
    }

    #[test]
    fn wc_signing_requires_reauth_and_signs() {
        let app = App::in_memory();
        app.handle_command(&json!({
            "cmd": "import_wallet", "mnemonic": TEST_MNEMONIC, "password": "password-uji-123",
        }))
        .unwrap();
        // Password salah ditolak.
        assert!(app
            .handle_command(&json!({
                "cmd": "wc_personal_sign", "message": "halo", "password": "salah-password",
            }))
            .is_err());
        let signed = app
            .handle_command(&json!({
                "cmd": "wc_personal_sign", "message": "halo nexora",
                "password": "password-uji-123",
            }))
            .unwrap();
        assert_eq!(signed["address"], "0x9858EfFD232B4033E47d90003D41EC34EcaEda94");
        assert_eq!(signed["signature"].as_str().unwrap().len(), 132);

        let typed = json!({
            "types": {
                "EIP712Domain": [{"name": "name", "type": "string"}, {"name": "chainId", "type": "uint256"}],
                "Mail": [{"name": "contents", "type": "string"}]
            },
            "primaryType": "Mail",
            "domain": {"name": "Nexora", "chainId": 56},
            "message": {"contents": "halo"}
        });
        let signed_typed = app
            .handle_command(&json!({
                "cmd": "wc_sign_typed_data",
                "typed_data_json": typed.to_string(),
                "password": "password-uji-123",
            }))
            .unwrap();
        assert_eq!(signed_typed["address"], "0x9858EfFD232B4033E47d90003D41EC34EcaEda94");
        assert_eq!(signed_typed["signature"].as_str().unwrap().len(), 132);
        // Tipe tidak didukung: error jujur, bukan signature.
        let weird = json!({
            "types": {
                "EIP712Domain": [{"name": "name", "type": "string"}],
                "Weird": [{"name": "x", "type": "fixed128x18"}]
            },
            "primaryType": "Weird",
            "domain": {"name": "Nexora"},
            "message": {"x": "1.5"}
        });
        assert!(app
            .handle_command(&json!({
                "cmd": "wc_sign_typed_data",
                "typed_data_json": weird.to_string(),
                "password": "password-uji-123",
            }))
            .is_err());
    }
}
