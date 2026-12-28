// Logika murni Signing Guard anti-drain + filter dust/spam + penanda
// aktivitas tidak biasa (v1.1.1). Tanpa library, bisa diuji di node.
//
// Backend menyediakan guard {risk, findings, summary, simulation, blocked}
// di preview/analyze_signing; modul ini menormalisasi bentuk itu secara
// defensif DAN menyediakan analisis lokal sederhana (decode selector
// approve/setApprovalForAll/transferFrom/permit/multicall, jumlah unlimited,
// blind signing personal_sign/typed-data) bila guard backend absen, agar UI
// tetap melindungi. Analisis lokal tidak pernah memblokir sendiri (hanya
// backend yang boleh blocked/critical); lokal menaikkan risiko + mewajibkan
// pengakuan spesifik.

export type GuardRisk = 'low' | 'medium' | 'high' | 'critical';
export type GuardSeverity = 'info' | 'warn' | 'high' | 'critical';

export interface GuardFinding {
  code: string;
  severity: GuardSeverity;
  title: string;
  detail: string;
  ack_text?: string;
}

export interface GuardSummary {
  function_name?: string;
  token?: string;
  amount_display?: string;
  spender?: string;
  to?: string;
  native_value_display?: string;
  contract?: string;
  contract_label?: string;
  /** true = terverifikasi/dikenal, false = tak dikenal, undefined = tak ada data. */
  contract_verified?: boolean;
}

export interface GuardSimulation {
  ok: boolean;
  revert_reason?: string;
}

export interface GuardAssessment {
  risk: GuardRisk;
  findings: GuardFinding[];
  summary: GuardSummary;
  simulation: GuardSimulation | null;
  blocked: boolean;
  blockReason: string;
  /** Teks pengakuan wajib dicentang (temuan high/critical). */
  ackTexts: string[];
  requiresAck: boolean;
  source: 'backend' | 'local' | 'backend+local';
}

const RISK_ORDER: Record<GuardRisk, number> = { low: 0, medium: 1, high: 2, critical: 3 };
const SEVERITY_RISK: Record<GuardSeverity, GuardRisk> = {
  info: 'low', warn: 'medium', high: 'high', critical: 'critical',
};

export function riskLabel(risk: GuardRisk): string {
  return {
    low: 'Risiko rendah',
    medium: 'Risiko sedang',
    high: 'Risiko tinggi',
    critical: 'Kritis — diblokir',
  }[risk];
}

function maxRisk(a: GuardRisk, b: GuardRisk): GuardRisk {
  return RISK_ORDER[a] >= RISK_ORDER[b] ? a : b;
}

function asRecord(v: unknown): Record<string, unknown> | null {
  return v && typeof v === 'object' && !Array.isArray(v)
    ? (v as Record<string, unknown>)
    : null;
}

function asString(v: unknown): string | undefined {
  return typeof v === 'string' && v.trim() ? v.trim() : undefined;
}

function normalizeSeverity(raw: unknown): GuardSeverity {
  const s = String(raw ?? '').toLowerCase();
  if (s.includes('crit') || s.includes('block')) return 'critical';
  if (s.includes('high') || s.includes('danger') || s.includes('severe')) return 'high';
  if (s.includes('warn') || s.includes('medium') || s.includes('caution')) return 'warn';
  return 'info';
}

function normalizeRisk(raw: unknown): GuardRisk | null {
  const s = String(raw ?? '').toLowerCase();
  if (s.includes('crit') || s.includes('block')) return 'critical';
  if (s.includes('high') || s.includes('danger')) return 'high';
  if (s.includes('medium') || s.includes('warn') || s.includes('caution')) return 'medium';
  if (s.includes('low') || s.includes('safe') || s.includes('ok')) return 'low';
  return null;
}

/** Ambil objek guard dari preview/respons backend dalam berbagai bentuk sarang. */
export function extractGuard(raw: unknown): Record<string, unknown> | null {
  const obj = asRecord(raw);
  if (!obj) return null;
  for (const key of ['guard', 'signing_guard', 'signingGuard', 'analysis', 'risk_analysis']) {
    const nested = asRecord(obj[key]);
    if (nested) return nested;
  }
  if ('findings' in obj || 'blocked' in obj || 'risk' in obj) return obj;
  return null;
}

