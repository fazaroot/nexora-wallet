//! Signing Guard anti-drain (logika murni, tanpa jaringan).
//!
//! Menganalisis permintaan tanda tangan/transaksi dari dApp
//! (WalletConnect) SEBELUM pengguna menyetujui: decode selector
//! approve/transfer/transferFrom/setApprovalForAll/permit/multicall/
//! swap umum, deteksi unlimited approve, blind personal_sign, dan
//! Permit EIP-2612 / Permit2 typed data.
//!
//! Simulasi `eth_call` dilakukan pemanggil (wallet-ffi) lalu hasilnya
//! digabung lewat [`SigningGuard::apply_simulation`]; revert adalah
//! finding keras dan memblokir.
//!
//! Kebijakan `blocked`: hanya pola drain yang tidak punya alasan sah
//! dari dApp (transferFrom dari alamat sendiri, termasuk di dalam
//! multicall), calldata rusak untuk selector dikenal, dan simulasi
//! revert. Pola berbahaya lain (unlimited approve, setApprovalForAll,
//! permit, blind sign) = risiko high/critical dengan `ack_text` yang
//! wajib diakui pengguna secara eksplisit, bukan blokir mutlak —
//! karena sebagian memang dipakai dApp sah (mis. marketplace NFT).
//!
//! Alur internal aplikasi sendiri (`internal = true`): approval exact
//! dan transfer/swap yang dikenali = low dan tidak diblokir; pola
//! unlimited/unknown tetap diperingatkan.

