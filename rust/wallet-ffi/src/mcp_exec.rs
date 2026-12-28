//! Eksekusi MCP di HP: JSON-RPC initialize/tools/list/tools/call.
//!
//! Tools semuanya read-only atau draft. Signing/kirim/akses secret
//! tidak ada di daftar dan ditolak `wallet_mcp::authorize_tool`.
//! Wallet terkunci -> error jujur untuk tools data.

use crate::net;
use crate::ops;
use crate::App;
use serde_json::{json, Value};

fn rpc_result(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_error(id: &Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
}

fn tool_text_result(id: &Value, value: &Value) -> Value {
    rpc_result(
        id,
        json!({
            "content": [{ "type": "text", "text": value.to_string() }],
            "structuredContent": value,
            "isError": false,
        }),
    )
}

fn tool_error_result(id: &Value, message: &str) -> Value {
    rpc_result(
        id,
        json!({
            "content": [{ "type": "text", "text": message }],
            "isError": true,
        }),
    )
}

fn tools_list() -> Value {
    let no_args = json!({ "type": "object", "properties": {} });
    json!({
        "tools": [
            { "name": "wallet.get_balance", "description": "Saldo semua aset dari RPC/API publik (read-only)", "inputSchema": no_args },
            { "name": "wallet.get_assets", "description": "Daftar aset + alamat + saldo (read-only)", "inputSchema": no_args },
            { "name": "wallet.get_transactions", "description": "Riwayat transaksi lokal", "inputSchema": no_args },
            { "name": "wallet.get_address", "description": "Alamat terima per jaringan", "inputSchema": { "type": "object", "properties": { "network_id": { "type": "string" } } } },
            { "name": "token.inspect", "description": "Inspeksi risiko token EVM via RPC + bytecode", "inputSchema": { "type": "object", "properties": { "network_id": { "type": "string" }, "contract_address": { "type": "string" } }, "required": ["network_id", "contract_address"] } },
            { "name": "token.verify_contract", "description": "Verifikasi metadata kontrak token on-chain", "inputSchema": { "type": "object", "properties": { "network_id": { "type": "string" }, "contract_address": { "type": "string" } }, "required": ["network_id", "contract_address"] } },
            { "name": "network.get_fee", "description": "Info fee jaringan saat ini", "inputSchema": { "type": "object", "properties": { "network_id": { "type": "string" } }, "required": ["network_id"] } },
            { "name": "transaction.explain", "description": "Penjelasan transaksi dari riwayat lokal", "inputSchema": { "type": "object", "properties": { "tx_hash": { "type": "string" } }, "required": ["tx_hash"] } },
            { "name": "transaction.create_draft", "description": "Buat draft transaksi untuk ditinjau manual di aplikasi; TIDAK mengirim apa pun", "inputSchema": { "type": "object", "properties": { "network_id": { "type": "string" }, "to": { "type": "string" }, "amount": { "type": "string" }, "symbol": { "type": "string" }, "note": { "type": "string" } }, "required": ["network_id", "to", "amount", "symbol"] } },
            { "name": "wallet.get_networks", "description": "Daftar jaringan yang didukung", "inputSchema": no_args },
        ]
    })
}

pub fn handle_mcp(app: &App, payload: &Value) -> Value {
    let id = payload.get("id").cloned().unwrap_or(Value::Null);
    let method = payload.get("method").and_then(|v| v.as_str()).unwrap_or("");
    match method {
        "initialize" => rpc_result(
            &id,
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "nexora-wallet", "version": wallet_core::APP_VERSION },
            }),
        ),
        "notifications/initialized" | "notifications/cancelled" => {
            rpc_result(&id, json!({}))
        }
        "ping" => rpc_result(&id, json!({})),
        "tools/list" => rpc_result(&id, tools_list()),
        "tools/call" => {
            let params = payload.get("params").cloned().unwrap_or(json!({}));
            let tool = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
            call_tool(app, &id, tool, &arguments)
        }
        "" => rpc_error(&id, -32600, "method JSON-RPC kosong"),
        other => rpc_error(&id, -32601, &format!("method '{other}' tidak didukung")),
    }
}