function normalizeFindings(raw: unknown): GuardFinding[] {
  if (!Array.isArray(raw)) return [];
  const out: GuardFinding[] = [];
  for (const item of raw) {
    const f = asRecord(item);
    if (!f) {
      if (typeof item === 'string' && item.trim()) {
        out.push({ code: 'backend_note', severity: 'warn', title: item.trim(), detail: '' });
      }
      continue;
    }
    const title = asString(f.title) ?? asString(f.message) ?? asString(f.code) ?? 'Peringatan keamanan';
    out.push({
      code: asString(f.code) ?? 'backend_finding',
      severity: normalizeSeverity(f.severity ?? f.level ?? f.risk),
      title,
      detail: asString(f.detail) ?? asString(f.description) ?? '',
      ack_text: asString(f.ack_text) ?? asString(f.ackText) ?? asString(f.acknowledgement),
    });
  }
  return out;
}

function normalizeSummary(raw: unknown): GuardSummary {
  const s = asRecord(raw);
  if (!s) return {};
  const verifiedRaw = s.contract_verified ?? s.verified ?? s.is_verified;
  return {
    function_name: asString(s.function_name) ?? asString(s.functionName) ?? asString(s.function),
    token: asString(s.token) ?? asString(s.token_symbol) ?? asString(s.symbol),
    amount_display: asString(s.amount_display) ?? asString(s.amountDisplay) ?? asString(s.amount),
    spender: asString(s.spender) ?? asString(s.operator),
    to: asString(s.to) ?? asString(s.recipient),
    native_value_display:
      asString(s.native_value_display) ?? asString(s.nativeValueDisplay) ?? asString(s.value_display),
    contract: asString(s.contract) ?? asString(s.contract_address),
    contract_label:
      asString(s.contract_label) ?? asString(s.contractLabel) ?? asString(s.label),
    contract_verified: typeof verifiedRaw === 'boolean' ? verifiedRaw : undefined,
  };
}

function normalizeSimulation(raw: unknown): GuardSimulation | null {
  const s = asRecord(raw);
  if (!s) return null;
  const okRaw = s.ok ?? s.success ?? s.succeeded;
  if (typeof okRaw !== 'boolean') return null;
  return {
    ok: okRaw,
    revert_reason: asString(s.revert_reason) ?? asString(s.revertReason) ?? asString(s.error),
  };
}

function finalize(
  partial: Omit<GuardAssessment, 'ackTexts' | 'requiresAck'>,
): GuardAssessment {
  const ackTexts = partial.blocked
    ? []
    : partial.findings
        .filter((f) => f.severity === 'high' || f.severity === 'critical')
        .map((f) => f.ack_text ?? defaultAckText(f));
  return { ...partial, ackTexts, requiresAck: ackTexts.length > 0 };
}

export function defaultAckText(f: GuardFinding): string {
  return `Saya memahami risiko "${f.title}" dan tetap ingin melanjutkan atas keputusan saya sendiri.`;
}

/** Normalisasi guard backend; null bila tidak ada guard yang terbaca. */
export function normalizeBackendGuard(raw: unknown): GuardAssessment | null {
  const guard = extractGuard(raw);
  if (!guard) return null;
  const findings = normalizeFindings(guard.findings ?? guard.warnings);
  let risk = normalizeRisk(guard.risk ?? guard.risk_level ?? guard.level) ?? 'low';
  for (const f of findings) risk = maxRisk(risk, SEVERITY_RISK[f.severity]);
  const blocked = guard.blocked === true || risk === 'critical';
  return finalize({
    risk,
    findings,
    summary: normalizeSummary(guard.summary),
    simulation: normalizeSimulation(guard.simulation),
    blocked,
    blockReason:
      asString(guard.block_reason) ?? asString(guard.blockReason) ??
      (blocked ? 'Permintaan ini diblokir pemeriksaan keamanan karena pola drain/kritis.' : ''),
    source: 'backend',
  });
}

/**
 * Gabungkan guard backend (bila ada) dengan analisis lokal. Risiko diambil
 * yang tertinggi; temuan lokal yang kodenya sudah dilaporkan backend tidak
 * diduplikasi. Blocked hanya dari backend.
 */
export function mergeGuard(
  backend: GuardAssessment | null,
  local: GuardAssessment,
): GuardAssessment {
  if (!backend) return local;
  const backendCodes = new Set(backend.findings.map((f) => f.code));
  const extraLocal = local.findings.filter((f) => !backendCodes.has(f.code));
  return finalize({
    risk: maxRisk(backend.risk, extraLocal.length ? local.risk : 'low'),
    findings: [...backend.findings, ...extraLocal],
    summary: { ...local.summary, ...stripUndefined(backend.summary) },
    simulation: backend.simulation ?? local.simulation,
    blocked: backend.blocked,
    blockReason: backend.blockReason,
    source: extraLocal.length ? 'backend+local' : 'backend',
  });
}

function stripUndefined(s: GuardSummary): GuardSummary {
  const out: GuardSummary = {};
  for (const [k, v] of Object.entries(s)) {
    if (v !== undefined) (out as Record<string, unknown>)[k] = v;
  }
  return out;
}

