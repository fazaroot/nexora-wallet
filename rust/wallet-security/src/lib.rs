//! Model penilaian risiko token Phase 1.
//!
//! Pengumpulan data on-chain (mint/blacklist/pausable/ownership/
//! likuiditas/holder/honeypot) adalah Phase 4. Di sini logika
//! kategorinya yang nyata dan teruji, termasuk aturan keras:
//! contract terverifikasi SAJA tidak pernah menghasilkan label aman.

use serde::{Deserialize, Serialize};

pub mod activity;
pub mod signing_guard;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RiskCategory {
    /// Fakta terverifikasi dari sumber, bukan penilaian keamanan.
    VerifiedInformation,
    LowRiskIndicators,
    Warning,
    HighRiskIndicators,
    InsufficientData,
}

impl RiskCategory {
    pub fn label_id(&self) -> &'static str {
        match self {
            RiskCategory::VerifiedInformation => "Verified information",
            RiskCategory::LowRiskIndicators => "Low risk indicators",
            RiskCategory::Warning => "Warning",
            RiskCategory::HighRiskIndicators => "High risk indicators",
            RiskCategory::InsufficientData => "Insufficient data",
        }
    }
}

/// Indikator hasil inspeksi kontrak. `None` = data tidak tersedia,
/// bukan berarti aman.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ContractIndicators {
    pub source_verified: Option<bool>,
    pub has_mint_function: Option<bool>,
    pub has_blacklist_function: Option<bool>,
    pub pausable: Option<bool>,
    pub owner_privileges: Option<bool>,
    pub ownership_renounced: Option<bool>,
    pub liquidity_locked: Option<bool>,
    /// Persentase supply dipegang 10 holder terbesar (0-100).
    pub top10_holder_percent: Option<f64>,
    pub honeypot_indicator: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiskAssessment {
    pub category: RiskCategory,
    pub reasons: Vec<String>,
    pub source: String,
}

pub fn assess(indicators: &ContractIndicators, source: &str) -> RiskAssessment {
    let mut reasons: Vec<String> = Vec::new();
    let mut high = 0u32;
    let mut warn = 0u32;
    let mut known = 0u32;

    let mut check = |value: Option<bool>, bad_reason: &str, is_high: bool, reasons: &mut Vec<String>| {
        if let Some(v) = value {
            known += 1;
            if v {
                if is_high {
                    high += 1;
                } else {
                    warn += 1;
                }
                reasons.push(bad_reason.to_string());
            }
        }
    };

    check(indicators.honeypot_indicator, "Indikator honeypot terdeteksi", true, &mut reasons);
    check(indicators.has_mint_function, "Ada fungsi mint: supply bisa ditambah", false, &mut reasons);
    check(indicators.has_blacklist_function, "Ada fungsi blacklist: alamat bisa diblokir", true, &mut reasons);
    check(indicators.pausable, "Kontrak bisa di-pause oleh pemilik", false, &mut reasons);
    check(indicators.owner_privileges, "Pemilik punya hak istimewa atas kontrak", false, &mut reasons);

    if let Some(verified) = indicators.source_verified {
        known += 1;
        if verified {
            reasons.push(
                "Source contract terverifikasi di explorer; ini informasi, bukan jaminan aman"
                    .to_string(),
            );
        } else {
            warn += 1;
            reasons.push("Source contract tidak terverifikasi".to_string());
        }
    }
    if let Some(renounced) = indicators.ownership_renounced {
        known += 1;
        if !renounced && indicators.owner_privileges == Some(true) {
            reasons.push("Kepemilikan belum dilepas (renounce)".to_string());
        }
    }
    if let Some(locked) = indicators.liquidity_locked {
        known += 1;
        if !locked {
            warn += 1;
            reasons.push("Likuiditas tidak terkunci".to_string());
        }
    }
    if let Some(pct) = indicators.top10_holder_percent {
        known += 1;
        if pct >= 80.0 {
            high += 1;
            reasons.push(format!("10 holder terbesar memegang {pct:.1}% supply"));
        } else if pct >= 50.0 {
            warn += 1;
            reasons.push(format!("Konsentrasi holder tinggi: top-10 {pct:.1}% supply"));
        }
    }

    let category = if known == 0 {
        reasons.push("Belum ada data inspeksi on-chain; jangan anggap aman".to_string());
        RiskCategory::InsufficientData
    } else if high > 0 {
        RiskCategory::HighRiskIndicators
    } else if warn > 0 {
        RiskCategory::Warning
    } else if known < 4 {
        // Data sedikit dan bersih pun belum cukup untuk "low risk".
        reasons.push("Data inspeksi masih terbatas".to_string());
        RiskCategory::InsufficientData
    } else {
        RiskCategory::LowRiskIndicators
    };

    RiskAssessment {
        category,
        reasons,
        source: source.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_source_alone_is_never_safe() {
        let indicators = ContractIndicators {
            source_verified: Some(true),
            ..Default::default()
        };
        let result = assess(&indicators, "unit-test");
        assert_ne!(result.category, RiskCategory::LowRiskIndicators);
        assert_eq!(result.category, RiskCategory::InsufficientData);
    }

    #[test]
    fn no_data_is_insufficient() {
        let result = assess(&ContractIndicators::default(), "unit-test");
        assert_eq!(result.category, RiskCategory::InsufficientData);
        assert!(!result.reasons.is_empty());
    }

    #[test]
    fn honeypot_and_blacklist_are_high_risk() {
        let indicators = ContractIndicators {
            source_verified: Some(true),
            honeypot_indicator: Some(true),
            has_blacklist_function: Some(true),
            ..Default::default()
        };
        assert_eq!(
            assess(&indicators, "unit-test").category,
            RiskCategory::HighRiskIndicators
        );
    }

    #[test]
    fn mint_and_unlocked_liquidity_warn() {
        let indicators = ContractIndicators {
            source_verified: Some(true),
            has_mint_function: Some(true),
            liquidity_locked: Some(false),
            has_blacklist_function: Some(false),
            honeypot_indicator: Some(false),
            ..Default::default()
        };
        assert_eq!(
            assess(&indicators, "unit-test").category,
            RiskCategory::Warning
        );
    }

    #[test]
    fn broad_clean_data_is_low_risk_indicators_not_guarantee() {
        let indicators = ContractIndicators {
            source_verified: Some(true),
            has_mint_function: Some(false),
            has_blacklist_function: Some(false),
            pausable: Some(false),
            owner_privileges: Some(false),
            ownership_renounced: Some(true),
            liquidity_locked: Some(true),
            top10_holder_percent: Some(20.0),
            honeypot_indicator: Some(false),
        };
        let result = assess(&indicators, "unit-test");
        assert_eq!(result.category, RiskCategory::LowRiskIndicators);
        assert_eq!(result.category.label_id(), "Low risk indicators");
    }

    #[test]
    fn holder_concentration_thresholds() {
        let mut indicators = ContractIndicators {
            source_verified: Some(true),
            has_mint_function: Some(false),
            has_blacklist_function: Some(false),
            honeypot_indicator: Some(false),
            top10_holder_percent: Some(90.0),
            ..Default::default()
        };
        assert_eq!(
            assess(&indicators, "t").category,
            RiskCategory::HighRiskIndicators
        );
        indicators.top10_holder_percent = Some(60.0);
        assert_eq!(assess(&indicators, "t").category, RiskCategory::Warning);
    }
}
