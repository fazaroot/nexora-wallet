//! Registry jaringan Phase 1.
//!
//! RPC URL di sini hanya KONFIGURASI awal; Phase 1 tidak melakukan
//! koneksi jaringan apa pun (APK Phase 1 bahkan tanpa permission
//! INTERNET). Balance/RPC baru Phase 2.
//!
//! Alamat contract USDT di bawah adalah alamat resmi yang dikenal
//! publik, tetapi verifikasi on-chain (bytecode, metadata, issuer)
//! baru dilakukan Phase 2 — jangan anggap registry ini bukti on-chain.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NetworkKind {
    Utxo,
    Evm,
    Solana,
    Tron,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Network {
    pub id: &'static str,
    pub name: &'static str,
    pub symbol: &'static str,
    pub decimals: u8,
    pub kind: NetworkKind,
    pub chain_id: Option<u64>,
    pub derivation_path: &'static str,
    pub explorer_tx_url: &'static str,
    pub explorer_address_url: &'static str,
    /// Konfigurasi RPC publik awal; belum dipakai Phase 1.
    pub default_rpc_url: Option<&'static str>,
}

pub const NETWORKS: &[Network] = &[
    Network {
        id: "bitcoin",
        name: "Bitcoin",
        symbol: "BTC",
        decimals: 8,
        kind: NetworkKind::Utxo,
        chain_id: None,
        derivation_path: "m/84'/0'/0'/0/0",
        explorer_tx_url: "https://mempool.space/tx/",
        explorer_address_url: "https://mempool.space/address/",
        default_rpc_url: None,
    },
    Network {
        id: "litecoin",
        name: "Litecoin",
        symbol: "LTC",
        decimals: 8,
        kind: NetworkKind::Utxo,
        chain_id: None,
        derivation_path: "m/84'/2'/0'/0/0",
        explorer_tx_url: "https://litecoinspace.org/tx/",
        explorer_address_url: "https://litecoinspace.org/address/",
        default_rpc_url: None,
    },
    Network {
        id: "ethereum",
        name: "Ethereum",
        symbol: "ETH",
        decimals: 18,
        kind: NetworkKind::Evm,
        chain_id: Some(1),
        derivation_path: "m/44'/60'/0'/0/0",
        explorer_tx_url: "https://etherscan.io/tx/",
        explorer_address_url: "https://etherscan.io/address/",
        default_rpc_url: Some("https://ethereum-rpc.publicnode.com"),
    },
    Network {
        id: "bnb",
        name: "BNB Smart Chain",
        symbol: "BNB",
        decimals: 18,
        kind: NetworkKind::Evm,
        chain_id: Some(56),
        derivation_path: "m/44'/60'/0'/0/0",
        explorer_tx_url: "https://bscscan.com/tx/",
        explorer_address_url: "https://bscscan.com/address/",
        default_rpc_url: Some("https://bsc-dataseed.binance.org"),
    },
    Network {
        id: "polygon",
        name: "Polygon",
        symbol: "POL",
        decimals: 18,
        kind: NetworkKind::Evm,
        chain_id: Some(137),
        derivation_path: "m/44'/60'/0'/0/0",
        explorer_tx_url: "https://polygonscan.com/tx/",
        explorer_address_url: "https://polygonscan.com/address/",
        default_rpc_url: Some("https://polygon-bor-rpc.publicnode.com"),
    },
    Network {
        id: "solana",
        name: "Solana",
        symbol: "SOL",
        decimals: 9,
        kind: NetworkKind::Solana,
        chain_id: None,
        derivation_path: "m/44'/501'/0'/0'",
        explorer_tx_url: "https://explorer.solana.com/tx/",
        explorer_address_url: "https://explorer.solana.com/address/",
        default_rpc_url: Some("https://api.mainnet-beta.solana.com"),
    },
    Network {
        id: "tron",
        name: "TRON",
        symbol: "TRX",
        decimals: 6,
        kind: NetworkKind::Tron,
        chain_id: None,
        derivation_path: "m/44'/195'/0'/0/0",
        explorer_tx_url: "https://tronscan.org/#/transaction/",
        explorer_address_url: "https://tronscan.org/#/address/",
        default_rpc_url: Some("https://api.trongrid.io"),
    },
    Network {
        id: "sepolia",
        name: "Sepolia Testnet",
        symbol: "ETH",
        decimals: 18,
        kind: NetworkKind::Evm,
        chain_id: Some(11155111),
        derivation_path: "m/44'/60'/0'/0/0",
        explorer_tx_url: "https://sepolia.etherscan.io/tx/",
        explorer_address_url: "https://sepolia.etherscan.io/address/",
        default_rpc_url: Some("https://ethereum-sepolia-rpc.publicnode.com"),
    },
    Network {
        id: "bsc-testnet",
        name: "BSC Testnet",
        symbol: "BNB",
        decimals: 18,
        kind: NetworkKind::Evm,
        chain_id: Some(97),
        derivation_path: "m/44'/60'/0'/0/0",
        explorer_tx_url: "https://testnet.bscscan.com/tx/",
        explorer_address_url: "https://testnet.bscscan.com/address/",
        default_rpc_url: Some("https://data-seed-prebsc-1-s1.binance.org:8545"),
    },
];