/** Semua pengakuan wajib sudah dicentang? */
export function guardAcksSatisfied(
  assessment: GuardAssessment,
  acks: Record<string, boolean>,
): boolean {
  if (assessment.blocked) return false;
  return assessment.ackTexts.every((t) => acks[t] === true);
}

// --- Analisis lokal calldata ---

export const PERMIT2_ADDRESS = '0x000000000022D473030F116dDEE9F6B43aC78BA3';

const SELECTORS: Record<string, { name: string; label: string }> = {
  '0x095ea7b3': { name: 'approve', label: 'approve — memberi izin spender memindahkan token' },
  '0xa22cb465': { name: 'setApprovalForAll', label: 'setApprovalForAll — izin atas SEMUA NFT/token koleksi' },
  '0xa9059cbb': { name: 'transfer', label: 'transfer — memindahkan token' },
  '0x23b872dd': { name: 'transferFrom', label: 'transferFrom — memindahkan token memakai allowance' },
  '0x39509351': { name: 'increaseAllowance', label: 'increaseAllowance — menambah izin spender' },
  '0xa457c2d8': { name: 'decreaseAllowance', label: 'decreaseAllowance — mengurangi izin spender' },
  '0xd505accf': { name: 'permit', label: 'permit (EIP-2612) — izin token lewat tanda tangan' },
  '0xac9650d8': { name: 'multicall', label: 'multicall — banyak panggilan dalam satu transaksi' },
  '0x5ae401dc': { name: 'multicall', label: 'multicall — banyak panggilan dalam satu transaksi' },
  '0x82ad56cb': { name: 'aggregate3', label: 'aggregate3 (multicall) — banyak panggilan dalam satu transaksi' },
  '0x42842e0e': { name: 'safeTransferFrom', label: 'safeTransferFrom — memindahkan NFT' },
  '0xb88d4fde': { name: 'safeTransferFrom', label: 'safeTransferFrom — memindahkan NFT' },
  '0x38ed1739': { name: 'swapExactTokensForTokens', label: 'swap token di DEX' },
  '0x7ff36ab5': { name: 'swapExactETHForTokens', label: 'swap native ke token di DEX' },
  '0x414bf389': { name: 'exactInputSingle', label: 'swap token di DEX (exactInputSingle)' },
  '0xc04b8d59': { name: 'exactInput', label: 'swap token di DEX (exactInput)' },
};

export function decodeSelector(data: string | null | undefined): {
  selector: string;
  name: string | null;
  label: string | null;
} | null {
  if (!data || typeof data !== 'string') return null;
  const s = data.trim().toLowerCase();
  if (!/^0x[0-9a-f]{8}/.test(s)) return null;
  const selector = s.slice(0, 10);
  const known = SELECTORS[selector];
  return { selector, name: known?.name ?? null, label: known?.label ?? null };
}

/** Baca word ke-n (32 byte) calldata sebagai bigint; null bila tidak cukup. */
export function calldataWord(data: string, index: number): bigint | null {
  const s = data.trim().toLowerCase().replace(/^0x/, '');
  const start = 8 + index * 64;
  const word = s.slice(start, start + 64);
  if (word.length < 64 || !/^[0-9a-f]+$/.test(word)) return null;
  try {
    return BigInt(`0x${word}`);
  } catch {
    return null;
  }
}

export function calldataAddress(data: string, index: number): string | null {
  const word = calldataWord(data, index);
  if (word === null) return null;
  return `0x${word.toString(16).padStart(40, '0').slice(-40)}`;
}

const UNLIMITED_THRESHOLD = 1n << 200n;
const VERY_LARGE_THRESHOLD = 1n << 128n;
/** Batas maksimum Permit2 (uint160). */
export const PERMIT2_MAX_AMOUNT = (1n << 160n) - 1n;

export function isUnlimitedAmount(amount: bigint | string | number | null | undefined): boolean {
  if (amount === null || amount === undefined) return false;
  try {
    const v = typeof amount === 'bigint' ? amount : BigInt(String(amount).trim());
    return v >= UNLIMITED_THRESHOLD || v === PERMIT2_MAX_AMOUNT;
  } catch {
    return false;
  }
}

export function isVeryLargeAmount(amount: bigint | null | undefined): boolean {
  return amount !== null && amount !== undefined && amount >= VERY_LARGE_THRESHOLD;
}

function emptyLocal(summary: GuardSummary = {}): GuardAssessment {
  return finalize({
    risk: 'low', findings: [], summary, simulation: null,
    blocked: false, blockReason: '', source: 'local',
  });
}

