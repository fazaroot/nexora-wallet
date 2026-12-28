// Logika murni WalletConnect v2 untuk UI (parse URI pairing, pemetaan
// chain, ringkasan request). Tanpa library WalletConnect di file ini supaya
// bisa diuji di node dan tidak membebani bundle awal.

// Project ID WalletConnect bawaan milik Astr (identifier publik, bukan
// rahasia): fallback bila setting wc_project_id kosong, bisa diganti di
// Pengaturan.
export const DEFAULT_WC_PROJECT_ID = 'aca2201c867450561da0bef88fa3da49';

export interface WcPairingUri {
  topic: string;
  version: number;
  relayProtocol: string;
  symKey: string;
  expiryTimestamp?: number;
}

/** Parse URI pairing wc:<topic>@2?relay-protocol=irn&symKey=… ; null bila invalid. */
export function parseWcUri(text: string): WcPairingUri | null {
  const raw = text.trim();
  const m = /^wc:([0-9a-fA-F]{64})@(\d+)\?(.+)$/.exec(raw);
  if (!m) return null;
  const params = new URLSearchParams(m[3]);
  const relayProtocol = params.get('relay-protocol') ?? '';
  const symKey = params.get('symKey') ?? '';
  if (!relayProtocol || !/^[0-9a-fA-F]{64}$/.test(symKey)) return null;
  const expiryRaw = params.get('expiryTimestamp');
  return {
    topic: m[1].toLowerCase(),
    version: Number(m[2]),
    relayProtocol,
    symKey: symKey.toLowerCase(),
    expiryTimestamp: expiryRaw && /^\d+$/.test(expiryRaw) ? Number(expiryRaw) : undefined,
  };
}

/** Jaringan EVM yang didukung wallet ini untuk WalletConnect. */
export const WC_SUPPORTED_CHAINS: Record<string, string> = {
  'eip155:1': 'ethereum',
  'eip155:56': 'bnb',
  'eip155:137': 'polygon',
  'eip155:11155111': 'sepolia',
  'eip155:97': 'bsc-testnet',
};

export const WC_SUPPORTED_METHODS = [
  'personal_sign',
  'eth_signTypedData_v4',
  'eth_sendTransaction',
] as const;

export const WC_SUPPORTED_EVENTS = ['chainChanged', 'accountsChanged'] as const;

/** 'eip155:56' -> 'bnb'; null bila chain tidak didukung. */
export function caipChainToNetwork(caip: string): string | null {
  return WC_SUPPORTED_CHAINS[caip] ?? null;
}

/** 'bnb' -> 'eip155:56'; null bila jaringan bukan EVM yang didukung. */
export function networkToCaipChain(networkId: string): string | null {
  for (const [caip, id] of Object.entries(WC_SUPPORTED_CHAINS)) {
    if (id === networkId) return caip;
  }
  return null;
}

export function chainLabel(caip: string): string {
  const names: Record<string, string> = {
    'eip155:1': 'Ethereum (chain 1)',
    'eip155:56': 'BNB Smart Chain (chain 56)',
    'eip155:137': 'Polygon (chain 137)',
    'eip155:11155111': 'Sepolia Testnet (chain 11155111)',
    'eip155:97': 'BSC Testnet (chain 97)',
  };
  return names[caip] ?? caip;
}

/** Dekode pesan personal_sign (hex 0x… atau teks biasa) untuk pratinjau. */
export function decodeSignMessage(raw: string): { text: string; isHex: boolean } {
  const s = raw.trim();
  if (/^0x([0-9a-fA-F]{2})+$/.test(s)) {
    try {
      const bytes = new Uint8Array(
        (s.slice(2).match(/.{2}/g) ?? []).map((h) => parseInt(h, 16)),
      );
      const text = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
      // Hanya tampilkan sebagai teks bila mayoritas karakter tercetak.
      const printable = [...text].filter(
        (c) => c === '\n' || c === '\r' || c === '\t' || (c >= ' ' && c !== '\u007f'),
      ).length;
      if (text.length > 0 && printable / text.length >= 0.9) {
        return { text, isHex: true };
      }
    } catch {
      // jatuh ke tampilan hex mentah
    }
    return { text: s, isHex: true };
  }
  return { text: s, isHex: false };
}

export interface WcTxSummary {
  to: string;
  valueWei: string;
  valueEther: string;
  data: string;
  hasData: boolean;
}

/** Ringkas parameter eth_sendTransaction dari dApp untuk modal pratinjau. */
export function summarizeWcTransaction(params: unknown): WcTxSummary | null {
  const tx = Array.isArray(params) ? params[0] : params;
  if (!tx || typeof tx !== 'object') return null;
  const t = tx as Record<string, unknown>;
  const to = typeof t.to === 'string' ? t.to : '';
  if (!/^0x[0-9a-fA-F]{40}$/.test(to)) return null;
  let valueWei = '0';
  if (typeof t.value === 'string' && t.value.trim()) {
    const v = t.value.trim();
    try {
      valueWei = (v.startsWith('0x') ? BigInt(v) : BigInt(v)).toString();
    } catch {
      return null;
    }
  } else if (typeof t.value === 'number' && Number.isFinite(t.value)) {
    valueWei = BigInt(Math.trunc(t.value)).toString();
  }
  const data = typeof t.data === 'string' && t.data ? t.data : '0x';
  const wei = BigInt(valueWei);
  const str = wei.toString().padStart(19, '0');
  const int = str.slice(0, -18).replace(/^0+(?=\d)/, '');
  const frac = str.slice(-18).replace(/0+$/, '');
  return {
    to,
    valueWei,
    valueEther: frac ? `${int}.${frac}` : int,
    data,
    hasData: data !== '0x' && data.length > 2,
  };
}

/** Ambil alamat dari params personal_sign [message, address] (urutan bisa terbalik). */
export function personalSignParts(params: unknown): { message: string; address: string } | null {
  if (!Array.isArray(params) || params.length < 2) return null;
  const [a, b] = params as unknown[];
  if (typeof a !== 'string' || typeof b !== 'string') return null;
  if (/^0x[0-9a-fA-F]{40}$/.test(b)) return { message: a, address: b };
  if (/^0x[0-9a-fA-F]{40}$/.test(a)) return { message: b, address: a };
  return null;
}
