// Parser murni hasil scan QR pembayaran (tanpa DOM/native, bisa diuji node).
// Mendukung: alamat polos, ethereum: (EIP-681 termasuk transfer token),
// bitcoin:, litecoin:, solana: (termasuk spl-token), tron:.
// Parser TIDAK mengganti aset/jaringan pengguna; ia hanya melaporkan apa
// yang terbaca, UI yang memperingatkan bila jaringan tidak cocok.

export interface ParsedPayment {
  kind: 'address' | 'uri' | 'token-transfer';
  /** Alamat penerima akhir (untuk token-transfer: penerima, bukan contract). */
  address: string;
  /** Jaringan terdeteksi: bitcoin|litecoin|ethereum|bnb|polygon|solana|tron|evm|null.
   *  'evm' = alamat 0x polos, jaringan EVM mana pun bisa. null = tidak diketahui. */
  network: string | null;
  chainId?: number;
  /** Jumlah desimal siap isi (satuan aset), bila bisa ditentukan pasti. */
  amount?: string;
  /** Jumlah mentah (wei/uint256) bila desimal token tidak diketahui. */
  amountRaw?: string;
  /** Contract token ERC-20 dari URI EIP-681 /transfer. */
  tokenContract?: string;
  /** Mint SPL dari parameter spl-token URI solana:. */
  splTokenMint?: string;
  label?: string;
  warnings: string[];
}

const EVM_RE = /^0x[0-9a-fA-F]{40}$/;
const BTC_RE = /^(bc1[ac-hj-np-z02-9]{11,71}|[13][a-km-zA-HJ-NP-Z1-9]{25,39})$/;
const LTC_RE = /^(ltc1[ac-hj-np-z02-9]{11,71}|[LM][a-km-zA-HJ-NP-Z1-9]{26,39})$/;
const TRON_RE = /^T[a-km-zA-HJ-NP-Z1-9]{33}$/;
const BASE58_RE = /^[a-km-zA-HJ-NP-Z1-9]{32,44}$/;

export const CHAIN_ID_NETWORK: Record<number, string> = {
  1: 'ethereum',
  56: 'bnb',
  137: 'polygon',
  11155111: 'sepolia',
  97: 'bsc-testnet',
};

const EVM_NETWORKS = new Set(['ethereum', 'bnb', 'polygon', 'sepolia', 'bsc-testnet']);

/** Normalisasi jumlah desimal positif; null bila bukan angka desimal valid. */
export function normalizeAmount(raw: string | null | undefined): string | null {
  if (raw === null || raw === undefined) return null;
  const s = raw.trim();
  if (!/^\d+(\.\d+)?$/.test(s)) return null;
  if (Number(s) <= 0) return null;
  // Buang nol berlebih di belakang koma desimal.
  const [int, frac = ''] = s.split('.');
  const cleanFrac = frac.replace(/0+$/, '');
  const cleanInt = int.replace(/^0+(?=\d)/, '');
  return cleanFrac ? `${cleanInt}.${cleanFrac}` : cleanInt;
}

/** Konversi wei (integer atau notasi ilmiah EIP-681, mis. 1.5e18) ke ether desimal. */
export function weiToEtherString(raw: string): string | null {
  const s = raw.trim();
  const m = /^(\d+)(?:\.(\d+))?(?:[eE]([+-]?\d+))?$/.exec(s);
  if (!m) return null;
  const digits = m[1] + (m[2] ?? '');
  const exp = (m[3] ? Number(m[3]) : 0) - (m[2]?.length ?? 0);
  let wei: bigint;
  try {
    if (exp >= 0) {
      wei = BigInt(digits) * 10n ** BigInt(exp);
    } else {
      const cut = digits.length + exp;
      if (cut <= 0) return null; // di bawah 1 wei
      // Sisa pecahan wei diabaikan hanya bila nol; selain itu tidak bulat.
      if (/[^0]/.test(digits.slice(cut))) return null;
      wei = BigInt(digits.slice(0, cut));
    }
  } catch {
    return null;
  }
  if (wei <= 0n) return null;
  const str = wei.toString().padStart(19, '0');
  const int = str.slice(0, -18).replace(/^0+(?=\d)/, '');
  const frac = str.slice(-18).replace(/0+$/, '');
  return frac ? `${int}.${frac}` : int;
}