pub fn network_by_id(id: &str) -> Option<&'static Network> {
    NETWORKS.iter().find(|n| n.id == id)
}

pub fn is_evm_network(id: &str) -> bool {
    network_by_id(id).map(|n| n.kind == NetworkKind::Evm).unwrap_or(false)
}

/// Token resmi yang dikenal (USDT). `verified_on_chain` sengaja false
/// di Phase 1: verifikasi on-chain adalah pekerjaan Phase 2.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownToken {
    pub network_id: &'static str,
    pub symbol: &'static str,
    pub name: &'static str,
    pub contract_address: &'static str,
    pub decimals: u8,
    pub verified_on_chain: bool,
}

pub const KNOWN_TOKENS: &[KnownToken] = &[
    KnownToken {
        network_id: "bnb",
        symbol: "USDT",
        name: "Tether USD (BEP-20)",
        contract_address: "0x55d398326f99059fF775485246999027B3197955",
        decimals: 18,
        verified_on_chain: false,
    },
    KnownToken {
        network_id: "ethereum",
        symbol: "USDT",
        name: "Tether USD (ERC-20)",
        contract_address: "0xdAC17F958D2ee523a2206206994597C13D831ec7",
        decimals: 6,
        verified_on_chain: false,
    },
    KnownToken {
        network_id: "polygon",
        symbol: "USDT",
        name: "Tether USD (Polygon)",
        contract_address: "0xc2132D05D31c914a87C6611C10748AEb04B58e8F",
        decimals: 6,
        verified_on_chain: false,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_has_priority_networks() {
        for id in ["bitcoin", "litecoin", "ethereum", "bnb", "polygon", "solana", "tron"] {
            assert!(network_by_id(id).is_some(), "missing {id}");
        }
        assert_eq!(network_by_id("ethereum").unwrap().chain_id, Some(1));
        assert_eq!(network_by_id("bnb").unwrap().chain_id, Some(56));
        assert_eq!(network_by_id("polygon").unwrap().chain_id, Some(137));
    }

    #[test]
    fn usdt_contracts_and_decimals() {
        let bsc = KNOWN_TOKENS.iter().find(|t| t.network_id == "bnb").unwrap();
        assert_eq!(bsc.contract_address, "0x55d398326f99059fF775485246999027B3197955");
        assert_eq!(bsc.decimals, 18);
        let eth = KNOWN_TOKENS.iter().find(|t| t.network_id == "ethereum").unwrap();
        assert_eq!(eth.decimals, 6);
        // Phase 1 belum verifikasi on-chain; jangan klaim sebaliknya.
        assert!(KNOWN_TOKENS.iter().all(|t| !t.verified_on_chain));
    }

    #[test]
    fn derivation_paths_are_chain_specific() {
        // Solana ed25519 dan Tron tidak boleh memakai path EVM.
        assert_ne!(
            network_by_id("solana").unwrap().derivation_path,
            network_by_id("ethereum").unwrap().derivation_path
        );
        assert!(network_by_id("tron").unwrap().derivation_path.contains("195'"));
        assert!(is_evm_network("bnb"));
        assert!(!is_evm_network("bitcoin"));
    }
}

/// Jaringan testnet (untuk uji aman sebelum mainnet).
pub fn is_testnet(id: &str) -> bool {
    matches!(id, "sepolia" | "bsc-testnet")
}

/// Kontrak DEX V2 per jaringan EVM mainnet (swap Phase 5).
/// Audit on-chain 2026-12-29 (parent): PancakeSwap factory
/// 0xcA143Ce32Fe78f1f7019d7d551a6402fC5350c73 (WBNB 18 desimal,
/// USDT 18 desimal); Uniswap factory
/// 0x5C69bEe701ef814a2B6a3EDD4B1652CB9cc5aA6f (WETH 18, USDT 6);
/// QuickSwap router 0xa5E0829CaCEd8fFDD4De3c43696c57F7D7A678ff,
/// factory 0x5757371414417b8C6CAad45baef941abc7d3ab32 (WPOL 18,
/// USDT Polygon simbol on-chain "USDT0" 6 desimal; nama registry
/// KNOWN_TOKENS tetap Tether USD (Polygon)).
/// Semua alamat di bawah wajib checksum EIP-55 valid (unit test).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DexConfig {
    pub network_id: &'static str,
    pub dex_name: &'static str,
    pub router: &'static str,
    pub factory: &'static str,
    pub wrapped_native: &'static str,
    pub wrapped_symbol: &'static str,
    pub usdt: &'static str,
}