fn call_tool(app: &App, id: &Value, tool: &str, arguments: &Value) -> Value {
    // Izin: scope default read-only. Aksi terlarang selalu ditolak.
    let scopes: Vec<String> = wallet_mcp::DEFAULT_SCOPES
        .iter()
        .map(|s| s.to_string())
        .collect();
    if let Err(e) = wallet_mcp::authorize_tool(&scopes, tool) {
        let _ = app.storage.log_mcp_request(tool, "denied", &net::now_iso());
        return tool_error_result(id, &e.to_string());
    }

    // Tools tanpa data wallet boleh saat terkunci.
    let needs_unlocked = !matches!(tool, "wallet.get_networks" | "network.get_fee");
    if needs_unlocked && !app.is_unlocked() {
        let _ = app.storage.log_mcp_request(tool, "locked", &net::now_iso());
        return tool_error_result(
            id,
            "Wallet terkunci di HP. Buka kunci NEXORA Wallet dulu, lalu coba lagi.",
        );
    }

    let result = execute_tool(app, tool, arguments);
    match result {
        Ok(value) => {
            let _ = app.storage.log_mcp_request(tool, "ok", &net::now_iso());
            tool_text_result(id, &value)
        }
        Err(e) => {
            let _ = app.storage.log_mcp_request(tool, "error", &net::now_iso());
            tool_error_result(id, &e.to_string())
        }
    }
}

fn wallet_identity(app: &App) -> (Option<i64>, Option<String>) {
    let wallet_id = app.session_wallet_id().ok();
    let wallet_name = wallet_id
        .and_then(|id| app.storage.wallet_by_id(id).ok().flatten())
        .map(|w| w.name);
    (wallet_id, wallet_name)
}