function parseQuery(qs: string): URLSearchParams {
  return new URLSearchParams(qs);
}

function parseEthereumUri(rest: string): ParsedPayment | null {
  // ethereum:[pay-]<target>[@chainId][/transfer][?params]
  const warnings: string[] = [];
  let body = rest.replace(/^pay-/i, '');
  let query = '';
  const qIdx = body.indexOf('?');
  if (qIdx >= 0) {
    query = body.slice(qIdx + 1);
    body = body.slice(0, qIdx);
  }
  const params = parseQuery(query);

  let functionName = '';
  const slash = body.indexOf('/');
  if (slash >= 0) {
    functionName = body.slice(slash + 1);
    body = body.slice(0, slash);
  }

  let chainId: number | undefined;
  const at = body.indexOf('@');
  let target = body;
  if (at >= 0) {
    target = body.slice(0, at);
    const chainRaw = body.slice(at + 1);
    if (/^\d+$/.test(chainRaw)) chainId = Number(chainRaw);
    else warnings.push(`Chain ID "${chainRaw}" di QR tidak dikenal.`);
  }
  if (!EVM_RE.test(target)) return null;

  let network: string | null = 'evm';
  if (chainId !== undefined) {
    network = CHAIN_ID_NETWORK[chainId] ?? null;
    if (!network) {
      warnings.push(
        `QR ini untuk jaringan EVM chain ID ${chainId}, yang tidak didukung NEXORA Wallet. Jangan kirim dari jaringan lain.`,
      );
    }
  }

  if (functionName.toLowerCase() === 'transfer') {
    const recipient = params.get('address') ?? '';
    if (!EVM_RE.test(recipient)) return null;
    const uint256 = params.get('uint256') ?? undefined;
    warnings.push(
      'QR ini adalah transfer token ERC-20. Jumlah mentah dari QR tidak diisi otomatis karena desimal token harus dipastikan dulu — periksa jumlahnya manual.',
    );
    return {
      kind: 'token-transfer',
      address: recipient,
      network,
      chainId,
      amountRaw: uint256 && /^\d+$/.test(uint256) ? uint256 : undefined,
      tokenContract: target,
      warnings,
    };
  }
  if (functionName) {
    warnings.push(`QR meminta fungsi contract "${functionName}" yang tidak dijalankan otomatis. Hanya alamatnya yang diisi.`);
  }

  let amount: string | undefined;
  const value = params.get('value');
  if (value) {
    const ether = weiToEtherString(value);
    if (ether) amount = ether;
    else warnings.push('Jumlah (value) di QR tidak bisa dibaca; isi jumlah manual.');
  }
  return { kind: 'uri', address: target, network, chainId, amount, warnings };
}