pub const DEX_CONFIGS: &[DexConfig] = &[
    DexConfig {
        network_id: "bnb",
        dex_name: "PancakeSwap V2",
        router: "0x10ED43C718714eb63d5aA57B78B54704E256024E",
        factory: "0xcA143Ce32Fe78f1f7019d7d551a6402fC5350c73",
        wrapped_native: "0xbb4CdB9CBd36B01bD1cBaEBF2De08d9173bc095c",
        wrapped_symbol: "WBNB",
        usdt: "0x55d398326f99059fF775485246999027B3197955",
    },
    DexConfig {
        network_id: "ethereum",
        dex_name: "Uniswap V2",
        router: "0x7a250d5630B4cF539739dF2C5dAcb4c659F2488D",
        factory: "0x5C69bEe701ef814a2B6a3EDD4B1652CB9cc5aA6f",
        wrapped_native: "0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2",
        wrapped_symbol: "WETH",
        usdt: "0xdAC17F958D2ee523a2206206994597C13D831ec7",
    },
    DexConfig {
        network_id: "polygon",
        dex_name: "QuickSwap V2",
        router: "0xa5E0829CaCEd8fFDD4De3c43696c57F7D7A678ff",
        factory: "0x5757371414417b8C6CAad45bAeF941aBc7d3Ab32",
        wrapped_native: "0x0d500B1d8E8eF31E21C99d1Db9A6444d3ADf1270",
        wrapped_symbol: "WPOL",
        usdt: "0xc2132D05D31c914a87C6611C10748AEb04B58e8F",
    },
];

pub fn dex_for_network(id: &str) -> Option<&'static DexConfig> {
    DEX_CONFIGS.iter().find(|d| d.network_id == id)
}

/// Base URL API publik UTXO (mempool.space kompatibel).
pub fn utxo_api_base(id: &str) -> Option<&'static str> {
    match id {
        "bitcoin" => Some("https://mempool.space/api"),
        "litecoin" => Some("https://litecoinspace.org/api"),
        _ => None,
    }
}

/// RPC cadangan publik per jaringan, dicoba otomatis bila RPC utama
/// gagal (HTTP error/timeout/rate-limit/tenant disabled). Semua
/// endpoint ini diverifikasi live 2026-12-29.
pub fn fallback_rpc_urls(id: &str) -> &'static [&'static str] {
    match id {
        "bitcoin" => &["https://blockstream.info/api"],
        "ethereum" => &["https://eth.drpc.org"],
        "bnb" => &[
            "https://bsc-rpc.publicnode.com",
            "https://bsc-dataseed1.defibit.io",
        ],
        "polygon" => &["https://polygon.drpc.org"],
        "solana" => &["https://solana-rpc.publicnode.com"],
        "sepolia" => &["https://sepolia.drpc.org"],
        "bsc-testnet" => &[
            "https://bsc-testnet-rpc.publicnode.com",
            "https://bsc-testnet.drpc.org",
        ],
        // TRON sengaja TANPA fallback: probe 2026-12-29 menunjukkan
        // api.tronstack.io /v1 404 + deprecated (shutdown 2026-12-31)
        // dan tron-rpc.publicnode.com tidak cocok untuk API TronGrid.
        // Ketahanan TRON = retry 429/5xx + cache + API key opsional,
        // bukan endpoint rusak. Jangan tambahkan fallback TRON tanpa
        // verifikasi live endpoint /v1 + /wallet.
        "tron" => &[],
        _ => &[],
    }
}

/// Default lama v1.0.0 yang sudah mati/ditolak. Bila setting tersimpan
/// persis sama dengan nilai ini, anggap itu default lama (bukan pilihan
/// sadar pengguna) dan migrasikan ke default baru.
pub fn migrated_rpc_url(network_id: &str, stored: &str) -> Option<&'static str> {
    let stored = stored.trim().trim_end_matches('/');
    let dead: &[&str] = match network_id {
        "ethereum" => &["https://eth.llamarpc.com"],
        "polygon" => &["https://polygon-rpc.com"],
        "sepolia" => &["https://rpc.sepolia.org"],
        _ => &[],
    };
    if dead.contains(&stored) {
        network_by_id(network_id).and_then(|n| n.default_rpc_url)
    } else {
        None
    }
}

#[cfg(test)]
mod rpc_tests {
    use super::*;