use crate::activity::{cmp_decimal, sub_decimal};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha3::{Digest, Keccak256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GuardRisk {
    Low,
    Medium,
    High,
    Critical,
}

impl GuardRisk {
    pub fn as_str(&self) -> &'static str {
        match self {
            GuardRisk::Low => "low",
            GuardRisk::Medium => "medium",
            GuardRisk::High => "high",
            GuardRisk::Critical => "critical",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardFinding {
    pub code: String,
    pub severity: GuardRisk,
    pub title: String,
    pub detail: String,
    /// Teks pengakuan yang harus dicentang/diketik pengguna sebelum
    /// lanjut. Selalu ada untuk severity high/critical.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ack_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardSummary {
    pub function_name: String,
    /// Contract token yang terlibat (approve/transfer/permit/swap-in).
    pub token: Option<String>,
    pub amount_display: Option<String>,
    pub spender: Option<String>,
    pub to: Option<String>,
    pub native_value_display: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardSimulation {
    /// true = eth_call sukses, false = revert/tidak tersedia,
    /// null = tidak berlaku (personal_sign/typed data).
    pub ok: Option<bool>,
    /// "ok" | "revert" | "unavailable" | "not_applicable" | "not_run"
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revert_reason: Option<String>,
}

impl GuardSimulation {
    pub fn not_applicable() -> Self {
        GuardSimulation { ok: None, status: "not_applicable".into(), revert_reason: None }
    }
    pub fn not_run() -> Self {
        GuardSimulation { ok: None, status: "not_run".into(), revert_reason: None }
    }
    pub fn ok() -> Self {
        GuardSimulation { ok: Some(true), status: "ok".into(), revert_reason: None }
    }
    pub fn revert(reason: String) -> Self {
        GuardSimulation { ok: Some(false), status: "revert".into(), revert_reason: Some(reason) }
    }
    pub fn unavailable(reason: String) -> Self {
        GuardSimulation {
            ok: Some(false),
            status: "unavailable".into(),
            revert_reason: Some(reason),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SigningGuard {
    pub risk: GuardRisk,
    pub findings: Vec<GuardFinding>,
    pub summary: GuardSummary,
    pub simulation: GuardSimulation,
    pub blocked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block_reason: Option<String>,
}

impl SigningGuard {
    fn recompute(&mut self) {
        self.risk = self
            .findings
            .iter()
            .map(|f| f.severity)
            .max()
            .unwrap_or(GuardRisk::Low);
    }

    /// Gabung hasil simulasi eth_call dari pemanggil.
    pub fn apply_simulation(&mut self, simulation: GuardSimulation) {
        match simulation.status.as_str() {
            "revert" => {
                let reason = simulation
                    .revert_reason
                    .clone()
                    .unwrap_or_else(|| "execution reverted".to_string());
                self.findings.push(finding(
                    "simulation_revert",
                    GuardRisk::Critical,
                    "Simulasi transaksi GAGAL (revert)",
                    format!(
                        "eth_call menunjukkan transaksi ini akan gagal di jaringan: {reason}. \
                         Mengirimnya hanya membakar gas. Jangan lanjutkan."
                    ),
                ));
                self.blocked = true;
                self.block_reason = Some(format!("Simulasi revert: {reason}"));
            }
            "unavailable" => {
                self.findings.push(finding(
                    "simulation_unavailable",
                    GuardRisk::Medium,
                    "Simulasi tidak tersedia",
                    "RPC tidak bisa dihubungi untuk simulasi eth_call, jadi hasil transaksi \
                     belum terverifikasi. Periksa jaringan/RPC lalu coba lagi."
                        .to_string(),
                ));
            }
            "ok" => {
                self.findings.push(finding(
                    "simulation_ok",
                    GuardRisk::Low,
                    "Simulasi eth_call berhasil",
                    "Transaksi tidak revert pada state saat ini. Ini bukan jaminan aman: \
                     state bisa berubah sebelum transaksi masuk blok."
                        .to_string(),
                ));
            }
            _ => {}
        }
        self.simulation = simulation;
        self.recompute();
    }
}

#[derive(Debug, Clone)]
pub struct SigningGuardInput {
    /// "transaction" | "personal_sign" | "typed_data"
    pub kind: String,
    /// Alamat sendiri (pemilik wallet sesi), bila diketahui.
    pub from: Option<String>,
    pub to: Option<String>,
    /// Nilai native dalam wei, desimal atau 0x-hex.
    pub value_wei: String,
    /// Calldata 0x-hex (boleh kosong).
    pub data_hex: String,
    pub message: Option<String>,
    pub typed_data: Option<Value>,
    /// Simbol/desimal token di `to` bila diketahui registry lokal.
    pub token_symbol: Option<String>,
    pub token_decimals: Option<u8>,
    pub native_symbol: String,
    /// Chain id jaringan tujuan, untuk cek domain typed data.
    pub chain_id: Option<u64>,
    /// true hanya untuk alur kirim/swap internal aplikasi sendiri.
    pub internal: bool,
    pub now_unix: u64,
}

impl Default for SigningGuardInput {
    fn default() -> Self {
        SigningGuardInput {
            kind: "transaction".into(),
            from: None,
            to: None,
            value_wei: "0".into(),
            data_hex: "0x".into(),
            message: None,
            typed_data: None,
            token_symbol: None,
            token_decimals: None,
            native_symbol: "ETH".into(),
            chain_id: None,
            internal: false,
            now_unix: 0,
        }
    }
}

fn finding(code: &str, severity: GuardRisk, title: &str, detail: String) -> GuardFinding {
    let ack_text = if severity >= GuardRisk::High {
        Some(match code {
            "unlimited_approve" | "unlimited_permit" => {
                "Saya paham spender ini bisa memindahkan token saya TANPA BATAS kapan pun, \
                 termasuk setelah saya menutup dApp ini."
                    .to_string()
            }
            "set_approval_for_all" => {
                "Saya paham operator ini bisa memindahkan SEMUA NFT/token saya di koleksi ini."
                    .to_string()
            }
            "blind_personal_sign" => {
                "Saya paham isi pesan ini tidak terbaca dan tanda tangan saya bisa dipakai \
                 untuk mengotorisasi sesuatu yang tidak saya lihat."
                    .to_string()
            }
            "permit" | "permit2" => {
                "Saya paham tanda tangan permit ini memberi izin memindahkan token saya \
                 tanpa transaksi approve terpisah."
                    .to_string()
            }
            "multicall_approve_and_transfer" => {
                "Saya paham satu transaksi ini berisi approval DAN pemindahan token sekaligus."
                    .to_string()
            }
            _ => "Saya paham risiko ini dan tetap ingin melanjutkan.".to_string(),
        })
    } else {
        None
    };
    GuardFinding {
        code: code.to_string(),
        severity,
        title: title.to_string(),
        detail,
        ack_text,
    }
}

// ------------------------------------------------------------ util hex/ABI

pub fn hex_decode(text: &str) -> Option<Vec<u8>> {
    let stripped = text.trim().strip_prefix("0x").or_else(|| text.trim().strip_prefix("0X")).unwrap_or(text.trim());
    if stripped.is_empty() {
        return Some(Vec::new());
    }
    if stripped.len() % 2 != 0 || !stripped.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = Vec::with_capacity(stripped.len() / 2);
    let bytes = stripped.as_bytes();
    for pair in bytes.chunks(2) {
        let hi = char::from(pair[0]).to_digit(16)? as u8;
        let lo = char::from(pair[1]).to_digit(16)? as u8;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn selector(signature: &str) -> [u8; 4] {
    let hash = Keccak256::digest(signature.as_bytes());
    [hash[0], hash[1], hash[2], hash[3]]
}

fn word(data: &[u8], index: usize) -> Option<&[u8]> {
    let start = 4 + index * 32;
    data.get(start..start + 32)
}

fn word_at(data: &[u8], byte_offset: usize) -> Option<&[u8]> {
    data.get(byte_offset..byte_offset + 32)
}

/// 32 byte big-endian -> string desimal.
pub fn bytes_to_decimal(bytes: &[u8]) -> String {
    let mut digits: Vec<u8> = vec![0];
    for byte in bytes {
        let mut carry = *byte as u32;
        for digit in digits.iter_mut() {
            let value = (*digit as u32) * 256 + carry;
            *digit = (value % 10) as u8;
            carry = value / 10;
        }
        while carry > 0 {
            digits.push((carry % 10) as u8);
            carry /= 10;
        }
    }
    digits.iter().rev().map(|d| char::from_digit(*d as u32, 10).unwrap()).collect()
}

fn word_decimal(data: &[u8], index: usize) -> Option<String> {
    word(data, index).map(bytes_to_decimal)
}

fn word_usize(data: &[u8], index: usize) -> Option<usize> {
    word_decimal(data, index)?.parse().ok()
}

fn eip55(bytes: &[u8]) -> String {
    let lower: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let hash = Keccak256::digest(lower.as_bytes());
    let mut out = String::from("0x");
    for (i, c) in lower.chars().enumerate() {
        let nibble = if i % 2 == 0 { hash[i / 2] >> 4 } else { hash[i / 2] & 0x0f };
        if c.is_ascii_alphabetic() && nibble >= 8 {
            out.push(c.to_ascii_uppercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn word_address(data: &[u8], index: usize) -> Option<String> {
    let w = word(data, index)?;
    Some(eip55(&w[12..32]))
}

fn normalize_address(address: &str) -> String {
    address.trim().to_lowercase()
}

fn is_zero_address(address: &str) -> bool {
    normalize_address(address) == "0x0000000000000000000000000000000000000000"
}

const MAX_U256: &str =
    "115792089237316195423570985008687907853269984665640564039457584007913129639935";
const HALF_U256: &str =
    "57896044618658097711785492504343953926634992332820282019728792003956564819968";
const MAX_U160: &str = "1461501637330902918203684832716283019655932542975";

/// Unlimited = mendekati 2^256-1 (>= 2^255), atau persis max uint160
/// (gaya Permit2). Jumlah exact sebesar itu tidak pernah wajar.
pub fn amount_is_unlimited(amount_decimal: &str) -> bool {
    cmp_decimal(amount_decimal, HALF_U256) != std::cmp::Ordering::Less
        || amount_decimal.trim_start_matches('0') == MAX_U160
}

pub fn format_units_display(raw: &str, decimals: Option<u8>, symbol: Option<&str>) -> String {
    if amount_is_unlimited(raw) {
        return match symbol {
            Some(sym) => format!("Unlimited {sym}"),
            None => "Unlimited".to_string(),
        };
    }
    let Some(decimals) = decimals else {
        return match symbol {
            Some(sym) => format!("{raw} (satuan terkecil {sym})"),
            None => format!("{raw} (satuan terkecil token)"),
        };
    };
    let decimals = decimals as usize;
    let padded = format!("{:0>width$}", raw.trim_start_matches('0'), width = decimals + 1);
    let split = padded.len() - decimals;
    let whole = &padded[..split];
    let fraction = padded[split..].trim_end_matches('0');
    let number = if fraction.is_empty() || decimals == 0 {
        whole.trim_start_matches('0').to_string()
    } else {
        format!("{}.{}", whole.trim_start_matches('0'), fraction)
    };
    let number = if number.is_empty() || number.starts_with('.') {
        format!("0{number}")
    } else {
        number
    };
    match symbol {
        Some(sym) => format!("{number} {sym}"),
        None => number,
    }
}

fn native_value_display(input: &SigningGuardInput) -> String {
    let wei = parse_amount_value(&input.value_wei).unwrap_or_else(|| "0".to_string());
    format_units_display(&wei, Some(18), Some(&input.native_symbol))
}

/// Nilai dari JSON dApp: desimal, 0x-hex, atau angka.
pub fn parse_amount_value(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Some("0".to_string());
    }
    if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        if hex.is_empty() {
            return Some("0".to_string());
        }
        let padded = if hex.len() % 2 == 1 { format!("0{hex}") } else { hex.to_string() };
        return hex_decode(&padded).map(|bytes| bytes_to_decimal(&bytes));
    }
    if trimmed.chars().all(|c| c.is_ascii_digit()) {
        let normalized = trimmed.trim_start_matches('0');
        return Some(if normalized.is_empty() { "0".into() } else { normalized.into() });
    }
    None
}

fn json_amount(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) => parse_amount_value(text),
        Some(Value::Number(number)) => number
            .as_u64()
            .map(|n| n.to_string())
            .or_else(|| number.as_f64().map(|f| format!("{}", f as u128))),
        _ => None,
    }
}

fn json_address(value: Option<&Value>) -> Option<String> {
    value.and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

// ------------------------------------------------------------ calldata

struct CallAnalysis {
    function_name: String,
    token: Option<String>,
    amount_display: Option<String>,
    spender: Option<String>,
    to: Option<String>,
    findings: Vec<GuardFinding>,
    blocked: bool,
    block_reason: Option<String>,
}

impl CallAnalysis {
    fn new(function_name: &str) -> Self {
        CallAnalysis {
            function_name: function_name.to_string(),
            token: None,
            amount_display: None,
            spender: None,
            to: None,
            findings: Vec::new(),
            blocked: false,
            block_reason: None,
        }
    }
    fn malformed(function_name: &str) -> Self {
        let mut analysis = CallAnalysis::new(function_name);
        analysis.findings.push(finding(
            "malformed_calldata",
            GuardRisk::Critical,
            "Calldata rusak / tidak bisa di-decode",
            format!(
                "Fungsi {function_name} dikenali tapi parameternya terpotong/rusak, \
                 jadi isi transaksi tidak bisa diverifikasi. Jangan tanda tangani."
            ),
        ));
        analysis.blocked = true;
        analysis.block_reason = Some("Calldata tidak bisa di-decode".into());
        analysis
    }
}

fn known_signature(data: &[u8]) -> Option<&'static str> {
    const SIGNATURES: &[&str] = &[
        "approve(address,uint256)",
        "increaseAllowance(address,uint256)",
        "decreaseAllowance(address,uint256)",
        "transfer(address,uint256)",
        "transferFrom(address,address,uint256)",
        "setApprovalForAll(address,bool)",
        "permit(address,address,uint256,uint256,uint8,bytes32,bytes32)",
        "multicall(bytes[])",
        "multicall(uint256,bytes[])",
        "multicall(bytes32,bytes[])",
        "aggregate((address,bytes)[])",
        "tryAggregate(bool,(address,bytes)[])",
        "aggregate3((address,bool,bytes)[])",
        "aggregate3Value((address,bool,uint256,bytes)[])",
        "swapExactTokensForTokens(uint256,uint256,address[],address,uint256)",
        "swapTokensForExactTokens(uint256,uint256,address[],address,uint256)",
        "swapExactETHForTokens(uint256,address[],address,uint256)",
        "swapTokensForExactETH(uint256,uint256,address[],address,uint256)",
        "swapExactTokensForETH(uint256,uint256,address[],address,uint256)",
        "swapETHForExactTokens(uint256,address[],address,uint256)",
        "swapExactTokensForTokensSupportingFeeOnTransferTokens(uint256,uint256,address[],address,uint256)",
        "swapExactETHForTokensSupportingFeeOnTransferTokens(uint256,address[],address,uint256)",
        "swapExactTokensForETHSupportingFeeOnTransferTokens(uint256,uint256,address[],address,uint256)",
        "exactInputSingle((address,address,uint24,address,uint256,uint256,uint256,uint160))",
        "exactOutputSingle((address,address,uint24,address,uint256,uint256,uint256,uint160))",
        "exactInput((bytes,address,uint256,uint256,uint256))",
        "exactOutput((bytes,address,uint256,uint256,uint256))",
        "execute(bytes,bytes[])",
        "execute(bytes,bytes[],uint256)",
    ];
    if data.len() < 4 {
        return None;
    }
    SIGNATURES.iter().copied().find(|sig| selector(sig) == data[..4])
}

/// Decode `bytes[]` pada offset relatif terhadap awal parameter
/// (setelah selector). Mengembalikan daftar calldata inner.
fn decode_bytes_array(data: &[u8], offset: usize) -> Option<Vec<Vec<u8>>> {
    let base = 4 + offset;
    let len: usize = bytes_to_decimal(word_at(data, base)?).parse().ok()?;
    if len > 64 {
        return None;
    }
    let mut out = Vec::new();
    for i in 0..len {
        let element_offset: usize =
            bytes_to_decimal(word_at(data, base + 32 + i * 32)?).parse().ok()?;
        let element_base = base + 32 + element_offset;
        let element_len: usize =
            bytes_to_decimal(word_at(data, element_base)?).parse().ok()?;
        if element_len > 1_000_000 {
            return None;
        }
        out.push(data.get(element_base + 32..element_base + 32 + element_len)?.to_vec());
    }
    Some(out)
}

/// Decode array tuple Multicall3: (address,bytes)[] dan variannya.
/// `head_words` = jumlah word sebelum field bytes di tiap tuple
/// (2 untuk aggregate, 3 untuk aggregate3, 4 untuk aggregate3Value).
fn decode_tuple_calls(
    data: &[u8],
    offset: usize,
    head_words: usize,
) -> Option<Vec<(String, String, Vec<u8>)>> {
    let base = 4 + offset;
    let len: usize = bytes_to_decimal(word_at(data, base)?).parse().ok()?;
    if len > 64 {
        return None;
    }
    let mut out = Vec::new();
    for i in 0..len {
        let element_offset: usize =
            bytes_to_decimal(word_at(data, base + 32 + i * 32)?).parse().ok()?;
        let tuple_base = base + 32 + element_offset;
        let target_word = word_at(data, tuple_base)?;
        let target = eip55(&target_word[12..32]);
        // aggregate3Value: word ke-3 adalah value native.
        let value = if head_words == 4 {
            bytes_to_decimal(word_at(data, tuple_base + 64)?)
        } else {
            "0".to_string()
        };
        let bytes_offset: usize =
            bytes_to_decimal(word_at(data, tuple_base + (head_words - 1) * 32)?)
                .parse()
                .ok()?;
        let bytes_base = tuple_base + bytes_offset;
        let bytes_len: usize = bytes_to_decimal(word_at(data, bytes_base)?).parse().ok()?;
        if bytes_len > 1_000_000 {
            return None;
        }
        let inner = data.get(bytes_base + 32..bytes_base + 32 + bytes_len)?.to_vec();
        out.push((target, value, inner));
    }
    Some(out)
}

fn analyze_call(
    input: &SigningGuardInput,
    to: Option<&str>,
    value_wei: &str,
    data: &[u8],
    depth: usize,
) -> CallAnalysis {
    let native_wei = parse_amount_value(value_wei).unwrap_or_else(|| "0".into());
    let has_native = native_wei != "0";
    // Transfer native polos.
    if data.is_empty() {
        let mut analysis = CallAnalysis::new("transfer native");
        analysis.to = to.map(|t| t.to_string());
        analysis.amount_display = Some(format_units_display(
            &native_wei,
            Some(18),
            Some(&input.native_symbol),
        ));
        if has_native && !input.internal {
            analysis.findings.push(finding(
                "native_transfer",
                GuardRisk::Medium,
                "Transfer native diminta dApp",
                format!(
                    "dApp meminta mengirim {} ke {}. Pastikan alamat dan jumlahnya benar.",
                    analysis.amount_display.clone().unwrap_or_default(),
                    to.unwrap_or("(tanpa alamat)")
                ),
            ));
        } else {
            analysis.findings.push(finding(
                "native_transfer",
                GuardRisk::Low,
                "Transfer native",
                "Transaksi transfer native tanpa calldata.".into(),
            ));
        }
        return analysis;
    }
    if data.len() < 4 {
        let mut analysis = CallAnalysis::malformed("calldata pendek");
        analysis.to = to.map(|t| t.to_string());
        return analysis;
    }
    let Some(signature) = known_signature(data) else {
        let mut analysis = CallAnalysis::new(&format!(
            "unknown (0x{})",
            data[..4].iter().map(|b| format!("{b:02x}")).collect::<String>()
        ));
        analysis.token = to.map(|t| t.to_string());
        analysis.to = to.map(|t| t.to_string());
        analysis.findings.push(finding(
            "unknown_function",
            GuardRisk::High,
            "Fungsi kontrak tidak dikenal",
            format!(
                "Selector 0x{} ke {} tidak dikenali Signing Guard, jadi efeknya tidak \
                 bisa diverifikasi. dApp jahat sering menyembunyikan drain di fungsi asing.",
                data[..4].iter().map(|b| format!("{b:02x}")).collect::<String>(),
                to.unwrap_or("(tanpa alamat)")
            ),
        ));
        if has_native {
            analysis.findings.push(finding(
                "unexpected_native_value",
                GuardRisk::High,
                "Ada nilai native ikut terkirim",
                format!(
                    "Transaksi ini juga mengirim {} bersama panggilan fungsi asing.",
                    format_units_display(&native_wei, Some(18), Some(&input.native_symbol))
                ),
            ));
        }
        return analysis;
    };
    let function_name = signature.split('(').next().unwrap_or(signature);
    let mut analysis = CallAnalysis::new(function_name);
    analysis.token = to.map(|t| t.to_string());
    analysis.to = to.map(|t| t.to_string());
    let own = input.from.as_deref().map(normalize_address);
    let token_amount = |raw: &str| {
        format_units_display(raw, input.token_decimals, input.token_symbol.as_deref())
    };

    match signature {
        "approve(address,uint256)"
        | "increaseAllowance(address,uint256)"
        | "decreaseAllowance(address,uint256)" => {
            let (Some(spender), Some(amount)) = (word_address(data, 0), word_decimal(data, 1))
            else {
                return CallAnalysis::malformed(function_name);
            };
            analysis.spender = Some(spender.clone());
            analysis.amount_display = Some(token_amount(&amount));
            if is_zero_address(&spender) {
                analysis.findings.push(finding(
                    "approve_zero_spender",
                    GuardRisk::High,
                    "Approve ke alamat nol",
                    "Spender adalah alamat nol; ini tidak wajar untuk dApp sah.".into(),
                ));
            } else if amount == "0" {
                analysis.findings.push(finding(
                    "revoke_approve",
                    GuardRisk::Low,
                    "Cabut approval (approve 0)",
                    format!("Allowance {spender} diatur ke 0."),
                ));
            } else if amount_is_unlimited(&amount) {
                analysis.findings.push(finding(
                    "unlimited_approve",
                    GuardRisk::Critical,
                    "APPROVAL TANPA BATAS (unlimited)",
                    format!(
                        "Spender {spender} akan bisa memindahkan SELURUH saldo token ini \
                         kapan pun, selamanya, sampai kamu mencabutnya. Ini pola drain \
                         paling umum. dApp sah biasanya hanya meminta jumlah persis."
                    ),
                ));
            } else if input.internal {
                analysis.findings.push(finding(
                    "exact_approve",
                    GuardRisk::Low,
                    "Approval jumlah persis (aplikasi sendiri)",
                    format!(
                        "Approval {} ke {spender} untuk swap internal aplikasi.",
                        token_amount(&amount)
                    ),
                ));
            } else {
                analysis.findings.push(finding(
                    "exact_approve",
                    GuardRisk::Medium,
                    "Approval token ke spender dApp",
                    format!(
                        "Spender {spender} bisa memindahkan sampai {} dari wallet kamu. \
                         Pastikan ini memang dApp dan jumlah yang kamu maksud.",
                        token_amount(&amount)
                    ),
                ));
            }
        }
        "transfer(address,uint256)" => {
            let (Some(recipient), Some(amount)) =
                (word_address(data, 0), word_decimal(data, 1))
            else {
                return CallAnalysis::malformed(function_name);
            };
            analysis.to = Some(recipient.clone());
            analysis.amount_display = Some(token_amount(&amount));
            if is_zero_address(&recipient) {
                analysis.findings.push(finding(
                    "transfer_zero_address",
                    GuardRisk::High,
                    "Transfer token ke alamat nol",
                    "Token yang dikirim ke alamat nol hilang selamanya.".into(),
                ));
            } else if input.internal {
                analysis.findings.push(finding(
                    "token_transfer",
                    GuardRisk::Low,
                    "Transfer token (aplikasi sendiri)",
                    format!("Mengirim {} ke {recipient}.", token_amount(&amount)),
                ));
            } else {
                analysis.findings.push(finding(
                    "token_transfer",
                    GuardRisk::Medium,
                    "Transfer token diminta dApp",
                    format!(
                        "dApp meminta mengirim {} ke {recipient}. Pastikan penerima dan \
                         jumlahnya memang yang kamu maksud.",
                        token_amount(&amount)
                    ),
                ));
            }
        }
        "transferFrom(address,address,uint256)" => {
            let (Some(from_addr), Some(recipient), Some(amount)) = (
                word_address(data, 0),
                word_address(data, 1),
                word_decimal(data, 2),
            ) else {
                return CallAnalysis::malformed(function_name);
            };
            analysis.to = Some(recipient.clone());
            analysis.spender = Some(from_addr.clone());
            analysis.amount_display = Some(token_amount(&amount));
            if own.as_deref() == Some(normalize_address(&from_addr).as_str()) {
                analysis.findings.push(finding(
                    "transfer_from_self",
                    GuardRisk::Critical,
                    "DRAIN: transferFrom dari alamatmu sendiri",
                    format!(
                        "Transaksi ini memindahkan {} DARI alamatmu ke {recipient} lewat \
                         transferFrom. dApp sah tidak pernah perlu meminta ini; ini tanda \
                         tangan drain. Diblokir.",
                        token_amount(&amount)
                    ),
                ));
                analysis.blocked = true;
                analysis.block_reason =
                    Some("transferFrom dari alamat sendiri adalah pola drain".into());
            } else {
                analysis.findings.push(finding(
                    "transfer_from_other",
                    GuardRisk::High,
                    "transferFrom dari alamat lain",
                    format!(
                        "Memindahkan {} dari {from_addr} ke {recipient} memakai allowance. \
                         Ini tidak wajar diminta dApp ke wallet pengguna biasa.",
                        token_amount(&amount)
                    ),
                ));
            }
        }
        "setApprovalForAll(address,bool)" => {
            let (Some(operator), Some(flag_word)) = (word_address(data, 0), word(data, 1))
            else {
                return CallAnalysis::malformed(function_name);
            };
            let approved = flag_word.iter().any(|b| *b != 0);
            analysis.spender = Some(operator.clone());
            if approved {
                analysis.findings.push(finding(
                    "set_approval_for_all",
                    GuardRisk::Critical,
                    "setApprovalForAll: SEMUA NFT/token bisa dipindah operator",
                    format!(
                        "Operator {operator} akan bisa memindahkan SEMUA token/NFT kamu di \
                         kontrak ini kapan pun. Hanya setujui untuk marketplace yang benar-benar \
                         kamu percaya, dan cabut setelah selesai."
                    ),
                ));
            } else {
                analysis.findings.push(finding(
                    "revoke_approval_for_all",
                    GuardRisk::Low,
                    "Cabut setApprovalForAll",
                    format!("Operator {operator} tidak lagi bisa memindahkan token/NFT kamu."),
                ));
            }
        }
        "permit(address,address,uint256,uint256,uint8,bytes32,bytes32)" => {
            let (Some(owner), Some(spender), Some(amount), Some(deadline)) = (
                word_address(data, 0),
                word_address(data, 1),
                word_decimal(data, 2),
                word_decimal(data, 3),
            ) else {
                return CallAnalysis::malformed(function_name);
            };
            analysis.spender = Some(spender.clone());
            analysis.amount_display = Some(token_amount(&amount));
            let unlimited = amount_is_unlimited(&amount);
            analysis.findings.push(finding(
                if unlimited { "unlimited_permit" } else { "permit" },
                if unlimited { GuardRisk::Critical } else { GuardRisk::High },
                if unlimited {
                    "Permit TANPA BATAS (EIP-2612)"
                } else {
                    "Permit EIP-2612"
                },
                format!(
                    "Permit memberi spender {spender} izin memindahkan {} (deadline {deadline}).",
                    token_amount(&amount)
                ),
            ));
            if let Some(own_addr) = &own {
                if normalize_address(&owner) != *own_addr {
                    analysis.findings.push(finding(
                        "permit_owner_mismatch",
                        GuardRisk::High,
                        "Owner permit bukan alamatmu",
                        format!("Permit ini atas nama {owner}, bukan alamat wallet sesi."),
                    ));
                }
            }
        }
        _ if signature.starts_with("multicall") || signature.starts_with("aggregate")
            || signature.starts_with("tryAggregate") =>
        {
            return analyze_multicall(input, to, signature, data, depth);
        }
        _ if signature.starts_with("swap") => {
            return analyze_swap_v2(input, to, value_wei, signature, data);
        }
        _ if signature.starts_with("exactInput") || signature.starts_with("exactOutput") => {
            return analyze_swap_v3(input, to, signature, data);
        }
        _ if signature.starts_with("execute(bytes,bytes[]") => {
            return analyze_universal_router(input, to, data);
        }
        _ => {
            analysis.findings.push(finding(
                "unknown_function",
                GuardRisk::High,
                "Fungsi tidak dianalisis",
                format!("Fungsi {signature} belum dianalisis Signing Guard."),
            ));
        }
    }
    if has_native
        && matches!(
            signature,
            "approve(address,uint256)"
                | "transfer(address,uint256)"
                | "transferFrom(address,address,uint256)"
                | "setApprovalForAll(address,bool)"
        )
    {
        analysis.findings.push(finding(
            "unexpected_native_value",
            GuardRisk::High,
            "Ada nilai native ikut terkirim",
            format!(
                "Fungsi token ini tidak butuh nilai native, tapi transaksi mengirim {} juga.",
                format_units_display(&native_wei, Some(18), Some(&input.native_symbol))
            ),
        ));
    }
    analysis
}

fn analyze_multicall(
    input: &SigningGuardInput,
    to: Option<&str>,
    signature: &str,
    data: &[u8],
    depth: usize,
) -> CallAnalysis {
    let mut analysis = CallAnalysis::new("multicall");
    analysis.token = to.map(|t| t.to_string());
    analysis.to = to.map(|t| t.to_string());
    if depth >= 3 {
        analysis.findings.push(finding(
            "multicall_too_deep",
            GuardRisk::Critical,
            "Multicall bersarang terlalu dalam",
            "Multicall di dalam multicall lebih dari 3 lapis tidak bisa diverifikasi penuh.".into(),
        ));
        analysis.blocked = true;
        analysis.block_reason = Some("Multicall bersarang terlalu dalam".into());
        return analysis;
    }
    // Kumpulkan panggilan inner: (target, value_wei, calldata).
    let inner_calls: Option<Vec<(String, String, Vec<u8>)>> = match signature {
        "multicall(bytes[])" => word_usize(data, 0).and_then(|offset| {
            decode_bytes_array(data, offset).map(|calls| {
                calls
                    .into_iter()
                    .map(|call| (to.unwrap_or_default().to_string(), "0".to_string(), call))
                    .collect()
            })
        }),
        "multicall(uint256,bytes[])" | "multicall(bytes32,bytes[])" => {
            word_usize(data, 1).and_then(|offset| {
                decode_bytes_array(data, offset).map(|calls| {
                    calls
                        .into_iter()
                        .map(|call| (to.unwrap_or_default().to_string(), "0".to_string(), call))
                        .collect()
                })
            })
        }
        "aggregate((address,bytes)[])" => {
            word_usize(data, 0).and_then(|offset| decode_tuple_calls(data, offset, 2))
        }
        "tryAggregate(bool,(address,bytes)[])" => {
            word_usize(data, 1).and_then(|offset| decode_tuple_calls(data, offset, 2))
        }
        "aggregate3((address,bool,bytes)[])" => {
            word_usize(data, 0).and_then(|offset| decode_tuple_calls(data, offset, 3))
        }
        "aggregate3Value((address,bool,uint256,bytes)[])" => {
            word_usize(data, 0).and_then(|offset| decode_tuple_calls(data, offset, 4))
        }
        _ => None,
    };
    let Some(inner_calls) = inner_calls else {
        return CallAnalysis::malformed("multicall");
    };
    analysis.findings.push(finding(
        "multicall",
        GuardRisk::Medium,
        "Multicall: beberapa aksi dalam satu transaksi",
        format!(
            "Transaksi ini menjalankan {} panggilan sekaligus. Periksa tiap aksi di bawah.",
            inner_calls.len()
        ),
    ));
    let mut has_approve = false;
    let mut has_transfer = false;
    for (index, (target, value, inner)) in inner_calls.iter().enumerate() {
        let inner_analysis =
            analyze_call(input, Some(target), value, inner, depth + 1);
        match inner_analysis.function_name.as_str() {
            "approve" | "increaseAllowance" | "setApprovalForAll" | "permit" => {
                has_approve = true;
            }
            "transfer" | "transferFrom" => has_transfer = true,
            _ => {}
        }
        if analysis.spender.is_none() {
            analysis.spender = inner_analysis.spender.clone();
        }
        if analysis.amount_display.is_none() {
            analysis.amount_display = inner_analysis.amount_display.clone();
        }
        if inner_analysis.blocked {
            analysis.blocked = true;
            analysis.block_reason = inner_analysis.block_reason.clone();
        }
        for mut inner_finding in inner_analysis.findings {
            inner_finding.detail = format!(
                "[multicall #{} {} ke {}] {}",
                index + 1,
                inner_analysis.function_name,
                target,
                inner_finding.detail
            );
            // Finding info multicall bersarang tidak perlu dobel.
            if inner_finding.code == "multicall" && depth > 0 {
                continue;
            }
            analysis.findings.push(inner_finding);
        }
    }
    if has_approve && has_transfer {
        analysis.findings.push(finding(
            "multicall_approve_and_transfer",
            GuardRisk::Critical,
            "Multicall berisi APPROVE + TRANSFER sekaligus",
            "Satu tanda tangan memberi approval lalu langsung memindahkan token. \
             Ini pola drain klasik yang menyamar sebagai satu klik swap/klaim."
                .into(),
        ));
    }
    analysis
}

fn decode_address_path(data: &[u8], offset: usize) -> Option<Vec<String>> {
    let base = 4 + offset;
    let len: usize = bytes_to_decimal(word_at(data, base)?).parse().ok()?;
    if len == 0 || len > 16 {
        return None;
    }
    let mut path = Vec::new();
    for i in 0..len {
        let w = word_at(data, base + 32 + i * 32)?;
        path.push(eip55(&w[12..32]));
    }
    Some(path)
}

fn analyze_swap_v2(
    input: &SigningGuardInput,
    to: Option<&str>,
    value_wei: &str,
    signature: &str,
    data: &[u8],
) -> CallAnalysis {
    let function_name = signature.split('(').next().unwrap_or("swap");
    let mut analysis = CallAnalysis::new(function_name);
    analysis.to = to.map(|t| t.to_string());
    let eth_in = signature.starts_with("swapExactETHFor")
        || signature.starts_with("swapETHForExact");
    let exact_out = signature.contains("ForExact");
    let (amount_in, amount_bound, path_offset, recipient, deadline) = if eth_in {
        (
            parse_amount_value(value_wei).unwrap_or_else(|| "0".into()),
            word_decimal(data, 0),
            word_usize(data, 1),
            word_address(data, 2),
            word_decimal(data, 3),
        )
    } else {
        (
            word_decimal(data, 0).unwrap_or_default(),
            word_decimal(data, 1),
            word_usize(data, 2),
            word_address(data, 3),
            word_decimal(data, 4),
        )
    };
    let (Some(amount_bound), Some(path_offset), Some(recipient), Some(deadline)) =
        (amount_bound, path_offset, recipient, deadline)
    else {
        return CallAnalysis::malformed(function_name);
    };
    let Some(path) = decode_address_path(data, path_offset) else {
        return CallAnalysis::malformed(function_name);
    };
    analysis.token = path.first().cloned();
    analysis.to = Some(recipient.clone());
    analysis.amount_display = Some(if eth_in {
        format_units_display(&amount_in, Some(18), Some(&input.native_symbol))
    } else {
        format_units_display(&amount_in, input.token_decimals, input.token_symbol.as_deref())
    });
    analysis.findings.push(finding(
        "swap",
        if input.internal { GuardRisk::Low } else { GuardRisk::Medium },
        "Swap DEX V2",
        format!(
            "Swap {} lewat path {} -> {} (router {}), penerima {recipient}, deadline {deadline}.",
            analysis.amount_display.clone().unwrap_or_default(),
            path.first().cloned().unwrap_or_default(),
            path.last().cloned().unwrap_or_default(),
            to.unwrap_or("-")
        ),
    ));
    if !exact_out && amount_bound == "0" {
        analysis.findings.push(finding(
            "swap_zero_min_out",
            GuardRisk::High,
            "amountOutMin = 0 (tanpa perlindungan slippage)",
            "Swap menerima hasil berapa pun, termasuk hampir nol akibat sandwich/front-run. \
             dApp sah selalu memasang minimum received."
                .into(),
        ));
    }
    if let Some(own) = &input.from {
        if normalize_address(&recipient) != normalize_address(own) {
            analysis.findings.push(finding(
                "swap_recipient_not_self",
                GuardRisk::High,
                "Hasil swap dikirim ke alamat lain",
                format!(
                    "Penerima hasil swap adalah {recipient}, bukan alamatmu. Ini pola drain \
                     menyamar swap."
                ),
            ));
        }
    }
    if let Ok(deadline_unix) = deadline.parse::<u64>() {
        if input.now_unix > 0 && deadline_unix < input.now_unix {
            analysis.findings.push(finding(
                "swap_deadline_expired",
                GuardRisk::Medium,
                "Deadline swap sudah lewat",
                "Transaksi kemungkinan revert karena deadline kedaluwarsa.".into(),
            ));
        }
    }
    analysis
}

fn analyze_swap_v3(
    input: &SigningGuardInput,
    to: Option<&str>,
    signature: &str,
    data: &[u8],
) -> CallAnalysis {
    let function_name = signature.split('(').next().unwrap_or("swap");
    let mut analysis = CallAnalysis::new(function_name);
    analysis.to = to.map(|t| t.to_string());
    if signature.contains("Single") {
        // Tuple statis: tokenIn, tokenOut, fee, recipient, deadline,
        // amountIn/Out, amountOutMinimum/InMaximum, sqrtPriceLimit.
        let (Some(token_in), Some(recipient), Some(amount), Some(bound)) = (
            word_address(data, 0),
            word_address(data, 3),
            word_decimal(data, 5),
            word_decimal(data, 6),
        ) else {
            return CallAnalysis::malformed(function_name);
        };
        analysis.token = Some(token_in);
        analysis.to = Some(recipient.clone());
        analysis.amount_display = Some(format_units_display(
            &amount,
            input.token_decimals,
            input.token_symbol.as_deref(),
        ));
        analysis.findings.push(finding(
            "swap",
            if input.internal { GuardRisk::Low } else { GuardRisk::Medium },
            "Swap DEX V3 (exactInput/OutputSingle)",
            format!("Swap {} dengan penerima {recipient}.", analysis.amount_display.clone().unwrap_or_default()),
        ));
        if signature.starts_with("exactInput") && bound == "0" {
            analysis.findings.push(finding(
                "swap_zero_min_out",
                GuardRisk::High,
                "amountOutMinimum = 0 (tanpa perlindungan slippage)",
                "Swap menerima hasil berapa pun. dApp sah selalu memasang minimum received.".into(),
            ));
        }
        if let Some(own) = &input.from {
            if normalize_address(&recipient) != normalize_address(own) {
                analysis.findings.push(finding(
                    "swap_recipient_not_self",
                    GuardRisk::High,
                    "Hasil swap dikirim ke alamat lain",
                    format!("Penerima hasil swap adalah {recipient}, bukan alamatmu."),
                ));
            }
        }
    } else {
        // exactInput((bytes,address,uint256,uint256,uint256)):
        // offset path, recipient, deadline, amountIn, amountOutMinimum.
        let (Some(recipient), Some(amount), Some(bound)) = (
            word_address(data, 1),
            word_decimal(data, 3),
            word_decimal(data, 4),
        ) else {
            return CallAnalysis::malformed(function_name);
        };
        analysis.to = Some(recipient.clone());
        analysis.amount_display = Some(format_units_display(
            &amount,
            input.token_decimals,
            input.token_symbol.as_deref(),
        ));
        analysis.findings.push(finding(
            "swap",
            GuardRisk::Medium,
            "Swap DEX V3 (exactInput/Output)",
            format!(
                "Swap {} dengan penerima {recipient}; path token ter-encode dalam bytes.",
                analysis.amount_display.clone().unwrap_or_default()
            ),
        ));
        if signature.starts_with("exactInput") && bound == "0" {
            analysis.findings.push(finding(
                "swap_zero_min_out",
                GuardRisk::High,
                "amountOutMinimum = 0 (tanpa perlindungan slippage)",
                "Swap menerima hasil berapa pun. dApp sah selalu memasang minimum received.".into(),
            ));
        }
        if let Some(own) = &input.from {
            if normalize_address(&recipient) != normalize_address(own) {
                analysis.findings.push(finding(
                    "swap_recipient_not_self",
                    GuardRisk::High,
                    "Hasil swap dikirim ke alamat lain",
                    format!("Penerima hasil swap adalah {recipient}, bukan alamatmu."),
                ));
            }
        }
    }
    analysis
}

fn analyze_universal_router(
    input: &SigningGuardInput,
    to: Option<&str>,
    data: &[u8],
) -> CallAnalysis {
    let mut analysis = CallAnalysis::new("execute (Universal Router)");
    analysis.token = to.map(|t| t.to_string());
    analysis.to = to.map(|t| t.to_string());
    // execute(bytes commands, bytes[] inputs[, uint256 deadline])
    let Some(commands_offset) = word_usize(data, 0) else {
        return CallAnalysis::malformed("execute");
    };
    let commands_base = 4 + commands_offset;
    let Some(commands_len_word) = word_at(data, commands_base) else {
        return CallAnalysis::malformed("execute");
    };
    let Ok(commands_len) = bytes_to_decimal(commands_len_word).parse::<usize>() else {
        return CallAnalysis::malformed("execute");
    };
    if commands_len > 64 {
        return CallAnalysis::malformed("execute");
    }
    let Some(commands) = data.get(commands_base + 32..commands_base + 32 + commands_len) else {
        return CallAnalysis::malformed("execute");
    };
    analysis.findings.push(finding(
        "universal_router_execute",
        GuardRisk::Medium,
        "Universal Router execute",
        format!(
            "Transaksi menjalankan {} perintah Universal Router sekaligus.",
            commands.len()
        ),
    ));
    for command in commands {
        // Bit 0x80 = allow-revert; perintah di 6 bit bawah.
        match command & 0x3f {
            0x0a | 0x03 => analysis.findings.push(finding(
                "permit2",
                GuardRisk::Critical,
                "Berisi Permit2 permit",
                "Di dalam execute ada perintah Permit2 yang memberi izin spender memindahkan \
                 tokenmu. Periksa spender dan jumlahnya di dApp sebelum menyetujui."
                    .into(),
            )),
            0x02 | 0x0d => analysis.findings.push(finding(
                "permit2_transfer_from",
                GuardRisk::Critical,
                "Berisi Permit2 transferFrom",
                "Di dalam execute ada perintah memindahkan token dari walletmu lewat Permit2.".into(),
            )),
            0x05 => analysis.findings.push(finding(
                "universal_router_transfer",
                GuardRisk::High,
                "Berisi perintah TRANSFER",
                "Di dalam execute ada perintah transfer token/native ke alamat tertentu.".into(),
            )),
            0x04 => analysis.findings.push(finding(
                "universal_router_sweep",
                GuardRisk::High,
                "Berisi perintah SWEEP",
                "SWEEP mengirim seluruh saldo token/native router ke penerima; pastikan \
                 penerimanya alamatmu."
                    .into(),
            )),
            0x00 | 0x01 | 0x08 | 0x09 => {}
            other => analysis.findings.push(finding(
                "universal_router_unknown_command",
                GuardRisk::High,
                "Perintah Universal Router tidak dikenal",
                format!("Command 0x{other:02x} tidak dikenali Signing Guard."),
            )),
        }
    }
    let _ = input;
    analysis
}

// ------------------------------------------------------------ personal_sign

fn analyze_personal_sign(input: &SigningGuardInput) -> SigningGuard {
    let message = input.message.clone().unwrap_or_default();
    let trimmed = message.trim();
    let mut findings = Vec::new();
    // Blind sign: pesan berupa hex/hash, bukan teks yang bisa dibaca.
    let hex_body = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"));
    let blind = match hex_body {
        Some(body) if !body.is_empty() && body.chars().all(|c| c.is_ascii_hexdigit()) => {
            match hex_decode(trimmed) {
                // Hex yang ter-decode jadi teks UTF-8 terbaca = bukan blind.
                Some(bytes) => {
                    let text = String::from_utf8(bytes).unwrap_or_default();
                    text.is_empty()
                        || text.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
                }
                None => true,
            }
        }
        _ => {
            // Hash 64 hex tanpa 0x juga blind.
            trimmed.len() == 64 && trimmed.chars().all(|c| c.is_ascii_hexdigit())
        }
    };
    if trimmed.is_empty() {
        findings.push(finding(
            "empty_personal_sign",
            GuardRisk::Medium,
            "Pesan tanda tangan kosong",
            "dApp meminta tanda tangan atas pesan kosong; tidak jelas untuk apa.".into(),
        ));
    } else if blind {
        findings.push(finding(
            "blind_personal_sign",
            GuardRisk::Critical,
            "BLIND SIGN: pesan berupa hash/hex tak terbaca",
            "Kamu diminta menandatangani hash/hex yang isinya tidak bisa dibaca. \
             Tanda tangan seperti ini bisa berupa izin permit/transfer yang disamarkan. \
             dApp sah untuk login memakai teks terbaca (mis. SIWE)."
                .into(),
        ));
    } else {
        findings.push(finding(
            "personal_sign_text",
            GuardRisk::Low,
            "Tanda tangan pesan teks",
            "Pesan berupa teks terbaca. Baca isinya sebelum menyetujui; tanda tangan \
             login tidak memindahkan aset, tapi jangan tanda tangani teks yang menyebut \
             izin/transfer yang tidak kamu maksud."
                .into(),
        ));
        let lower = trimmed.to_lowercase();
        if lower.contains("permit") || lower.contains("approve") || lower.contains("transfer") {
            findings.push(finding(
                "personal_sign_mentions_transfer",
                GuardRisk::Medium,
                "Teks menyebut permit/approve/transfer",
                "Pesan teks ini menyebut izin/pemindahan. Pastikan konteksnya benar.".into(),
            ));
        }
    }
    let mut guard = SigningGuard {
        risk: GuardRisk::Low,
        findings,
        summary: GuardSummary {
            function_name: "personal_sign".into(),
            token: None,
            amount_display: None,
            spender: None,
            to: None,
            native_value_display: native_value_display(input),
        },
        simulation: GuardSimulation::not_applicable(),
        blocked: false,
        block_reason: None,
    };
    guard.recompute();
    guard
}

// ------------------------------------------------------------ typed data

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermitInfo {
    /// Token yang diizinkan (verifyingContract EIP-2612 / details.token Permit2).
    pub token: Option<String>,
    pub spender: Option<String>,
    pub amount_raw: Option<String>,
    pub deadline: Option<String>,
    pub kind: String,
}

/// Ekstrak info permit dari typed data (EIP-2612 + Permit2), untuk
/// guard dan untuk pencatatan approval setelah tanda tangan.
pub fn extract_permits(typed_data: &Value) -> Vec<PermitInfo> {
    let primary = typed_data
        .get("primaryType")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let message = typed_data.get("message").cloned().unwrap_or(Value::Null);
    let verifying = json_address(
        typed_data.get("domain").and_then(|d| d.get("verifyingContract")),
    );
    let spender = json_address(message.get("spender"));
    match primary {
        "Permit" => vec![PermitInfo {
            token: verifying,
            spender,
            amount_raw: json_amount(message.get("value").or_else(|| message.get("amount"))),
            deadline: json_amount(message.get("deadline")),
            kind: "EIP-2612 Permit".into(),
        }],
        "PermitSingle" => {
            let details = message.get("details").cloned().unwrap_or(Value::Null);
            vec![PermitInfo {
                token: json_address(details.get("token")),
                spender,
                amount_raw: json_amount(details.get("amount")),
                deadline: json_amount(message.get("sigDeadline")),
                kind: "Permit2 PermitSingle".into(),
            }]
        }
        "PermitBatch" => {
            let mut out = Vec::new();
            if let Some(details_list) = message.get("details").and_then(|v| v.as_array()) {
                for details in details_list {
                    out.push(PermitInfo {
                        token: json_address(details.get("token")),
                        spender: spender.clone(),
                        amount_raw: json_amount(details.get("amount")),
                        deadline: json_amount(message.get("sigDeadline")),
                        kind: "Permit2 PermitBatch".into(),
                    });
                }
            }
            if out.is_empty() {
                out.push(PermitInfo {
                    token: verifying,
                    spender,
                    amount_raw: None,
                    deadline: json_amount(message.get("sigDeadline")),
                    kind: "Permit2 PermitBatch".into(),
                });
            }
            out
        }
        "PermitTransferFrom" | "PermitBatchTransferFrom" => {
            let mut out = Vec::new();
            let permitted = message.get("permitted").cloned().unwrap_or(Value::Null);
            let entries: Vec<Value> = match &permitted {
                Value::Array(list) => list.clone(),
                Value::Object(_) => vec![permitted],
                _ => vec![],
            };
            for entry in entries {
                out.push(PermitInfo {
                    token: json_address(entry.get("token")),
                    spender: spender.clone(),
                    amount_raw: json_amount(entry.get("amount")),
                    deadline: json_amount(message.get("deadline")),
                    kind: format!("Permit2 {primary}"),
                });
            }
            if out.is_empty() {
                out.push(PermitInfo {
                    token: verifying,
                    spender,
                    amount_raw: None,
                    deadline: json_amount(message.get("deadline")),
                    kind: format!("Permit2 {primary}"),
                });
            }
            out
        }
        _ => vec![],
    }
}

fn analyze_typed_data(input: &SigningGuardInput) -> SigningGuard {
    let typed_data = input.typed_data.clone().unwrap_or(Value::Null);
    let primary = typed_data
        .get("primaryType")
        .and_then(|v| v.as_str())
        .unwrap_or("(tanpa primaryType)")
        .to_string();
    let domain = typed_data.get("domain").cloned().unwrap_or(Value::Null);
    let verifying = json_address(domain.get("verifyingContract"));
    let message = typed_data.get("message").cloned().unwrap_or(Value::Null);
    let mut findings = Vec::new();
    let mut summary = GuardSummary {
        function_name: primary.clone(),
        token: verifying.clone(),
        amount_display: None,
        spender: None,
        to: None,
        native_value_display: native_value_display(input),
    };

    // Domain chainId tidak cocok dengan jaringan tujuan.
    if let (Some(expected), Some(actual)) = (
        input.chain_id,
        domain.get("chainId").and_then(|v| {
            v.as_u64().or_else(|| v.as_str().and_then(|s| parse_amount_value(s)).and_then(|s| s.parse().ok()))
        }),
    ) {
        if expected != actual {
            findings.push(finding(
                "typed_data_chain_mismatch",
                GuardRisk::High,
                "chainId typed data tidak cocok",
                format!(
                    "Domain typed data untuk chain {actual}, tapi jaringan tujuan chain {expected}. \
                     Tanda tangan bisa dipakai ulang di jaringan lain."
                ),
            ));
        }
    }

    let permits = extract_permits(&typed_data);
    if !permits.is_empty() {
        for permit in &permits {
            let amount = permit.amount_raw.clone().unwrap_or_default();
            let unlimited = !amount.is_empty() && amount_is_unlimited(&amount);
            let amount_display = if amount.is_empty() {
                "jumlah tidak terbaca".to_string()
            } else {
                format_units_display(&amount, input.token_decimals, input.token_symbol.as_deref())
            };
            if summary.spender.is_none() {
                summary.spender = permit.spender.clone();
            }
            if summary.token.is_none() || permit.kind.starts_with("Permit2") {
                if let Some(token) = &permit.token {
                    summary.token = Some(token.clone());
                }
            }
            if summary.amount_display.is_none() {
                summary.amount_display = Some(amount_display.clone());
            }
            findings.push(finding(
                if unlimited { "unlimited_permit" } else { "permit" },
                if unlimited { GuardRisk::Critical } else { GuardRisk::High },
                &format!(
                    "{}{}",
                    permit.kind,
                    if unlimited { " TANPA BATAS" } else { "" }
                ),
                format!(
                    "Tanda tangan ini memberi spender {} izin memindahkan {} dari token {} \
                     (deadline {}), tanpa transaksi approve terpisah. Siapa pun yang memegang \
                     tanda tangan ini bisa menjalankannya.",
                    permit.spender.as_deref().unwrap_or("(tidak terbaca)"),
                    amount_display,
                    permit.token.as_deref().unwrap_or("(tidak terbaca)"),
                    permit.deadline.as_deref().unwrap_or("-")
                ),
            ));
            if let Some(deadline) = permit
                .deadline
                .as_deref()
                .and_then(|d| d.parse::<u64>().ok())
            {
                if input.now_unix > 0 && deadline < input.now_unix {
                    findings.push(finding(
                        "permit_deadline_expired",
                        GuardRisk::Medium,
                        "Deadline permit sudah lewat",
                        "Permit kedaluwarsa; tanda tangan tidak berguna dan patut dicurigai.".into(),
                    ));
                } else if input.now_unix > 0 && deadline > input.now_unix + 30 * 24 * 3600 {
                    findings.push(finding(
                        "permit_deadline_long",
                        GuardRisk::Medium,
                        "Deadline permit sangat lama",
                        "Izin berlaku lebih dari 30 hari; spender bisa memakainya kapan pun \
                         dalam rentang itu."
                            .into(),
                    ));
                }
            }
        }
        // Owner permit bukan alamat sendiri.
        if let (Some(owner), Some(own)) = (json_address(message.get("owner")), &input.from) {
            if normalize_address(&owner) != normalize_address(own) {
                findings.push(finding(
                    "permit_owner_mismatch",
                    GuardRisk::High,
                    "Owner permit bukan alamatmu",
                    format!("Permit atas nama {owner}, bukan alamat wallet sesi."),
                ));
            }
        }
    } else if primary.to_lowercase().contains("permit") {
        findings.push(finding(
            "permit_unrecognized",
            GuardRisk::Critical,
            "Permit dengan struktur tidak dikenal",
            format!(
                "primaryType '{primary}' menyebut permit tapi strukturnya tidak dikenali, \
                 jadi spender/jumlah tidak bisa diverifikasi."
            ),
        ));
    } else {
        // Typed data generik: cari field spender/amount yang mencurigakan.
        let has_spender = message.get("spender").is_some();
        let has_amount = message.get("value").is_some() || message.get("amount").is_some();
        if has_spender && has_amount {
            summary.spender = json_address(message.get("spender"));
            findings.push(finding(
                "typed_data_spender_amount",
                GuardRisk::High,
                "Typed data berisi spender + jumlah",
                "Struktur ini menyerupai izin pemindahan token walau primaryType-nya \
                 bukan Permit. Periksa isi lengkapnya di dApp."
                    .into(),
            ));
        } else {
            findings.push(finding(
                "typed_data_generic",
                GuardRisk::Medium,
                "Typed data (EIP-712)",
                format!(
                    "Tanda tangan typed data '{primary}' untuk kontrak {}. Baca field-nya \
                     sebelum menyetujui; tanda tangan EIP-712 bisa berupa otorisasi on-chain.",
                    verifying.as_deref().unwrap_or("(tanpa verifyingContract)")
                ),
            ));
        }
    }

    let mut guard = SigningGuard {
        risk: GuardRisk::Low,
        findings,
        summary,
        simulation: GuardSimulation::not_applicable(),
        blocked: false,
        block_reason: None,
    };
    guard.recompute();
    guard
}

// ------------------------------------------------------------ pintu masuk

/// Analisis utama. Simulasi eth_call digabung terpisah oleh pemanggil.
pub fn analyze_signing(input: &SigningGuardInput) -> SigningGuard {
    match input.kind.as_str() {
        "personal_sign" => analyze_personal_sign(input),
        "typed_data" => analyze_typed_data(input),
        _ => {
            let data = hex_decode(&input.data_hex).unwrap_or_default();
            let data_invalid = !input.data_hex.trim().is_empty()
                && input.data_hex.trim() != "0x"
                && hex_decode(&input.data_hex).is_none();
            let analysis = if data_invalid {
                CallAnalysis::malformed("calldata bukan hex")
            } else {
                analyze_call(input, input.to.as_deref(), &input.value_wei, &data, 0)
            };
            let mut guard = SigningGuard {
                risk: GuardRisk::Low,
                findings: analysis.findings,
                summary: GuardSummary {
                    function_name: analysis.function_name,
                    token: analysis.token,
                    amount_display: analysis.amount_display,
                    spender: analysis.spender,
                    to: analysis.to,
                    native_value_display: native_value_display(input),
                },
                simulation: GuardSimulation::not_run(),
                blocked: analysis.blocked,
                block_reason: analysis.block_reason,
            };
            guard.recompute();
            guard
        }
    }
}

/// Decode approve/setApprovalForAll tingkat atas untuk pencatatan
/// approval setelah eksekusi WalletConnect.
/// Mengembalikan (spender, amount_raw) — setApprovalForAll true
/// dicatat sebagai amount max u256, false sebagai 0.
pub fn decode_approval_calldata(data_hex: &str) -> Option<(String, String)> {
    let data = hex_decode(data_hex)?;
    let signature = known_signature(&data)?;
    match signature {
        "approve(address,uint256)" | "increaseAllowance(address,uint256)" => {
            Some((word_address(&data, 0)?, word_decimal(&data, 1)?))
        }
        "setApprovalForAll(address,bool)" => {
            let operator = word_address(&data, 0)?;
            let approved = word(&data, 1)?.iter().any(|b| *b != 0);
            Some((
                operator,
                if approved { MAX_U256.to_string() } else { "0".to_string() },
            ))
        }
        _ => None,
    }
}

/// Sisa allowance kasar untuk cek unlimited di UI/test.
pub fn allowance_is_unlimited(amount_decimal: &str) -> bool {
    amount_is_unlimited(amount_decimal)
}

pub fn decimal_sub(a: &str, b: &str) -> Option<String> {
    sub_decimal(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const OWN: &str = "0x9858EfFD232B4033E47d90003D41EC34EcaEda94";
    const SPENDER: &str = "0x10ED43C718714eb63d5aA57B78B54704E256024E";
    const TOKEN: &str = "0x55d398326f99059fF775485246999027B3197955";
    const ATTACKER: &str = "0x1111111111111111111111111111111111111111";

    fn addr_word(address: &str) -> String {
        format!("{:0>64}", &address[2..].to_lowercase())
    }
    fn uint_word(value: u128) -> String {
        format!("{value:064x}")
    }
    fn max_word() -> String {
        "f".repeat(64)
    }
    fn calldata(signature: &str, words: &[String]) -> String {
        let sel = selector(signature);
        format!(
            "0x{}{}",
            sel.iter().map(|b| format!("{b:02x}")).collect::<String>(),
            words.concat()
        )
    }
    fn tx_input(data_hex: String) -> SigningGuardInput {
        SigningGuardInput {
            kind: "transaction".into(),
            from: Some(OWN.into()),
            to: Some(TOKEN.into()),
            data_hex,
            token_symbol: Some("USDT".into()),
            token_decimals: Some(18),
            native_symbol: "BNB".into(),
            now_unix: 1_800_000_000,
            ..Default::default()
        }
    }
    fn codes(guard: &SigningGuard) -> Vec<&str> {
        guard.findings.iter().map(|f| f.code.as_str()).collect()
    }

    #[test]
    fn unlimited_approve_critical_with_ack_exact_medium_internal_low() {
        let data = calldata("approve(address,uint256)", &[addr_word(SPENDER), max_word()]);
        let guard = analyze_signing(&tx_input(data.clone()));
        assert_eq!(guard.risk, GuardRisk::Critical);
        assert!(codes(&guard).contains(&"unlimited_approve"));
        assert!(!guard.blocked, "unlimited = ack keras, bukan blokir mutlak");
        assert_eq!(guard.summary.function_name, "approve");
        assert_eq!(guard.summary.spender.as_deref(), Some(SPENDER));
        assert_eq!(guard.summary.amount_display.as_deref(), Some("Unlimited USDT"));
        let finding = guard.findings.iter().find(|f| f.code == "unlimited_approve").unwrap();
        assert!(finding.ack_text.as_ref().unwrap().contains("TANPA BATAS"));
        // Mendekati max (2^255) juga unlimited.
        let near_max = calldata(
            "approve(address,uint256)",
            &[addr_word(SPENDER), format!("8{}", "0".repeat(63))],
        );
        assert_eq!(analyze_signing(&tx_input(near_max)).risk, GuardRisk::Critical);
        // Exact amount dari dApp = medium; internal aplikasi = low.
        let exact = calldata(
            "approve(address,uint256)",
            &[addr_word(SPENDER), uint_word(1_000_000_000_000_000_000)],
        );
        let guard = analyze_signing(&tx_input(exact.clone()));
        assert_eq!(guard.risk, GuardRisk::Medium);
        assert_eq!(guard.summary.amount_display.as_deref(), Some("1 USDT"));
        let mut internal = tx_input(exact);
        internal.internal = true;
        assert_eq!(analyze_signing(&internal).risk, GuardRisk::Low);
        // Approve 0 = revoke low.
        let revoke = calldata("approve(address,uint256)", &[addr_word(SPENDER), uint_word(0)]);
        assert_eq!(analyze_signing(&tx_input(revoke)).risk, GuardRisk::Low);
        // Decode untuk pencatatan approval.
        let (spender, amount) = decode_approval_calldata(&data).unwrap();
        assert_eq!(spender, SPENDER);
        assert_eq!(amount, MAX_U256);
    }

    #[test]
    fn transfer_and_transfer_from_self_blocked() {
        let transfer = calldata(
            "transfer(address,uint256)",
            &[addr_word(ATTACKER), uint_word(5_000_000_000_000_000_000)],
        );
        let guard = analyze_signing(&tx_input(transfer));
        assert_eq!(guard.risk, GuardRisk::Medium);
        assert_eq!(guard.summary.to.as_deref(), Some(ATTACKER));
        assert_eq!(guard.summary.amount_display.as_deref(), Some("5 USDT"));

        let drain = calldata(
            "transferFrom(address,address,uint256)",
            &[addr_word(OWN), addr_word(ATTACKER), uint_word(5_000_000_000_000_000_000)],
        );
        let guard = analyze_signing(&tx_input(drain));
        assert_eq!(guard.risk, GuardRisk::Critical);
        assert!(guard.blocked);
        assert!(codes(&guard).contains(&"transfer_from_self"));
    }

    #[test]
    fn set_approval_for_all_true_critical_false_low() {
        let on = calldata("setApprovalForAll(address,bool)", &[addr_word(SPENDER), uint_word(1)]);
        let guard = analyze_signing(&tx_input(on.clone()));
        assert_eq!(guard.risk, GuardRisk::Critical);
        assert!(codes(&guard).contains(&"set_approval_for_all"));
        assert_eq!(decode_approval_calldata(&on).unwrap().1, MAX_U256);
        let off = calldata("setApprovalForAll(address,bool)", &[addr_word(SPENDER), uint_word(0)]);
        assert_eq!(analyze_signing(&tx_input(off)).risk, GuardRisk::Low);
    }

    fn bytes_array(calls: &[String]) -> Vec<String> {
        // offset + len + offsets + (len+data padded) per call, sebagai word hex.
        let mut words = vec![uint_word(32), uint_word(calls.len() as u128)];
        let mut offset = calls.len() * 32;
        let mut bodies: Vec<String> = Vec::new();
        for call in calls {
            let body = &call[2..];
            words.push(uint_word(offset as u128));
            let padded_len = (body.len() / 2).div_ceil(32) * 32;
            bodies.push(format!(
                "{}{:0<width$}",
                uint_word((body.len() / 2) as u128),
                body,
                width = padded_len * 2
            ));
            offset += 32 + padded_len;
        }
        words.extend(bodies);
        words
    }

    #[test]
    fn multicall_approve_plus_transfer_critical_and_inner_drain_blocked() {
        let approve = calldata("approve(address,uint256)", &[addr_word(SPENDER), max_word()]);
        let transfer = calldata(
            "transfer(address,uint256)",
            &[addr_word(ATTACKER), uint_word(1_000_000)],
        );
        let data = calldata("multicall(bytes[])", &bytes_array(&[approve, transfer]));
        let guard = analyze_signing(&tx_input(data));
        assert_eq!(guard.summary.function_name, "multicall");
        assert_eq!(guard.risk, GuardRisk::Critical);
        assert!(codes(&guard).contains(&"multicall_approve_and_transfer"));
        assert!(codes(&guard).contains(&"unlimited_approve"));

        // Multicall berisi transferFrom dari sendiri = diblokir.
        let drain = calldata(
            "transferFrom(address,address,uint256)",
            &[addr_word(OWN), addr_word(ATTACKER), uint_word(1)],
        );
        let data = calldata("multicall(bytes[])", &bytes_array(&[drain]));
        let guard = analyze_signing(&tx_input(data));
        assert!(guard.blocked);
        assert!(codes(&guard).contains(&"transfer_from_self"));
    }

    #[test]
    fn swap_v2_recipient_and_zero_min_out() {
        // swapExactTokensForTokens(amountIn, amountOutMin, path, to, deadline)
        let path_offset = uint_word(160);
        let mut words = vec![
            uint_word(1_000_000_000_000_000_000),
            uint_word(0),
            path_offset,
            addr_word(ATTACKER),
            uint_word(1_900_000_000),
            uint_word(2),
            addr_word(TOKEN),
            addr_word(SPENDER),
        ];
        let data = calldata(
            "swapExactTokensForTokens(uint256,uint256,address[],address,uint256)",
            &words,
        );
        let guard = analyze_signing(&tx_input(data));
        assert_eq!(guard.risk, GuardRisk::High);
        assert!(codes(&guard).contains(&"swap_zero_min_out"));
        assert!(codes(&guard).contains(&"swap_recipient_not_self"));
        // Swap sah: penerima sendiri + min out > 0 = medium (dApp) / low internal.
        words[1] = uint_word(900_000_000_000_000_000);
        words[3] = addr_word(OWN);
        let data = calldata(
            "swapExactTokensForTokens(uint256,uint256,address[],address,uint256)",
            &words,
        );
        assert_eq!(analyze_signing(&tx_input(data.clone())).risk, GuardRisk::Medium);
        let mut internal = tx_input(data);
        internal.internal = true;
        assert_eq!(analyze_signing(&internal).risk, GuardRisk::Low);
    }

    #[test]
    fn unknown_selector_and_malformed_blocked() {
        let guard = analyze_signing(&tx_input("0xdeadbeef".into()));
        assert_eq!(guard.risk, GuardRisk::High);
        assert!(codes(&guard).contains(&"unknown_function"));
        // approve terpotong: diblokir.
        let truncated = calldata("approve(address,uint256)", &[addr_word(SPENDER)]);
        let guard = analyze_signing(&tx_input(truncated));
        assert!(guard.blocked);
        assert!(codes(&guard).contains(&"malformed_calldata"));
    }

    #[test]
    fn blind_personal_sign_vs_text() {
        let mut input = tx_input("0x".into());
        input.kind = "personal_sign".into();
        input.message = Some(format!("0x{}", "ab".repeat(32)));
        let guard = analyze_signing(&input);
        assert_eq!(guard.risk, GuardRisk::Critical);
        assert!(codes(&guard).contains(&"blind_personal_sign"));
        assert_eq!(guard.simulation.status, "not_applicable");

        input.message = Some("Login ke contoh dApp\nNonce: 123".into());
        let guard = analyze_signing(&input);
        assert_eq!(guard.risk, GuardRisk::Low);
        // Hex yang ter-decode teks terbaca bukan blind.
        input.message = Some("0x48616c6f".into()); // "Halo"
        assert_eq!(analyze_signing(&input).risk, GuardRisk::Low);
    }

    #[test]
    fn permit_eip2612_typed_data_decode() {
        let mut input = tx_input("0x".into());
        input.kind = "typed_data".into();
        input.chain_id = Some(56);
        input.typed_data = Some(json!({
            "primaryType": "Permit",
            "domain": { "name": "Tether USD", "version": "1", "chainId": 56,
                        "verifyingContract": TOKEN },
            "message": { "owner": OWN, "spender": SPENDER,
                         "value": MAX_U256, "nonce": 0, "deadline": 1900000000 }
        }));
        let guard = analyze_signing(&input);
        assert_eq!(guard.risk, GuardRisk::Critical);
        assert!(codes(&guard).contains(&"unlimited_permit"));
        assert_eq!(guard.summary.token.as_deref(), Some(TOKEN));
        assert_eq!(guard.summary.spender.as_deref(), Some(SPENDER));
        let permits = extract_permits(input.typed_data.as_ref().unwrap());
        assert_eq!(permits[0].amount_raw.as_deref(), Some(MAX_U256));
        assert_eq!(permits[0].deadline.as_deref(), Some("1900000000"));
    }

    #[test]
    fn permit2_single_and_batch_decode() {
        let mut input = tx_input("0x".into());
        input.kind = "typed_data".into();
        input.typed_data = Some(json!({
            "primaryType": "PermitSingle",
            "domain": { "name": "Permit2", "chainId": 56,
                        "verifyingContract": "0x000000000022D473030F116dDEE9F6B43aC78BA3" },
            "message": {
                "details": { "token": TOKEN, "amount": MAX_U160,
                             "expiration": 1900000000, "nonce": 0 },
                "spender": SPENDER, "sigDeadline": 1900000000
            }
        }));
        let guard = analyze_signing(&input);
        assert_eq!(guard.risk, GuardRisk::Critical, "max uint160 = unlimited Permit2");
        assert_eq!(guard.summary.token.as_deref(), Some(TOKEN));
        assert_eq!(guard.summary.spender.as_deref(), Some(SPENDER));

        input.typed_data = Some(json!({
            "primaryType": "PermitBatch",
            "domain": { "name": "Permit2", "chainId": 56,
                        "verifyingContract": "0x000000000022D473030F116dDEE9F6B43aC78BA3" },
            "message": {
                "details": [
                    { "token": TOKEN, "amount": "1000000", "expiration": 1900000000, "nonce": 0 },
                    { "token": SPENDER, "amount": "2000000", "expiration": 1900000000, "nonce": 0 }
                ],
                "spender": ATTACKER, "sigDeadline": 1900000000
            }
        }));
        let guard = analyze_signing(&input);
        assert_eq!(guard.risk, GuardRisk::High);
        assert_eq!(extract_permits(input.typed_data.as_ref().unwrap()).len(), 2);
    }

    #[test]
    fn simulation_revert_is_hard_finding_and_blocks() {
        let exact = calldata(
            "approve(address,uint256)",
            &[addr_word(SPENDER), uint_word(1_000_000)],
        );
        let mut guard = analyze_signing(&tx_input(exact));
        assert_eq!(guard.risk, GuardRisk::Medium);
        guard.apply_simulation(GuardSimulation::revert("execution reverted: BEP20: insufficient allowance".into()));
        assert_eq!(guard.risk, GuardRisk::Critical);
        assert!(guard.blocked);
        assert_eq!(guard.simulation.ok, Some(false));
        assert!(guard.simulation.revert_reason.unwrap().contains("reverted"));

        let exact = calldata(
            "approve(address,uint256)",
            &[addr_word(SPENDER), uint_word(1_000_000)],
        );
        let mut guard = analyze_signing(&tx_input(exact));
        guard.apply_simulation(GuardSimulation::ok());
        assert_eq!(guard.risk, GuardRisk::Medium);
        assert!(!guard.blocked);
    }

    #[test]
    fn onchain_permit_calldata_and_universal_router_permit2() {
        let permit = calldata(
            "permit(address,address,uint256,uint256,uint8,bytes32,bytes32)",
            &[
                addr_word(OWN),
                addr_word(SPENDER),
                max_word(),
                uint_word(1_900_000_000),
                uint_word(27),
                uint_word(1),
                uint_word(2),
            ],
        );
        let guard = analyze_signing(&tx_input(permit));
        assert_eq!(guard.risk, GuardRisk::Critical);
        assert!(codes(&guard).contains(&"unlimited_permit"));

        // execute(bytes,bytes[]) dengan command 0x0a (PERMIT2_PERMIT).
        let commands = format!("{}{:0<64}", uint_word(1), "0a");
        let inputs_offset = uint_word(64);
        let commands_offset = uint_word(64);
        // Susun manual: head [offset commands=64, offset inputs], lalu commands.
        let inputs_len = uint_word(0);
        let data = format!(
            "0x{}{}{}{}{}",
            selector("execute(bytes,bytes[])")
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            commands_offset,
            uint_word(64 + 64),
            commands,
            inputs_len
        );
        let _ = inputs_offset;
        let guard = analyze_signing(&tx_input(data));
        assert_eq!(guard.risk, GuardRisk::Critical);
        assert!(codes(&guard).contains(&"permit2"));
    }
}