function parseSimpleUri(
  scheme: string,
  rest: string,
): ParsedPayment | null {
  let body = rest;
  let query = '';
  const qIdx = body.indexOf('?');
  if (qIdx >= 0) {
    query = body.slice(qIdx + 1);
    body = body.slice(0, qIdx);
  }
  const address = decodeURIComponent(body).trim();
  const params = parseQuery(query);
  const warnings: string[] = [];
  let amount: string | undefined;
  const rawAmount = params.get('amount');
  if (rawAmount) {
    const norm = normalizeAmount(rawAmount);
    if (norm) amount = norm;
    else warnings.push('Jumlah di QR tidak bisa dibaca; isi jumlah manual.');
  }
  const label = params.get('label') ?? params.get('message') ?? undefined;

  if (scheme === 'bitcoin') {
    if (!BTC_RE.test(address)) return null;
    return { kind: 'uri', address, network: 'bitcoin', amount, label, warnings };
  }
  if (scheme === 'litecoin') {
    if (!LTC_RE.test(address)) return null;
    return { kind: 'uri', address, network: 'litecoin', amount, label, warnings };
  }
  if (scheme === 'solana') {
    if (!BASE58_RE.test(address) || TRON_RE.test(address)) return null;
    const mint = params.get('spl-token') ?? undefined;
    if (mint) {
      warnings.push(
        'QR ini meminta token SPL tertentu. Kirim lewat bagian Token SPL di menu Aset, bukan kirim SOL native.',
      );
    }
    return {
      kind: 'uri', address, network: 'solana', amount, label,
      splTokenMint: mint && BASE58_RE.test(mint) ? mint : undefined,
      warnings,
    };
  }
  if (scheme === 'tron') {
    if (!TRON_RE.test(address)) return null;
    return { kind: 'uri', address, network: 'tron', amount, label, warnings };
  }
  return null;
}

/** Parse teks QR/tempelan menjadi tujuan pembayaran, atau null bila tak dikenal. */
export function parsePaymentQr(text: string): ParsedPayment | null {
  const raw = text.trim();
  if (!raw) return null;

  const schemeMatch = /^([a-zA-Z][a-zA-Z0-9+.-]*):([\s\S]+)$/.exec(raw);
  if (schemeMatch && !EVM_RE.test(raw)) {
    const scheme = schemeMatch[1].toLowerCase();
    const rest = schemeMatch[2].trim();
    if (scheme === 'ethereum') return parseEthereumUri(rest);
    if (['bitcoin', 'litecoin', 'solana', 'tron'].includes(scheme)) {
      return parseSimpleUri(scheme, rest);
    }
    return null; // skema lain (wc:, http:, dll.) bukan tujuan pembayaran di sini
  }

  // Alamat polos.
  if (EVM_RE.test(raw)) {
    return { kind: 'address', address: raw, network: 'evm', warnings: [] };
  }
  if (BTC_RE.test(raw)) {
    return { kind: 'address', address: raw, network: 'bitcoin', warnings: [] };
  }
  if (TRON_RE.test(raw)) {
    return { kind: 'address', address: raw, network: 'tron', warnings: [] };
  }
  if (LTC_RE.test(raw)) {
    return { kind: 'address', address: raw, network: 'litecoin', warnings: [] };
  }
  if (BASE58_RE.test(raw)) {
    return {
      kind: 'address', address: raw, network: 'solana',
      warnings: ['Alamat ini terbaca sebagai alamat Solana. Pastikan memang jaringan Solana.'],
    };
  }
  return null;
}

/**
 * Peringatan bila jaringan hasil QR tidak cocok dengan aset terpilih.
 * Mengembalikan null bila cocok/ambigu-EVM. TIDAK mengganti aset apa pun.
 */
export function networkMismatchWarning(
  parsed: ParsedPayment,
  selectedNetworkId: string,
  networkNameOf: (id: string) => string,
): string | null {
  if (!parsed.network) {
    return 'Jaringan QR ini tidak dikenali/didukung. Periksa lagi sebelum mengirim — jangan asal kirim dari jaringan yang sedang terpilih.';
  }
  if (parsed.network === 'evm') {
    return EVM_NETWORKS.has(selectedNetworkId)
      ? null
      : `Alamat QR ini alamat EVM (0x…), tetapi aset terpilih di jaringan ${networkNameOf(selectedNetworkId)}. Pilih aset EVM (Ethereum/BNB/Polygon) dulu bila memang itu tujuannya.`;
  }
  if (parsed.network === selectedNetworkId) return null;
  return `QR ini untuk jaringan ${networkNameOf(parsed.network)}, tetapi aset terpilih di jaringan ${networkNameOf(selectedNetworkId)}. Aset TIDAK diganti otomatis — ganti pilihan aset manual bila memang benar, atau batalkan. Mengirim ke jaringan yang salah bisa menghilangkan aset permanen.`;
}
