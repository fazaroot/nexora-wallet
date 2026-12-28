// Logika murni deteksi perubahan saldo untuk notifikasi lokal.
// Snapshot dibandingkan antar-polling portofolio; hanya perubahan berarti
// yang dilaporkan supaya notifikasi tidak berisik karena debu (dust).

export interface BalanceEntry {
  symbol: string;
  networkId: string;
  /** Saldo numerik (parse dari balance_display); null bila belum terbaca. */
  balance: number | null;
  usdValue: number | null;
}

export type BalanceSnapshot = Record<string, BalanceEntry>;

export interface BalanceChange {
  key: string;
  symbol: string;
  networkId: string;
  from: number;
  to: number;
  delta: number;
  /** Persen perubahan terhadap saldo awal; null bila awal 0. */
  percent: number | null;
  usdDelta: number | null;
  direction: 'masuk' | 'keluar';
}

export interface AssetLike {
  id: string | number;
  network_id: string;
  symbol: string;
  contract_address: string | null;
  balance_display: string | null;
  usd_value: number | null;
  error: string | null;
}

/** Parse balance_display ("1,234.5" / "0.001") menjadi angka; null bila gagal. */
export function parseBalanceDisplay(raw: string | null | undefined): number | null {
  if (!raw) return null;
  const cleaned = raw.replace(/[^0-9.,-]/g, '').trim();
  if (!cleaned) return null;
  // Format Rust memakai titik desimal; koma hanya pemisah ribuan bila ada titik.
  const normalized = cleaned.includes('.')
    ? cleaned.replace(/,/g, '')
    : cleaned.replace(',', '.');
  const n = Number(normalized);
  return Number.isFinite(n) ? n : null;
}

export function snapshotFromAssets(assets: readonly AssetLike[]): BalanceSnapshot {
  const out: BalanceSnapshot = {};
  for (const a of assets) {
    const key = `${a.network_id}:${a.contract_address?.toLowerCase() ?? 'native'}:${a.symbol}`;
    out[key] = {
      symbol: a.symbol,
      networkId: a.network_id,
      // Aset error tidak dianggap saldo 0 — tandai belum terbaca.
      balance: a.error ? null : parseBalanceDisplay(a.balance_display),
      usdValue: a.error ? null : a.usd_value,
    };
  }
  return out;
}

export interface ChangeThresholds {
  /** Minimal persen perubahan saldo (default 1%). */
  minPercent?: number;
  /** Minimal nilai USD perubahan bila harga diketahui (default $0,50). */
  minUsd?: number;
}

/**
 * Perubahan berarti antar dua snapshot.
 * Aturan: saldo awal & akhir harus terbaca; perubahan persen >= minPercent
 * (atau dari 0 menjadi >0); dan bila nilai USD diketahui, |usdDelta| >= minUsd.
 * Tanpa harga USD, persen saja yang menentukan.
 */
export function detectBalanceChanges(
  prev: BalanceSnapshot,
  next: BalanceSnapshot,
  thresholds: ChangeThresholds = {},
): BalanceChange[] {
  const minPercent = thresholds.minPercent ?? 1;
  const minUsd = thresholds.minUsd ?? 0.5;
  const changes: BalanceChange[] = [];
  for (const [key, cur] of Object.entries(next)) {
    const before = prev[key];
    if (!before || before.balance === null || cur.balance === null) continue;
    const delta = cur.balance - before.balance;
    if (delta === 0) continue;
    const percent =
      before.balance !== 0 ? (delta / Math.abs(before.balance)) * 100 : null;
    const percentOk =
      percent !== null ? Math.abs(percent) >= minPercent : cur.balance > 0;
    if (!percentOk) continue;
    const usdDelta =
      before.usdValue !== null && cur.usdValue !== null
        ? cur.usdValue - before.usdValue
        : null;
    if (usdDelta !== null && Math.abs(usdDelta) < minUsd) continue;
    changes.push({
      key,
      symbol: cur.symbol,
      networkId: cur.networkId,
      from: before.balance,
      to: cur.balance,
      delta,
      percent,
      usdDelta,
      direction: delta > 0 ? 'masuk' : 'keluar',
    });
  }
  return changes;
}