function withFindings(
  summary: GuardSummary,
  findings: GuardFinding[],
): GuardAssessment {
  let risk: GuardRisk = 'low';
  for (const f of findings) risk = maxRisk(risk, SEVERITY_RISK[f.severity]);
  return finalize({
    risk, findings, summary, simulation: null,
    blocked: false, blockReason: '', source: 'local',
  });
}

export interface LocalCallInput {
  to?: string | null;
  data?: string | null;
  /** Nilai native dalam wei (string desimal/hex) bila ada. */
  valueWei?: string | null;
  nativeSymbol?: string;
  /** Alamat pengguna, untuk membedakan transferFrom dari diri sendiri. */
  userAddress?: string | null;
}

function fmtWeiNative(valueWei: string | null | undefined, symbol: string): string | undefined {
  if (!valueWei) return undefined;
  try {
    const wei = BigInt(valueWei.trim());
    if (wei === 0n) return undefined;
    const str = wei.toString().padStart(19, '0');
    const int = str.slice(0, -18).replace(/^0+(?=\d)/, '');
    const frac = str.slice(-18).replace(/0+$/, '');
    return `${frac ? `${int}.${frac}` : int} ${symbol}`;
  } catch {
    return undefined;
  }
}

/** Analisis lokal eth_sendTransaction (calldata + nilai native). */
export function analyzeCalldata(input: LocalCallInput): GuardAssessment {
  const to = input.to?.trim() || undefined;
  const data = (input.data ?? '0x').trim();
  const native = fmtWeiNative(input.valueWei, input.nativeSymbol ?? 'native');
  const summary: GuardSummary = {
    to,
    contract: to,
    native_value_display: native,
  };
  const hasData = data.length > 2 && data.toLowerCase() !== '0x';
  if (!hasData) {
    summary.function_name = native ? 'Transfer native biasa' : 'Transaksi tanpa data contract';
    return emptyLocal(summary);
  }
  const decoded = decodeSelector(data);
  if (!decoded) {
    return withFindings(summary, [{
      code: 'blind_signing',
      severity: 'high',
      title: 'Blind signing — data contract tidak terbaca',
      detail:
        'Data transaksi tidak bisa diuraikan aplikasi. Kamu menandatangani sesuatu yang tidak terlihat isinya; pola ini dipakai drainer. Tolak kecuali kamu benar-benar tahu asal permintaan ini.',
      ack_text:
        'Saya paham isi transaksi ini tidak terbaca (blind signing) dan bisa memindahkan aset saya, dan saya tetap menyetujuinya.',
    }]);
  }
  summary.function_name = decoded.label ?? `Fungsi tak dikenal (${decoded.selector})`;
  const findings: GuardFinding[] = [];
  const isPermit2 = !!to && to.toLowerCase() === PERMIT2_ADDRESS.toLowerCase();

  switch (decoded.name) {
    case 'approve':
    case 'increaseAllowance': {
      const spender = calldataAddress(data, 0) ?? undefined;
      const amount = calldataWord(data, 1);
      summary.spender = spender;
      if (isUnlimitedAmount(amount)) {
        summary.amount_display = 'TIDAK TERBATAS (unlimited)';
        findings.push({
          code: 'unlimited_approve',
          severity: 'high',
          title: 'Approval TIDAK TERBATAS (unlimited)',
          detail:
            'Spender ini akan bisa memindahkan token tersebut dari wallet-mu tanpa batas jumlah dan tanpa persetujuan lagi, kapan pun — termasuk nanti bila spender diretas/dijual. Jalan aman: tolak, lalu lakukan approval sejumlah persis yang dibutuhkan bila dApp mendukungnya; atau setujui hanya bila spender adalah router/dApp yang benar-benar kamu percaya, lalu cabut di Approval Manager setelah selesai.',
          ack_text:
            'Saya paham approval ini TIDAK TERBATAS: spender bisa memindahkan seluruh token ini kapan pun tanpa persetujuan lagi, dan saya tetap menyetujuinya.',
        });
      } else if (isVeryLargeAmount(amount)) {
        summary.amount_display = 'Jumlah sangat besar (mendekati tak terbatas)';
        findings.push({
          code: 'very_large_approve',
          severity: 'high',
          title: 'Approval jumlah sangat besar',
          detail:
            'Jumlah izin jauh melampaui kebutuhan transaksi biasa dan praktis seperti unlimited. Jalan aman: tolak dan minta approval sejumlah persis.',
          ack_text:
            'Saya paham jumlah approval ini sangat besar/praktis tak terbatas dan tetap menyetujuinya.',
        });
      } else {
        summary.amount_display = amount !== null ? `${amount.toString()} (satuan terkecil token)` : undefined;
        findings.push({
          code: 'approve_exact',
          severity: 'warn',
          title: 'Memberi izin spender memindahkan token',
          detail:
            'Setelah disetujui, spender bisa memindahkan token sampai jumlah izin ini tanpa persetujuan lagi. Approval tercatat dan bisa dicabut di Approval Manager.',
        });
      }
      if (isPermit2) {
        findings.push({
          code: 'permit2_approve',
          severity: 'warn',
          title: 'Approval ke Permit2',
          detail:
            'Permit2 adalah contract izin bersama Uniswap. Izin ke Permit2 bisa dipakai dApp lain lewat tanda tangan permit berikutnya — periksa setiap permintaan permit dengan teliti.',
        });
      }
      break;
    }
    case 'setApprovalForAll': {
      const operator = calldataAddress(data, 0) ?? undefined;
      const approved = calldataWord(data, 1);
      summary.spender = operator;
      if (approved !== null && approved !== 0n) {
        summary.amount_display = 'SEMUA token/NFT koleksi ini';
        findings.push({
          code: 'set_approval_for_all',
          severity: 'high',
          title: 'setApprovalForAll — izin atas SEMUA aset koleksi',
          detail:
            'Operator ini akan bisa memindahkan SEMUA NFT/token dari contract ini milikmu, sekarang dan yang kamu terima nanti, tanpa persetujuan lagi. Ini pola drain NFT paling umum. Hanya setujui untuk marketplace yang benar-benar kamu buka sendiri.',
          ack_text:
            'Saya paham operator ini bisa memindahkan SEMUA aset koleksi ini milik saya kapan pun, dan saya tetap menyetujuinya.',
        });
      } else {
        summary.amount_display = 'Mencabut izin semua (revoke)';
        findings.push({
          code: 'set_approval_for_all_revoke',
          severity: 'info',
          title: 'Mencabut izin setApprovalForAll',
          detail: 'Transaksi ini mematikan izin operator atas koleksi ini. Ini langkah aman.',
        });
      }
      break;
    }
    case 'transferFrom':
    case 'safeTransferFrom': {
      const from = calldataAddress(data, 0) ?? undefined;
      const dest = calldataAddress(data, 1) ?? undefined;
      const amount = calldataWord(data, 2);
      summary.to = dest;
      summary.amount_display = amount !== null ? `${amount.toString()} (satuan terkecil)` : undefined;
      const fromSelf =
        !!from && !!input.userAddress &&
        from.toLowerCase() === input.userAddress.toLowerCase();
      findings.push({
        code: 'transfer_from',
        severity: fromSelf ? 'warn' : 'high',
        title: fromSelf
          ? 'Memindahkan token/NFT dari alamatmu'
          : 'transferFrom dari alamat lain memakai allowance',
        detail: fromSelf
          ? `Aset dipindahkan dari alamatmu ke ${dest ?? 'penerima di data'}. Pastikan penerima dan jumlahnya sesuai yang kamu maksud.`
          : `Transaksi ini memindahkan aset dari ${from ?? 'alamat lain'} ke ${dest ?? 'penerima'} memakai izin (allowance) yang pernah diberikan. Bila kamu tidak sedang melakukan ini di dApp yang kamu buka, ini pola drain — tolak.`,
        ...(fromSelf
          ? {}
          : {
              ack_text:
                'Saya paham transaksi ini memindahkan aset memakai allowance dan saya memang bermaksud melakukannya.',
            }),
      });
      break;
    }
    case 'transfer': {
      const dest = calldataAddress(data, 0) ?? undefined;
      const amount = calldataWord(data, 1);
      summary.to = dest;
      summary.amount_display = amount !== null ? `${amount.toString()} (satuan terkecil token)` : undefined;
      findings.push({
        code: 'token_transfer',
        severity: 'info',
        title: 'Transfer token ke penerima',
        detail: `Token dipindahkan ke ${dest ?? 'penerima di data'}. Periksa alamat penerima sama persis dengan yang kamu maksud.`,
      });
      break;
    }
    case 'permit': {
      const spender = calldataAddress(data, 1) ?? undefined;
      const amount = calldataWord(data, 2);
      summary.spender = spender;
      summary.amount_display = isUnlimitedAmount(amount)
        ? 'TIDAK TERBATAS (unlimited)'
        : amount !== null ? `${amount.toString()} (satuan terkecil token)` : undefined;
      findings.push({
        code: 'permit',
        severity: 'high',
        title: 'Permit — izin token lewat tanda tangan',
        detail:
          'Permit memberi spender izin memindahkan token tanpa transaksi approve terpisah. Siapa pun yang memegang tanda tangan permit bisa memakainya. Tolak kecuali kamu sedang memakai dApp ini dan jumlahnya persis kebutuhanmu.',
        ack_text:
          'Saya paham permit ini memberi izin memindahkan token saya dan tetap menyetujuinya.',
      });
      break;
    }
    case 'multicall':
    case 'aggregate3': {
      findings.push({
        code: 'multicall',
        severity: 'high',
        title: 'Multicall — banyak panggilan tersembunyi dalam satu transaksi',
        detail:
          'Satu tanda tangan menjalankan beberapa panggilan contract sekaligus dan aplikasi tidak bisa menguraikan semuanya di sini. Drainer menyembunyikan approve/transfer di dalam multicall. Tolak kecuali berasal dari dApp yang kamu buka dan tindakanmu memang memerlukan beberapa langkah.',
        ack_text:
          'Saya paham multicall ini berisi beberapa panggilan yang tidak terurai dan tetap menyetujuinya.',
      });
      break;
    }
    case 'decreaseAllowance': {
      summary.spender = calldataAddress(data, 0) ?? undefined;
      findings.push({
        code: 'decrease_allowance',
        severity: 'info',
        title: 'Mengurangi izin spender',
        detail: 'Transaksi ini mengurangi allowance spender. Ini langkah aman.',
      });
      break;
    }
    case null:
    default: {
      if (decoded.name && decoded.name.startsWith('swap')) {
        findings.push({
          code: 'dex_swap',
          severity: 'info',
          title: 'Swap di DEX',
          detail: 'Panggilan swap yang dikenal. Periksa token, jumlah, dan penerima di ringkasan dApp sebelum menyetujui.',
        });
      } else if (!decoded.name) {
        findings.push({
          code: 'unknown_function',
          severity: 'warn',
          title: `Fungsi contract tak dikenal (${decoded.selector})`,
          detail:
            'Aplikasi tidak mengenali fungsi ini, jadi dampaknya tidak bisa dipastikan dari sini. Perlakukan seperti blind signing: hanya setujui bila kamu membuka dApp ini sendiri dan tindakannya jelas.',
        });
        if (native) {
          findings.push({
            code: 'unknown_function_with_value',
            severity: 'high',
            title: 'Fungsi tak dikenal + mengirim nilai native',
            detail:
              'Selain memanggil fungsi tak dikenal, transaksi ini juga mengirim aset native. Kombinasi ini sering dipakai drainer.',
            ack_text:
              'Saya paham transaksi fungsi tak dikenal ini juga mengirim aset native dan tetap menyetujuinya.',
          });
        }
      }
      break;
    }
  }
  if (isPermit2 && decoded.name !== 'approve' && decoded.name !== 'increaseAllowance') {
    findings.push({
      code: 'permit2_interaction',
      severity: 'warn',
      title: 'Berinteraksi dengan Permit2',
      detail:
        'Tujuan transaksi adalah contract Permit2 (izin bersama). Periksa spender dan jumlah izin dengan teliti.',
    });
  }
  return withFindings(summary, findings);
}