fn execute_tool(
    app: &App,
    tool: &str,
    arguments: &Value,
) -> wallet_core::WalletResult<Value> {
    match tool {
        "wallet.get_balance" | "wallet.get_assets" => ops::get_portfolio(app),
        "wallet.get_transactions" => ops::get_history(app, false),
        "wallet.get_address" => {
            let seed = app.session_seed()?;
            let (wallet_id, wallet_name) = wallet_identity(app);
            if let Some(network_id) = arguments.get("network_id").and_then(|v| v.as_str()) {
                Ok(json!({
                    "wallet_id": wallet_id,
                    "wallet_name": wallet_name,
                    "network_id": network_id,
                    "address": app.address_for_network(&seed, network_id)?,
                }))
            } else {
                Ok(json!({
                    "wallet_id": wallet_id,
                    "wallet_name": wallet_name,
                    "addresses": app.addresses_for_seed(&seed)?,
                }))
            }
        }
        "token.inspect" | "token.verify_contract" => {
            let mut payload = arguments.clone();
            payload["cmd"] = json!("inspect_token");
            ops::inspect_token(app, &payload)
        }
        "network.get_fee" => {
            let network_id = arguments
                .get("network_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    wallet_core::WalletError::InvalidInput("network_id wajib ada".into())
                })?;
            ops::network_fee_summary(app, network_id)
        }
        "transaction.explain" => {
            let tx_hash = arguments
                .get("tx_hash")
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    wallet_core::WalletError::InvalidInput("tx_hash wajib ada".into())
                })?;
            let (wallet_id, wallet_name) = wallet_identity(app);
            let found = app
                .storage
                .list_transactions(app.session_wallet_id()?, 200)?
                .into_iter()
                .find(|tx| tx.tx_hash.eq_ignore_ascii_case(tx_hash));
            match found {
                Some(tx) => Ok(json!({
                    "wallet_id": wallet_id,
                    "wallet_name": wallet_name,
                    "found": true,
                    "network_id": tx.network,
                    "tx_hash": tx.tx_hash,
                    "direction": tx.direction,
                    "amount": tx.amount,
                    "fee": tx.fee,
                    "status": tx.status,
                    "explanation": format!(
                        "Transaksi {} di jaringan {} sebesar {}, fee {}, status {}.",
                        tx.direction, tx.network, tx.amount, tx.fee, tx.status
                    ),
                })),
                None => Ok(json!({
                    "wallet_id": wallet_id,
                    "wallet_name": wallet_name,
                    "found": false,
                    "explanation": "Transaksi tidak ada di riwayat lokal aplikasi; periksa block explorer jaringan terkait.",
                })),
            }
        }
        "transaction.create_draft" => {
            let network_id = arguments
                .get("network_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| wallet_core::WalletError::InvalidInput("network_id wajib".into()))?;
            let to = arguments
                .get("to")
                .and_then(|v| v.as_str())
                .ok_or_else(|| wallet_core::WalletError::InvalidInput("to wajib".into()))?;
            let amount = arguments
                .get("amount")
                .and_then(|v| v.as_str())
                .ok_or_else(|| wallet_core::WalletError::InvalidInput("amount wajib".into()))?;
            let symbol = arguments
                .get("symbol")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let note = arguments.get("note").and_then(|v| v.as_str()).unwrap_or("");
            if wallet_networks::network_by_id(network_id).is_none() {
                return Err(wallet_core::WalletError::InvalidInput(format!(
                    "jaringan '{network_id}' tidak dikenal"
                )));
            }
            // Validasi jumlah numerik positif sederhana.
            if amount.parse::<f64>().map(|v| v <= 0.0).unwrap_or(true) {
                return Err(wallet_core::WalletError::InvalidInput(
                    "amount draft harus angka positif".into(),
                ));
            }
            let (wallet_id, wallet_name) = wallet_identity(app);
            let draft_id = app.storage.insert_draft(
                app.session_wallet_id()?,
                network_id,
                to,
                amount,
                symbol,
                note,
                &net::now_iso(),
            )?;
            Ok(json!({
                "wallet_id": wallet_id,
                "wallet_name": wallet_name,
                "draft_id": draft_id,
                "status": "draft",
                "note": "Draft tersimpan di aplikasi untuk ditinjau manual. Tidak ada transaksi yang ditandatangani atau dikirim.",
            }))
        }
        "wallet.get_networks" => {
            let networks: Vec<Value> = wallet_networks::NETWORKS
                .iter()
                .map(|n| {
                    json!({
                        "id": n.id, "name": n.name, "symbol": n.symbol,
                        "chain_id": n.chain_id, "derivation_path": n.derivation_path,
                        "testnet": wallet_networks::is_testnet(n.id),
                    })
                })
                .collect();
            Ok(json!({ "networks": networks }))
        }
        other => Err(wallet_core::WalletError::PermissionDenied(format!(
            "tool '{other}' tidak dikenal"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn unlocked_app() -> App {
        let app = App::in_memory();
        app.handle_command(&json!({
            "cmd": "import_wallet",
            "mnemonic": "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
            "password": "password-uji-123",
        }))
        .unwrap();
        app
    }

    #[test]
    fn initialize_and_tools_list() {
        let app = App::in_memory();
        let init = handle_mcp(&app, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
        assert_eq!(init["result"]["serverInfo"]["name"], "nexora-wallet");
        let list = handle_mcp(&app, &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 10);
        assert!(tools.iter().all(|t| {
            let name = t["name"].as_str().unwrap();
            !name.contains("sign") && !name.contains("send") && !name.contains("private")
        }));
    }

    #[test]
    fn locked_wallet_refuses_data_tools() {
        let app = unlocked_app();
        app.lock();
        let reply = handle_mcp(&app, &json!({
            "jsonrpc":"2.0","id":3,"method":"tools/call",
            "params":{"name":"wallet.get_address","arguments":{}}
        }));
        assert_eq!(reply["result"]["isError"], true);
        assert!(reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("terkunci"));
    }

    #[test]
    fn forbidden_tool_denied_and_draft_works() {
        let app = unlocked_app();
        let denied = handle_mcp(&app, &json!({
            "jsonrpc":"2.0","id":4,"method":"tools/call",
            "params":{"name":"wallet.sign_transaction","arguments":{}}
        }));
        assert_eq!(denied["result"]["isError"], true);

        let draft = handle_mcp(&app, &json!({
            "jsonrpc":"2.0","id":5,"method":"tools/call",
            "params":{"name":"transaction.create_draft","arguments":{
                "network_id":"bnb","to":"0x9858EfFD232B4033E47d90003D41EC34EcaEda94",
                "amount":"1.5","symbol":"USDT","note":"uji"
            }}
        }));
        assert_eq!(draft["result"]["isError"], false);
        let drafts = app.handle_command(&json!({"cmd":"list_drafts"})).unwrap();
        assert_eq!(drafts["drafts"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn get_address_tool() {
        let app = unlocked_app();
        let reply = handle_mcp(&app, &json!({
            "jsonrpc":"2.0","id":6,"method":"tools/call",
            "params":{"name":"wallet.get_address","arguments":{"network_id":"bnb"}}
        }));
        assert_eq!(reply["result"]["isError"], false);
        assert_eq!(
            reply["result"]["structuredContent"]["address"],
            "0x9858EfFD232B4033E47d90003D41EC34EcaEda94"
        );
    }
}