    #[test]
    fn defaults_are_live_endpoints_not_dead_ones() {
        assert_eq!(
            network_by_id("ethereum").unwrap().default_rpc_url,
            Some("https://ethereum-rpc.publicnode.com")
        );
        assert_eq!(
            network_by_id("polygon").unwrap().default_rpc_url,
            Some("https://polygon-bor-rpc.publicnode.com")
        );
        assert_eq!(
            network_by_id("sepolia").unwrap().default_rpc_url,
            Some("https://ethereum-sepolia-rpc.publicnode.com")
        );
        for n in NETWORKS {
            let url = n.default_rpc_url.unwrap_or("");
            assert!(!url.contains("llamarpc") && !url.contains("polygon-rpc.com"));
        }
    }

    #[test]
    fn evm_networks_have_fallbacks() {
        for id in ["ethereum", "bnb", "polygon", "sepolia", "bsc-testnet", "solana"] {
            assert!(!fallback_rpc_urls(id).is_empty(), "{id} tanpa fallback");
        }
    }

    #[test]
    fn dead_default_migrates_custom_kept() {
        assert_eq!(
            migrated_rpc_url("ethereum", "https://eth.llamarpc.com"),
            Some("https://ethereum-rpc.publicnode.com")
        );
        assert_eq!(
            migrated_rpc_url("polygon", "https://polygon-rpc.com/"),
            Some("https://polygon-bor-rpc.publicnode.com")
        );
        // RPC custom pilihan pengguna tidak diubah.
        assert_eq!(migrated_rpc_url("ethereum", "https://rpc.saya.example"), None);
        assert_eq!(migrated_rpc_url("bnb", "https://eth.llamarpc.com"), None);
    }
}

#[cfg(test)]
mod checksum_tests {
    use super::*;
    use sha3::{Digest, Keccak256};

    /// EIP-55 checksum dari alamat lowercase, diimplementasikan di
    /// test (sha3 dev-dep) agar wallet-networks tidak bergantung ke
    /// wallet-evm. Ini penjaga regresi alamat bawaan salah ketik /
    /// salah kapital seperti router QuickSwap lama.
    fn eip55_checksum(address: &str) -> String {
        let lower = address
            .strip_prefix("0x")
            .unwrap_or(address)
            .to_lowercase();
        assert_eq!(lower.len(), 40, "alamat bukan 40 hex: {address}");
        assert!(
            lower.chars().all(|c| c.is_ascii_hexdigit()),
            "alamat non-hex: {address}"
        );
        let hash = Keccak256::digest(lower.as_bytes());
        let mut out = String::from("0x");
        for (i, c) in lower.chars().enumerate() {
            let nibble = if i % 2 == 0 {
                hash[i / 2] >> 4
            } else {
                hash[i / 2] & 0x0f
            };
            if c.is_ascii_alphabetic() && nibble >= 8 {
                out.push(c.to_ascii_uppercase());
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn all_builtin_evm_addresses_have_valid_eip55_checksum() {
        let mut checked = 0usize;
        for token in KNOWN_TOKENS {
            assert_eq!(
                token.contract_address,
                eip55_checksum(token.contract_address),
                "KNOWN_TOKENS {} {} checksum tidak valid",
                token.network_id,
                token.symbol
            );
            checked += 1;
        }
        for dex in DEX_CONFIGS {
            for (label, address) in [
                ("router", dex.router),
                ("factory", dex.factory),
                ("wrapped_native", dex.wrapped_native),
                ("usdt", dex.usdt),
            ] {
                assert_eq!(
                    address,
                    eip55_checksum(address),
                    "DEX {} {label} checksum tidak valid",
                    dex.dex_name
                );
                checked += 1;
            }
        }
        // 3 token dikenal + 3 DEX x 4 alamat.
        assert_eq!(checked, 15);
    }

    #[test]
    fn dex_registry_matches_onchain_audit() {
        let polygon = dex_for_network("polygon").unwrap();
        assert_eq!(
            polygon.router,
            "0xa5E0829CaCEd8fFDD4De3c43696c57F7D7A678ff"
        );
        assert_eq!(polygon.wrapped_symbol, "WPOL");
        // USDT DEX harus sama dengan registry token dikenal jaringan itu.
        for dex in DEX_CONFIGS {
            let known = KNOWN_TOKENS
                .iter()
                .find(|t| t.network_id == dex.network_id)
                .unwrap();
            assert_eq!(dex.usdt, known.contract_address, "{}", dex.network_id);
        }
        // Desimal hasil audit on-chain.
        let decimals = |network: &str| {
            KNOWN_TOKENS
                .iter()
                .find(|t| t.network_id == network)
                .unwrap()
                .decimals
        };
        assert_eq!(decimals("bnb"), 18);
        assert_eq!(decimals("ethereum"), 6);
        assert_eq!(decimals("polygon"), 6);
    }

    #[test]
    fn tron_has_no_broken_fallback() {
        assert!(fallback_rpc_urls("tron").is_empty());
        assert_eq!(
            network_by_id("tron").unwrap().default_rpc_url,
            Some("https://api.trongrid.io")
        );
    }
}