/** Analisis lokal personal_sign: teks terbaca vs hex buram (blind sign). */
export function analyzePersonalSign(message: string): GuardAssessment {
  const summary: GuardSummary = { function_name: 'personal_sign — tanda tangan pesan' };
  const s = (message ?? '').trim();
  const isHex = /^0x[0-9a-fA-F]+$/.test(s);
  let text = s;
  if (isHex) {
    try {
      const bytes = s.slice(2).match(/.{1,2}/g) ?? [];
      const decoded = bytes.map((b) => String.fromCharCode(parseInt(b, 16))).join('');
      if (/^[\x20-\x7e\n\r\t]+$/.test(decoded)) text = decoded;
      else text = '';
    } catch {
      text = '';
    }
  }
  const findings: GuardFinding[] = [];
  if (!text) {
    findings.push({
      code: 'blind_signing',
      severity: 'high',
      title: 'Blind signing — pesan tidak terbaca',
      detail:
        'Pesan yang ditandatangani berupa data hex/biner yang tidak bisa dibaca manusia. Tanda tangan seperti ini bisa berupa izin permit yang memindahkan token. dApp yang sah untuk login memakai pesan teks yang terbaca.',
      ack_text:
        'Saya paham pesan ini tidak terbaca (blind signing) dan tanda tangannya bisa dipakai memindahkan aset, dan saya tetap menyetujuinya.',
    });
  } else if (/permit|approve|setapprovalforall|allowance|transferfrom/i.test(text)) {
    findings.push({
      code: 'sign_permit_text',
      severity: 'high',
      title: 'Pesan menyebut permit/approval',
      detail:
        'Isi pesan berkaitan dengan izin token (permit/approve). Membaca dan menandatanganinya bisa memberi pihak lain hak memindahkan tokenmu. Tolak kecuali kamu memang sedang memberi izin ini.',
      ack_text:
        'Saya sudah membaca pesan permit/approval ini dan paham izin yang saya berikan.',
    });
  } else {
    findings.push({
      code: 'sign_readable',
      severity: 'info',
      title: 'Pesan teks terbaca',
      detail: 'Baca isi pesan di atas. Pastikan domain dan tujuan login sesuai situs yang kamu buka.',
    });
  }
  return withFindings(summary, findings);
}

