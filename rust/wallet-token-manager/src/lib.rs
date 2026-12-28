//! Custom token manager Phase 1: validasi format kontrak EVM lokal
//! (checksum EIP-55) dan model registry. Metadata on-chain
//! (symbol/decimals/verified) BELUM diambil Phase 1 — ditandai
//! `metadata_status = "unverified"` secara jujur, lookup Phase 3.

use serde::{Deserialize, Serialize};
use wallet_core::{WalletError, WalletResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomToken {
    pub id: i64,
    pub network: String,
    pub contract_address: String,
    pub symbol: Option<String>,
    pub decimals: Option<u8>,
    pub favorite: bool,
    pub verified: bool,
    pub metadata_status: String,
}

/// Validasi pasangan (jaringan, alamat kontrak) untuk token custom.
/// Phase 1 hanya jaringan EVM; jaringan lain ditolak dengan penjelasan,
/// bukan diterima diam-diam.
pub fn validate_custom_token(network: &str, contract_address: &str) -> WalletResult<String> {
    if !wallet_networks::is_evm_network(network) {
        return Err(WalletError::InvalidInput(format!(
            "custom token Phase 1 hanya untuk jaringan EVM (ethereum/bnb/polygon), bukan '{network}'"
        )));
    }
    wallet_evm::validate_evm_address(contract_address)
}

/// Registry in-memory (model logika; persistensi di wallet-storage).
#[derive(Debug, Default)]
pub struct TokenRegistry {
    tokens: Vec<CustomToken>,
    next_id: i64,
}

impl TokenRegistry {
    pub fn new() -> Self {
        Self { tokens: Vec::new(), next_id: 1 }
    }

    pub fn add(&mut self, network: &str, contract_address: &str) -> WalletResult<CustomToken> {
        let checksummed = validate_custom_token(network, contract_address)?;
        if self.tokens.iter().any(|t| {
            t.network == network
                && t.contract_address.eq_ignore_ascii_case(&checksummed)
        }) {
            return Err(WalletError::DuplicateToken(format!(
                "{checksummed} di jaringan {network}"
            )));
        }
        let token = CustomToken {
            id: self.next_id,
            network: network.to_string(),
            contract_address: checksummed,
            symbol: None,
            decimals: None,
            favorite: false,
            verified: false,
            metadata_status: "unverified".to_string(),
        };
        self.next_id += 1;
        self.tokens.push(token.clone());
        Ok(token)
    }

    pub fn remove(&mut self, id: i64) -> WalletResult<()> {
        let before = self.tokens.len();
        self.tokens.retain(|t| t.id != id);
        if self.tokens.len() == before {
            return Err(WalletError::NotFound(format!("token id {id}")));
        }
        Ok(())
    }

    pub fn toggle_favorite(&mut self, id: i64) -> WalletResult<CustomToken> {
        let token = self
            .tokens
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| WalletError::NotFound(format!("token id {id}")))?;
        token.favorite = !token.favorite;
        Ok(token.clone())
    }

    pub fn list(&self) -> Vec<CustomToken> {
        self.tokens.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USDT_BSC: &str = "0x55d398326f99059fF775485246999027B3197955";

    #[test]
    fn add_and_duplicate_detection_case_insensitive() {
        let mut reg = TokenRegistry::new();
        let token = reg.add("bnb", &USDT_BSC.to_lowercase()).unwrap();
        assert_eq!(token.contract_address, USDT_BSC);
        assert!(!token.verified);
        assert_eq!(token.metadata_status, "unverified");
        assert!(matches!(
            reg.add("bnb", USDT_BSC),
            Err(WalletError::DuplicateToken(_))
        ));
        // Kontrak sama di jaringan berbeda adalah token berbeda.
        assert!(reg.add("ethereum", USDT_BSC).is_ok());
    }

    #[test]
    fn favorite_and_remove() {
        let mut reg = TokenRegistry::new();
        let token = reg.add("bnb", USDT_BSC).unwrap();
        assert!(reg.toggle_favorite(token.id).unwrap().favorite);
        assert!(!reg.toggle_favorite(token.id).unwrap().favorite);
        reg.remove(token.id).unwrap();
        assert!(reg.list().is_empty());
        assert!(reg.remove(token.id).is_err());
    }

    #[test]
    fn rejects_non_evm_and_bad_address() {
        let mut reg = TokenRegistry::new();
        assert!(reg.add("bitcoin", USDT_BSC).is_err());
        assert!(reg.add("bnb", "0x123").is_err());
        assert!(reg.add("solana", "HAgk14JpMQLgt6rVgv7cBQFJWFto5Dqxi472uT3DKpqk").is_err());
    }
}