/** Analisis lokal eth_signTypedData_v4 (EIP-712), terutama Permit/Permit2. */
export function analyzeTypedData(raw: unknown): GuardAssessment {
  const summary: GuardSummary = { function_name: 'eth_signTypedData_v4 — data terstruktur EIP-712' };
  let obj: Record<string, unknown> | null = null;
  if (typeof raw === 'string') {
    try {
      obj = asRecord(JSON.parse(raw));
    } catch {
      obj = null;
    }
  } else {
    obj = asRecord(raw);
  }
  if (!obj) {
    return withFindings(summary, [{
      code: 'blind_signing',
      severity: 'high',
      title: 'Blind signing — data terstruktur tidak terbaca',
      detail:
        'Data EIP-712 tidak bisa diuraikan aplikasi. Jangan tanda tangani data yang tidak terlihat isinya.',
      ack_text:
        'Saya paham data terstruktur ini tidak terbaca (blind signing) dan tetap menyetujuinya.',
    }]);
  }
  const primaryType = asString(obj.primaryType) ?? '';
  const domain = asRecord(obj.domain) ?? {};
  const message = asRecord(obj.message) ?? {};
  const domainName = asString(domain.name);
  const verifying = asString(domain.verifyingContract);
  if (domainName) summary.contract_label = domainName;
  if (verifying) summary.contract = verifying;
  summary.function_name = primaryType
    ? `Tanda tangan ${primaryType}${domainName ? ` (${domainName})` : ''}`
    : summary.function_name;

  const findings: GuardFinding[] = [];
  const isPermit = /permit/i.test(primaryType);
  const spender =
    asString(message.spender) ??
    asString(asRecord(message.details)?.spender) ??
    asString(message.operator);
  if (spender) summary.spender = spender;
  const amountRaw =
    message.value ?? message.amount ?? asRecord(message.details)?.amount;
  let amount: bigint | null = null;
  if (typeof amountRaw === 'string' || typeof amountRaw === 'number') {
    try {
      amount = BigInt(String(amountRaw).trim());
    } catch {
      amount = null;
    }
  }
  if (amount !== null) {
    summary.amount_display = isUnlimitedAmount(amount)
      ? 'TIDAK TERBATAS (unlimited)'
      : `${amount.toString()} (satuan terkecil)`;
  }
  const isPermit2Domain =
    !!verifying && verifying.toLowerCase() === PERMIT2_ADDRESS.toLowerCase();
  if (isPermit || isPermit2Domain) {
    findings.push({
      code: isPermit2Domain ? 'permit2_typed' : 'permit_typed',
      severity: 'high',
      title: isPermit2Domain
        ? 'Permit2 — izin token lewat tanda tangan'
        : 'Permit — izin token lewat tanda tangan',
      detail:
        'Tanda tangan ini memberi spender izin memindahkan token tanpa transaksi approve yang terlihat. Ini cara drain paling senyap: satu tanda tangan, token bisa dipindahkan nanti. Periksa spender, token, jumlah, dan batas waktunya; tolak bila kamu tidak sedang melakukan tindakan ini di dApp tersebut.',
      ack_text:
        'Saya paham tanda tangan permit ini memberi izin memindahkan token saya dan tetap menyetujuinya.',
    });
    if (isUnlimitedAmount(amount)) {
      findings.push({
        code: 'unlimited_permit',
        severity: 'high',
        title: 'Permit TIDAK TERBATAS (unlimited)',
        detail:
          'Jumlah izin permit ini tak terbatas. Jalan aman: tolak; dApp yang sah cukup meminta jumlah persis kebutuhan transaksi.',
        ack_text:
          'Saya paham permit ini TIDAK TERBATAS dan tetap menyetujuinya.',
      });
    }
  } else if (/order|trade|swap/i.test(primaryType)) {
    findings.push({
      code: 'typed_order',
      severity: 'warn',
      title: 'Tanda tangan order/perdagangan',
      detail:
        'Data ini bisa menjadi order yang dieksekusi pihak lain. Periksa token, jumlah, dan harga di isi data sebelum menyetujui.',
    });
  } else {
    findings.push({
      code: 'typed_data',
      severity: 'warn',
      title: 'Tanda tangan data terstruktur',
      detail:
        'Baca domain, tipe, dan isi data di atas. Tanda tangan EIP-712 bisa berupa izin/order yang berlaku tanpa transaksi terlihat.',
    });
  }
  return withFindings(summary, findings);
}

// --- Dust / spam riwayat ---

export interface DustTxLike {
  direction?: string | null;
  amount?: string | null;
  is_dust?: boolean | null;
  spam_label?: string | null;
  from_address?: string | null;
  sender_known?: boolean | null;
  known_sender?: boolean | null;
  usd_value?: number | null;
}

/** Ambil angka pertama dari teks jumlah, mis. "0.0001 USDT" -> 0.0001. */
export function parseAmountNumber(amount: string | null | undefined): number | null {
  if (!amount) return null;
  const m = /-?\d[\d,]*\.?\d*/.exec(amount.replace(/\s/g, ''));
  if (!m) return null;
  const n = Number(m[0].replace(/,/g, ''));
  return Number.isFinite(n) ? Math.abs(n) : null;
}

const DUST_THRESHOLDS: Record<string, number> = {
  USDT: 0.1, USDC: 0.1, DAI: 0.1, BUSD: 0.1,
  BTC: 0.00001, LTC: 0.0001,
  ETH: 0.0001, BNB: 0.0001, POL: 0.01, MATIC: 0.01,
  SOL: 0.001, TRX: 0.1,
};

export function isIncomingDirection(direction: string | null | undefined): boolean {
  const d = (direction ?? '').toLowerCase();
  return d.includes('in') || d.includes('receive') || d.includes('masuk') || d.includes('terima');
}

/**
 * Transaksi terima sangat kecil dari pengirim tak dikenal = dust/spam
 * (umpan address-poisoning). Penanda backend (is_dust/spam_label) selalu
 * dihormati; fallback lokal dari jumlah + arah.
 */
export function isDustTx(tx: DustTxLike): boolean {
  if (tx.is_dust === true) return true;
  if (typeof tx.spam_label === 'string' && tx.spam_label.trim()) return true;
  if (tx.is_dust === false) return false;
  if (!isIncomingDirection(tx.direction)) return false;
  if (tx.sender_known === true || tx.known_sender === true) return false;
  if (typeof tx.usd_value === 'number' && Number.isFinite(tx.usd_value)) {
    return tx.usd_value > 0 && tx.usd_value <= 0.1;
  }
  const value = parseAmountNumber(tx.amount);
  if (value === null || value <= 0) return false;
  const symbolMatch = /([A-Za-z]{2,10})\s*$/.exec((tx.amount ?? '').trim());
  const symbol = symbolMatch ? symbolMatch[1].toUpperCase() : '';
  const threshold = DUST_THRESHOLDS[symbol] ?? 0.0001;
  return value <= threshold;
}

export function dustLabel(tx: DustTxLike): string {
  const label = typeof tx.spam_label === 'string' ? tx.spam_label.trim() : '';
  return label || 'Dust/spam — jangan salin alamat pengirimnya';
}

// --- Aktivitas tidak biasa ---

export interface UnusualActivity {
  active: boolean;
  message: string;
}

/** Normalisasi penanda unusual_activity backend dalam berbagai bentuk. */
export function normalizeUnusualActivity(raw: unknown): UnusualActivity {
  const fallback =
    'Terdeteksi saldo keluar besar yang bukan berasal dari aplikasi ini. ' +
    'Periksa riwayat sekarang; bila bukan kamu, anggap wallet bocor dan ikuti panduan darurat di Pusat Keamanan (Pengaturan).';
  if (raw === true) return { active: true, message: fallback };
  if (typeof raw === 'string' && raw.trim()) return { active: true, message: raw.trim() };
  if (Array.isArray(raw) && raw.length > 0) {
    const first = raw[0];
    if (typeof first === 'string' && first.trim()) return { active: true, message: first.trim() };
    const rec = asRecord(first);
    const msg = rec ? asString(rec.message) ?? asString(rec.detail) ?? asString(rec.title) : undefined;
    return { active: true, message: msg ?? fallback };
  }
  const rec = asRecord(raw);
  if (rec) {
    const flag = rec.active ?? rec.detected ?? rec.unusual ?? rec.flagged;
    const msg = asString(rec.message) ?? asString(rec.detail) ?? asString(rec.title) ?? asString(rec.reason);
    if (flag === true || msg) return { active: true, message: msg ?? fallback };
  }
  return { active: false, message: '' };
}

/** Cari unusual_activity di objek respons (portofolio/status/riwayat/tx). */
export function extractUnusualActivity(raw: unknown): UnusualActivity {
  const obj = asRecord(raw);
  if (!obj) return { active: false, message: '' };
  if ('unusual_activity' in obj) return normalizeUnusualActivity(obj.unusual_activity);
  if ('unusualActivity' in obj) return normalizeUnusualActivity(obj.unusualActivity);
  return { active: false, message: '' };
}
