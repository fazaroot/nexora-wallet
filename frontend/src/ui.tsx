// Komponen & helper UI bersama (dipakai App.tsx dan features.tsx).
// Tema orange-hitam soft v1.0.2 dipertahankan; logo kripto terbundel lokal
// (cryptocurrency-icons, CC0-1.0), tanpa fetch logo saat runtime.
import { useEffect, useId, useState } from 'react';
import btcLogo from 'cryptocurrency-icons/svg/color/btc.svg';
import ltcLogo from 'cryptocurrency-icons/svg/color/ltc.svg';
import ethLogo from 'cryptocurrency-icons/svg/color/eth.svg';
import bnbLogo from 'cryptocurrency-icons/svg/color/bnb.svg';
import polLogo from 'cryptocurrency-icons/svg/color/matic.svg';
import solLogo from 'cryptocurrency-icons/svg/color/sol.svg';
import trxLogo from 'cryptocurrency-icons/svg/color/trx.svg';
import usdtLogo from 'cryptocurrency-icons/svg/color/usdt.svg';
import { bridge, type GenericPreview, type PortfolioAsset } from './bridge';
import {
  alignVolumes, buildLineChart, candleChangePercent, candlesFromPoints,
  crosshairIndex, downsampleCandles, fmtChangePercent, fmtChartTime,
  fmtPriceAdaptive, fmtVolume, movingAverage, normalizeCandles, parseTimeMs,
  pickMaPeriods, priceDomain,
} from './chart';
import { riskLabel, type GuardAssessment, type UnusualActivity } from './guard';

export const NETWORK_LABEL: Record<string, string> = {
  bitcoin: 'Bitcoin',
  litecoin: 'Litecoin',
  ethereum: 'Ethereum',
  bnb: 'BNB Smart Chain',
  polygon: 'Polygon',
  solana: 'Solana',
  tron: 'Tron',
};

export function networkLabel(id: string): string {
  return NETWORK_LABEL[id] || id.replace(/_/g, ' ').replace(/\b\w/g, (c) => c.toUpperCase());
}

export const EVM_NETWORKS = [
  { id: 'ethereum', label: 'Ethereum', nativeSymbol: 'ETH' },
  { id: 'bnb', label: 'BNB Smart Chain', nativeSymbol: 'BNB' },
  { id: 'polygon', label: 'Polygon', nativeSymbol: 'POL' },
];

export const USDT_CONTRACT: Record<string, string> = {
  ethereum: '0xdAC17F958D2ee523a2206206994597C13D831ec7',
  bnb: '0x55d398326f99059fF775485246999027B3197955',
  polygon: '0xc2132D05D31c914a87C6611C10748AEb04B58e8F',
};

export function sanitizeErrorText(raw: string): string {
  // Pertahanan terakhir di UI: body HTML/JSON mentah dari RPC tidak
  // boleh tampil; buang tag, ratakan spasi, potong 160 karakter.
  const noTags = raw.replace(/<[^>]*>/g, ' ');
  const collapsed = noTags.replace(/\s+/g, ' ').trim();
  const relabeled = collapsed.replace(/^Input tidak valid:\s*(POST|GET) gagal:/, 'Koneksi jaringan gagal:');
  return relabeled.length > 160 ? `${relabeled.slice(0, 157).trimEnd()}…` : relabeled;
}

export function errText(e: unknown): string {
  return sanitizeErrorText(e instanceof Error ? e.message : String(e));
}

export function fmtUsd(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—';
  return `$${v.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
}

export function fmtDate(raw: string | null | undefined): string {
  if (!raw) return '—';
  // Data lama v1.0.0 memakai format "epoch:<detik>"; tetap diformat.
  const epochMatch = /^epoch:(\d+)$/.exec(raw.trim());
  const d = epochMatch ? new Date(Number(epochMatch[1]) * 1000) : new Date(raw);
  if (Number.isNaN(d.getTime())) return '—';
  return d.toLocaleString('id-ID', {
    day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit',
  });
}

export function txStatusLabel(status: string): string {
  const s = status.toLowerCase();
  if (s.includes('pend')) return 'Pending';
  if (s.includes('confirm') || s.includes('success') || s === 'ok') return 'Terkonfirmasi';
  if (s.includes('fail') || s.includes('error') || s.includes('revert')) return 'Gagal';
  return status;
}

export function txStatusClass(status: string): string {
  const s = status.toLowerCase();
  if (s.includes('pend')) return 'chip warn';
  if (s.includes('confirm') || s.includes('success') || s === 'ok') return 'chip ok';
  if (s.includes('fail') || s.includes('error') || s.includes('revert')) return 'chip danger';
  return 'chip';
}

export function directionLabel(direction: string): string {
  const d = direction.toLowerCase();
  if (d.includes('in') || d.includes('receive') || d.includes('masuk')) return 'Masuk';
  if (d.includes('out') || d.includes('send') || d.includes('keluar')) return 'Keluar';
  return direction;
}

async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    try {
      const ta = document.createElement('textarea');
      ta.value = text;
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.select();
      const ok = document.execCommand('copy');
      document.body.removeChild(ta);
      return ok;
    } catch {
      return false;
    }
  }
}

export function Icon({ d }: { d: string }) {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9"
      strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={d} />
    </svg>
  );
}

export const ICONS = {
  dashboard: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z',
  assets: 'M12 3l9 5-9 5-9-5 9-5zM3 13l9 5 9-5',
  send: 'M22 2L11 13M22 2l-7 20-4-9-9-4 20-7z',
  swap: 'M7 4L3 8l4 4M3 8h13M17 20l4-4-4-4M21 16H8',
  ai: 'M12 3a4 4 0 014 4v1a4 4 0 01-8 0V7a4 4 0 014-4zM5 21v-1a7 7 0 0114 0v1',
  settings:
    'M12 15a3 3 0 100-6 3 3 0 000 6zM19 12a7 7 0 00-.1-1.2l2-1.6-2-3.4-2.4 1a7 7 0 00-2-1.2L14 3h-4l-.5 2.6a7 7 0 00-2 1.2l-2.4-1-2 3.4 2 1.6A7 7 0 005 12c0 .4 0 .8.1 1.2l-2 1.6 2 3.4 2.4-1a7 7 0 002 1.2L10 21h4l.5-2.6a7 7 0 002-1.2l2.4 1 2-3.4-2-1.6c.1-.4.1-.8.1-1.2z',
  lock: 'M6 11V8a6 6 0 0112 0v3M5 11h14v10H5zM12 15v2',
  copy: 'M9 9h11v11H9zM5 15H4V4h11v1',
  check: 'M4 12.5l5 5L20 6.5',
  star: 'M12 3l2.7 5.6 6.1.8-4.4 4.3 1 6.1-5.4-2.9-5.4 2.9 1-6.1L3.2 9.4l6.1-.8L12 3z',
  trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6',
  alert: 'M12 3L2 20h20L12 3zM12 10v5M12 18.2v.3',
  shield: 'M12 3l8 3v6c0 4.5-3.2 7.7-8 9-4.8-1.3-8-4.5-8-9V6l8-3zM9 12l2 2 4-4',
  refresh: 'M21 12a9 9 0 11-2.6-6.4M21 3v6h-6',
  close: 'M6 6l12 12M18 6L6 18',
  external: 'M14 4h6v6M20 4L10 14M20 14v6H4V4h6',
  qr: 'M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h3v3h-3zM20 14v.01M14 20v.01M20 20v.01M7 7h.01M17 7h.01M7 17h.01',
  book: 'M5 3h13a1 1 0 011 1v17l-3-2-3 2-3-2-3 2V4a1 1 0 011-1zM9 8h6M9 12h6',
  bell: 'M18 16v-5a6 6 0 10-12 0v5l-2 3h16l-2-3zM10 21a2 2 0 004 0',
  chart: 'M4 20V10M10 20V4M16 20v-8M22 20H2',
  wallet: 'M3 7a2 2 0 012-2h13a1 1 0 011 1v2M3 7v11a2 2 0 002 2h15a1 1 0 001-1v-8a1 1 0 00-1-1H5a2 2 0 01-2-2zM16.5 14.5h.01',
  download: 'M12 3v12M6 11l6 6 6-6M4 21h16',
  upload: 'M12 15V3M6 9l6-6 6 6M4 21h16',
  link: 'M10 14a5 5 0 007.1 0l2.8-2.8a5 5 0 00-7.1-7.1L11 5.9M14 10a5 5 0 00-7.1 0L4.1 12.8a5 5 0 007.1 7.1L13 18.1',
  edit: 'M16.5 4.5l3 3L8 19H5v-3L16.5 4.5z',
  plus: 'M12 5v14M5 12h14',
  fingerprint: 'M12 11a3 3 0 013 3c0 2-.5 4-1 5M9 14c0 3-.5 5-1.5 6.5M5.5 10a7 7 0 0113 0c0 3-.3 5.5-1 8M12 8a6 6 0 00-6 6c0 2.5-.5 4.5-1.5 6',
};

export const ASSET_LOGOS: Record<string, string> = {
  BTC: btcLogo, LTC: ltcLogo, ETH: ethLogo, BNB: bnbLogo,
  POL: polLogo, MATIC: polLogo, SOL: solLogo, TRX: trxLogo, USDT: usdtLogo,
};

export const NETWORK_BADGE: Record<string, string> = {
  ethereum: 'ERC-20', bnb: 'BEP-20', polygon: 'Polygon',
  sepolia: 'Sepolia', 'bsc-testnet': 'BSC Testnet',
};

export function AssetLogo({ asset }: { asset: PortfolioAsset }) {
  const logo = ASSET_LOGOS[asset.symbol.toUpperCase()];
  const badge = asset.kind === 'token' ? NETWORK_BADGE[asset.network_id] : undefined;
  return (
    <span className="asset-logo-wrap" aria-hidden="true">
      {logo ? (
        <img className="asset-logo" src={logo} alt="" width={44} height={44} />
      ) : (
        <span className="asset-logo asset-logo-fallback">
          {asset.symbol.replace(/[^A-Za-z0-9]/g, '').slice(0, 2).toUpperCase() || '?'}
        </span>
      )}
      {badge ? <span className="asset-net-badge">{badge}</span> : null}
    </span>
  );
}

export function Logo() {
  return (
    <svg className="logo" viewBox="0 0 48 48" aria-hidden="true">
      <circle cx="24" cy="24" r="19" fill="none" stroke="#FF842E" strokeWidth="2.4"
        strokeDasharray="86 34" strokeLinecap="round" transform="rotate(-35 24 24)" />
      <circle cx="24" cy="24" r="11.5" fill="none" stroke="rgba(255,170,100,.55)" strokeWidth="1.6" />
      <circle cx="24" cy="24" r="5" fill="#FF842E" />
      <circle cx="39" cy="13" r="3" fill="#FFAA64" />
    </svg>
  );
}

export function Header({ sub, pill }: { sub: string; pill?: string }) {
  return (
    <header className="top">
      <Logo />
      <div>
        <h1>NEXORA <span>Wallet</span></h1>
        <p>{sub}</p>
      </div>
      {pill ? <span className="pill">{pill}</span> : null}
    </header>
  );
}

export function CopyButton({ text, label }: { text: string; label: string }) {
  const [state, setState] = useState<'idle' | 'ok' | 'fail'>('idle');
  return (
    <button
      type="button"
      className="btn small ghost"
      aria-label={label}
      onClick={async (e) => {
        e.stopPropagation();
        const ok = await copyText(text);
        setState(ok ? 'ok' : 'fail');
        window.setTimeout(() => setState('idle'), 2000);
      }}
    >
      <Icon d={state === 'ok' ? ICONS.check : ICONS.copy} />
      {state === 'ok' ? 'Tersalin' : state === 'fail' ? 'Gagal menyalin' : 'Salin'}
    </button>
  );
}

export function Warning({ children }: { children: React.ReactNode }) {
  return (
    <div className="warn-box" role="alert">
      <Icon d={ICONS.alert} />
      <div>{children}</div>
    </div>
  );
}

export function KvRow({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="kv-row">
      <span className="kv-label">{label}</span>
      <span className="kv-value">{children}</span>
    </div>
  );
}


export function shortAddr(addr: string, head = 6, tail = 4): string {
  if (!addr || addr.length <= head + tail + 1) return addr;
  return `${addr.slice(0, head)}…${addr.slice(-tail)}`;
}

// --- Notifikasi lokal ---
// Flag diisi App dari pengaturan; helper ini no-op bila notifikasi mati.
export const notificationsState = { enabled: false };

export function notifyUser(title: string, body: string): void {
  if (!notificationsState.enabled) return;
  void bridge.notify(title, body);
}

const watchedTx = new Set<string>();
/** Pantau status tx di riwayat (polling hemat) lalu notifikasi hasil akhir. */
export function watchTxStatus(txHash: string, label: string): void {
  if (!txHash || watchedTx.has(txHash)) return;
  watchedTx.add(txHash);
  let tries = 0;
  const tick = async () => {
    tries++;
    try {
      const { transactions } = await bridge.refreshHistory();
      const tx = transactions.find((t) => t.tx_hash === txHash);
      if (tx) {
        const st = tx.status.toLowerCase();
        if (st.includes('confirm') || st.includes('success') || st === 'ok') {
          notifyUser(`${label} terkonfirmasi`, `Transaksi ${shortAddr(txHash, 10, 6)} sudah terkonfirmasi jaringan.`);
          return;
        }
        if (st.includes('fail') || st.includes('error') || st.includes('revert')) {
          notifyUser(`${label} gagal`, `Transaksi ${shortAddr(txHash, 10, 6)} gagal di jaringan. Periksa Riwayat.`);
          return;
        }
      }
    } catch {
      // polling berikutnya mencoba lagi
    }
    if (tries < 12) window.setTimeout(() => void tick(), 20_000);
    else watchedTx.delete(txHash);
  };
  window.setTimeout(() => void tick(), 15_000);
}

// --- Grafik SVG: sparkline + chart trading candlestick/garis v1.1.1 ---
// Response backend v1.1.1 diperluas (candles/volumes opsional); field absen
// ditangani jujur: candle diturunkan dari points dan dilabeli, atau garis.
export interface PriceHistoryResponse {
  symbol?: string;
  days?: number;
  points?: { t: string | number; price: number }[];
  candles?: { t: string | number; open: number; high: number; low: number; close: number }[];
  volumes?: { t: string | number; volume: number }[];
  source?: string;
}

const priceCache = new Map<string, Promise<PriceHistoryResponse>>();
export function fetchPriceHistory(symbol: string, days: number): Promise<PriceHistoryResponse> {
  const key = `${symbol.toUpperCase()}:${days}`;
  let cached = priceCache.get(key);
  if (!cached) {
    cached = (bridge.priceHistory(symbol.toUpperCase(), days) as Promise<PriceHistoryResponse>)
      .then((r) => r ?? {});
    // Kegagalan tidak di-cache permanen: percobaan berikutnya boleh ulang.
    cached.catch(() => priceCache.delete(key));
    priceCache.set(key, cached);
  }
  return cached;
}

export function invalidatePriceHistory(symbol: string, days: number): void {
  priceCache.delete(`${symbol.toUpperCase()}:${days}`);
}

export function Sparkline({ symbol }: { symbol: string }) {
  const [values, setValues] = useState<number[] | null>(null);
  const [failed, setFailed] = useState(false);
  const rawId = useId().replace(/[^A-Za-z0-9]/g, '');
  const gradId = `spark-${symbol.replace(/[^A-Za-z0-9]/g, '')}-${rawId}`;
  useEffect(() => {
    let alive = true;
    fetchPriceHistory(symbol, 1)
      .then((r) => {
        if (!alive) return;
        const fromPoints = (r.points ?? []).map((p) => p.price);
        const fromCandles = normalizeCandles(r.candles).map((c) => c.close);
        setValues(fromPoints.length >= 2 ? fromPoints : fromCandles);
      })
      .catch(() => { if (alive) setFailed(true); });
    return () => { alive = false; };
  }, [symbol]);
  if (failed) return null;
  const chart = values ? buildLineChart(values, 72, 24, 2) : null;
  if (!chart) return <span className="sparkline-placeholder" aria-hidden="true" />;
  return (
    <svg className="sparkline" viewBox="0 0 72 24" aria-label={`Grafik harga ${symbol} 24 jam, ${fmtChangePercent(chart.changePercent)}`}>
      <defs>
        <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="#ff842e" stopOpacity="0.32" />
          <stop offset="100%" stopColor="#ff842e" stopOpacity="0.02" />
        </linearGradient>
      </defs>
      <path d={chart.areaPath} fill={`url(#${gradId})`} />
      <path d={chart.path} className={chart.up ? 'chart-line up' : 'chart-line down'} fill="none" />
    </svg>
  );
}

type ChartDays = 1 | 7 | 30;
type ChartMode = 'candle' | 'line';

const MA_COLORS: Record<number, string> = { 7: '#ffcf5c', 20: '#4cc9c0' };

export function PriceChart({ symbol }: { symbol: string }) {
  const [days, setDays] = useState<ChartDays>(1);
  const [mode, setMode] = useState<ChartMode>('candle');
  const [data, setData] = useState<PriceHistoryResponse | null>(null);
  const [error, setError] = useState('');
  const [retryNonce, setRetryNonce] = useState(0);
  const [selected, setSelected] = useState<number | null>(null);
  const gradId = `price-area-${useId().replace(/[^A-Za-z0-9]/g, '')}`;

  useEffect(() => {
    let alive = true;
    setData(null); setError(''); setSelected(null);
    fetchPriceHistory(symbol, days)
      .then((r) => { if (alive) setData(r); })
      .catch((e) => { if (alive) setError(errText(e)); });
    return () => { alive = false; };
  }, [symbol, days, retryNonce]);

  const retry = () => {
    invalidatePriceHistory(symbol, days);
    setRetryNonce((n) => n + 1);
  };

  const backendCandles = data ? normalizeCandles(data.candles) : [];
  const derived = backendCandles.length < 2 && data
    ? candlesFromPoints(data.points)
    : [];
  const rawCandles = backendCandles.length >= 2 ? backendCandles : derived;
  const candles = downsampleCandles(rawCandles, 90);
  const volumes = alignVolumes(candles, data?.volumes);
  const hasVolume = volumes.some((v) => v > 0);
  const closes = candles.map((c) => c.close);
  const maPeriods = pickMaPeriods(candles.length);
  const maSeries = maPeriods.map((p) => ({ period: p, values: movingAverage(closes, p) }));

  const domain = candles.length >= 2
    ? priceDomain([
        ...candles.flatMap((c) => [c.high, c.low]),
        ...maSeries.flatMap((m) => m.values.filter((v): v is number => v !== null)),
      ])
    : null;

  const first = candles[0];
  const last = candles[candles.length - 1];
  const periodChange = first && last && first.open !== 0
    ? ((last.close - first.open) / Math.abs(first.open)) * 100
    : null;
  const periodHigh = candles.length ? Math.max(...candles.map((c) => c.high)) : null;
  const periodLow = candles.length ? Math.min(...candles.map((c) => c.low)) : null;
  const shownIndex = selected !== null && selected < candles.length
    ? selected
    : candles.length - 1;
  const shown = candles[shownIndex];

  // Geometri viewBox tetap; SVG diskalakan responsif oleh CSS.
  const W = 340;
  const H = 212;
  const plotLeft = 4;
  const plotRight = 274; // ruang sumbu harga kanan + tag harga terakhir
  const plotTop = 8;
  const priceBottom = hasVolume ? 148 : 176;
  const volTop = 154;
  const volBottom = 182;
  const timeY = 200;
  const x = (i: number) => candles.length <= 1
    ? (plotLeft + plotRight) / 2
    : plotLeft + (i / (candles.length - 1)) * (plotRight - plotLeft);
  const y = (v: number) => domain
    ? plotTop + (1 - (v - domain.min) / (domain.max - domain.min)) * (priceBottom - plotTop)
    : plotTop;
  const stepX = candles.length > 1 ? (plotRight - plotLeft) / (candles.length - 1) : 10;
  const bodyW = Math.max(1.6, Math.min(9, stepX * 0.62));
  const maxVol = hasVolume ? Math.max(...volumes) : 0;

  const seriesPath = (values: (number | null)[]): string => {
    let d = '';
    values.forEach((v, i) => {
      if (v === null || !Number.isFinite(v)) return;
      d += `${d ? ' L' : 'M'}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
    });
    return d;
  };
  const linePath = seriesPath(closes);
  const areaPath = linePath
    ? `${linePath} L${x(candles.length - 1).toFixed(1)},${priceBottom} L${x(0).toFixed(1)},${priceBottom} Z`
    : '';

  const timeTickIdx = candles.length >= 2
    ? [...new Set([0, Math.floor((candles.length - 1) / 3),
        Math.floor(((candles.length - 1) * 2) / 3), candles.length - 1])]
    : [];

  const handlePointer = (e: React.PointerEvent<SVGSVGElement>) => {
    if (candles.length < 2) return;
    const rect = e.currentTarget.getBoundingClientRect();
    if (rect.width <= 0) return;
    const vx = ((e.clientX - rect.left) / rect.width) * W;
    setSelected(crosshairIndex(vx, plotLeft, plotRight - plotLeft, candles.length));
  };

  const dayLabel = days === 1 ? '24 jam' : days === 7 ? '7 hari' : '30 hari';

  return (
    <div className="chart-box">
      <div className="chart-head">
        <div className="chart-title-block">
          <span className="muted small-text">Harga {symbol} · {dayLabel}</span>
          {last ? (
            <span className="chart-last-price">{fmtPriceAdaptive(last.close)}</span>
          ) : null}
          {periodChange !== null ? (
            <span className={periodChange >= 0 ? 'ok-text chart-change' : 'error chart-change'}>
              {periodChange >= 0 ? '▲' : '▼'} {fmtChangePercent(periodChange)}
            </span>
          ) : null}
        </div>
        {periodHigh !== null && periodLow !== null ? (
          <div className="chart-hilo muted small-text">
            <span>Tinggi <strong>{fmtPriceAdaptive(periodHigh)}</strong></span>
            <span>Rendah <strong>{fmtPriceAdaptive(periodLow)}</strong></span>
          </div>
        ) : null}
      </div>

      <div className="chart-controls">
        <div className="segmented chart-seg" role="group" aria-label="Rentang grafik harga">
          {([1, 7, 30] as const).map((d) => (
            <button key={d} type="button" className={days === d ? 'seg active' : 'seg'}
              aria-pressed={days === d} onClick={() => setDays(d)}>
              {d === 1 ? '24J' : d === 7 ? '7H' : '30H'}
            </button>
          ))}
        </div>
        <div className="segmented chart-seg" role="group" aria-label="Mode grafik">
          <button type="button" className={mode === 'candle' ? 'seg active' : 'seg'}
            aria-pressed={mode === 'candle'} onClick={() => setMode('candle')}>
            Lilin
          </button>
          <button type="button" className={mode === 'line' ? 'seg active' : 'seg'}
            aria-pressed={mode === 'line'} onClick={() => setMode('line')}>
            Garis
          </button>
        </div>
      </div>

      {error ? (
        <div className="chart-empty">
          <p className="muted small-text">Grafik tidak tersedia: {error}</p>
          <button type="button" className="btn small ghost" onClick={retry}>
            <Icon d={ICONS.refresh} /> Coba Lagi
          </button>
        </div>
      ) : !data ? (
        <div className="chart-skeleton" role="status" aria-label="Memuat grafik harga">
          <span className="muted small-text">Memuat grafik harga…</span>
        </div>
      ) : candles.length < 2 || !domain || !shown ? (
        <div className="chart-empty">
          <p className="muted small-text">
            Grafik tidak tersedia: data harga {symbol} untuk {dayLabel} belum cukup
            dari sumber harga. Saldo dan kirim tidak terpengaruh.
          </p>
          <button type="button" className="btn small ghost" onClick={retry}>
            <Icon d={ICONS.refresh} /> Coba Lagi
          </button>
        </div>
      ) : (
        <>
          <div className="chart-ohlc" aria-live="polite">
            <span className="chart-ohlc-time">{fmtChartTime(shown.t, days)}</span>
            <span>Buka <strong>{fmtPriceAdaptive(shown.open)}</strong></span>
            <span>Tinggi <strong>{fmtPriceAdaptive(shown.high)}</strong></span>
            <span>Rendah <strong>{fmtPriceAdaptive(shown.low)}</strong></span>
            <span>Tutup <strong>{fmtPriceAdaptive(shown.close)}</strong></span>
            <span className={(candleChangePercent(shown) ?? 0) >= 0 ? 'ok-text' : 'error'}>
              {fmtChangePercent(candleChangePercent(shown))}
            </span>
            {hasVolume ? (
              <span>Vol <strong>{fmtVolume(volumes[shownIndex])}</strong></span>
            ) : null}
          </div>

          <svg
            className="price-chart trading-chart"
            viewBox={`0 0 ${W} ${H}`}
            role="img"
            tabIndex={0}
            aria-label={`Grafik ${mode === 'candle' ? 'lilin' : 'garis'} harga ${symbol} ${dayLabel}, perubahan ${fmtChangePercent(periodChange)}. Sentuh dan geser untuk melihat candle, atau gunakan tombol panah.`}
            onPointerDown={(e) => {
              e.currentTarget.setPointerCapture?.(e.pointerId);
              handlePointer(e);
            }}
            onPointerMove={(e) => { if (e.buttons > 0 || e.pointerType === 'mouse') handlePointer(e); }}
            onPointerUp={() => setSelected(null)}
            onPointerCancel={() => setSelected(null)}
            onPointerLeave={() => setSelected(null)}
            onKeyDown={(e) => {
              if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
                e.preventDefault();
                const cur = selected ?? candles.length - 1;
                const next = e.key === 'ArrowLeft' ? cur - 1 : cur + 1;
                setSelected(Math.min(candles.length - 1, Math.max(0, next)));
              } else if (e.key === 'Escape') {
                setSelected(null);
              }
            }}
          >
            <defs>
              <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stopColor="#ff842e" stopOpacity="0.30" />
                <stop offset="100%" stopColor="#ff842e" stopOpacity="0.02" />
              </linearGradient>
            </defs>

            {domain.ticks.map((tick, i) => (
              <g key={i}>
                <line x1={plotLeft} x2={plotRight} y1={y(tick)} y2={y(tick)} className="chart-grid" />
                <text x={W - 2} y={y(tick) + 3} textAnchor="end" className="chart-axis-text">
                  {fmtPriceAdaptive(tick)}
                </text>
              </g>
            ))}

            {hasVolume ? (
              <g aria-hidden="true">
                <text x={plotLeft} y={volTop - 2} className="chart-axis-text">
                  Vol maks {fmtVolume(maxVol)}
                </text>
                {candles.map((c, i) => {
                  const v = volumes[i];
                  if (!v || maxVol <= 0) return null;
                  const h = Math.max(1, (v / maxVol) * (volBottom - volTop));
                  return (
                    <rect key={i} x={x(i) - bodyW / 2} y={volBottom - h}
                      width={bodyW} height={h}
                      className={c.close >= c.open ? 'chart-vol up' : 'chart-vol down'} />
                  );
                })}
              </g>
            ) : null}

            {mode === 'line' ? (
              <>
                <path d={areaPath} fill={`url(#${gradId})`} />
                <path d={linePath} className="chart-line-main" fill="none" />
              </>
            ) : (
              candles.map((c, i) => {
                const up = c.close >= c.open;
                const bodyTop = y(Math.max(c.open, c.close));
                const bodyH = Math.max(1.2, Math.abs(y(c.open) - y(c.close)));
                return (
                  <g key={i} className={up ? 'candle up' : 'candle down'}>
                    <line x1={x(i)} x2={x(i)} y1={y(c.high)} y2={y(c.low)} className="candle-wick" />
                    <rect x={x(i) - bodyW / 2} y={bodyTop} width={bodyW} height={bodyH}
                      rx={Math.min(1.5, bodyW / 3)} className="candle-body" />
                  </g>
                );
              })
            )}

            {maSeries.map((m) => (
              <path key={m.period} d={seriesPath(m.values)} fill="none"
                stroke={MA_COLORS[m.period] ?? '#ffaa64'} strokeWidth="1.4"
                strokeLinejoin="round" strokeLinecap="round" opacity="0.9" />
            ))}

            {last ? (
              <g aria-hidden="true">
                <line x1={plotLeft} x2={plotRight} y1={y(last.close)} y2={y(last.close)}
                  className={(periodChange ?? 0) >= 0 ? 'chart-last-line up' : 'chart-last-line down'} />
                <rect x={plotRight + 3} y={y(last.close) - 8} width={W - plotRight - 5} height={16} rx={4}
                  className={(periodChange ?? 0) >= 0 ? 'chart-last-tag up' : 'chart-last-tag down'} />
                <text x={W - 4} y={y(last.close) + 3.5} textAnchor="end" className="chart-last-tag-text">
                  {fmtPriceAdaptive(last.close)}
                </text>
              </g>
            ) : null}

            {selected !== null ? (
              <g aria-hidden="true">
                <line x1={x(shownIndex)} x2={x(shownIndex)} y1={plotTop} y2={hasVolume ? volBottom : priceBottom}
                  className="chart-crosshair" />
                <line x1={plotLeft} x2={plotRight} y1={y(shown.close)} y2={y(shown.close)}
                  className="chart-crosshair" />
                <circle cx={x(shownIndex)} cy={y(shown.close)} r={3.4} className="chart-crosshair-dot" />
              </g>
            ) : null}

            {timeTickIdx.map((i) => (
              <text key={i} x={x(i)} y={timeY}
                textAnchor={i === 0 ? 'start' : i === candles.length - 1 ? 'end' : 'middle'}
                className="chart-axis-text">
                {fmtChartTime(candles[i].t, days)}
              </text>
            ))}
          </svg>

          <div className="chart-legend muted small-text">
            {maSeries.map((m) => {
              const lastMa = [...m.values].reverse().find((v) => v !== null) ?? null;
              return (
                <span key={m.period} className="chart-legend-item">
                  <span className="chart-legend-swatch" style={{ background: MA_COLORS[m.period] }} />
                  MA{m.period}{lastMa !== null ? ` ${fmtPriceAdaptive(lastMa)}` : ''}
                </span>
              );
            })}
            {derived.length >= 2 ? (
              <span>Lilin diturunkan dari titik harga sumber (bukan OHLC bursa).</span>
            ) : null}
            {data.source ? <span>Sumber: {data.source}</span> : null}
          </div>
        </>
      )}
    </div>
  );
}

export function PortfolioChart({ refreshKey }: { refreshKey: string }) {
  const [points, setPoints] = useState<{ t: string | number; total_usd: number }[] | null>(null);
  const [error, setError] = useState('');
  const gradId = `portfolio-area-${useId().replace(/[^A-Za-z0-9]/g, '')}`;
  useEffect(() => {
    let alive = true;
    bridge.portfolioHistory()
      .then((r) => { if (alive) setPoints(r.points ?? []); })
      .catch((e) => { if (alive) setError(errText(e)); });
    return () => { alive = false; };
  }, [refreshKey]);
  const values = points?.map((p) => p.total_usd) ?? null;
  const chart = values ? buildLineChart(values, 320, 96, 8) : null;
  if (error) {
    return <p className="muted small-text">Grafik nilai portofolio tidak tersedia: {error}</p>;
  }
  if (!points) {
    return (
      <div className="chart-skeleton small" role="status" aria-label="Memuat grafik portofolio">
        <span className="muted small-text">Memuat grafik portofolio…</span>
      </div>
    );
  }
  if (!chart) {
    return (
      <p className="muted small-text">
        Grafik nilai portofolio belum ada: riwayat nilai tercatat dari waktu ke
        waktu saat portofolio dimuat. Buka aplikasi lagi nanti untuk melihat trennya.
      </p>
    );
  }
  const firstT = parseTimeMs(points[0]?.t);
  const lastT = parseTimeMs(points[points.length - 1]?.t);
  return (
    <div className="chart-box">
      <div className="chart-head">
        <div className="chart-title-block">
          <span className="muted small-text">Nilai portofolio tercatat</span>
          <span className="chart-last-price">{fmtUsd(chart.last)}</span>
          <span className={chart.up ? 'ok-text chart-change' : 'error chart-change'}>
            {chart.up ? '▲' : '▼'} {fmtChangePercent(chart.changePercent)}
          </span>
        </div>
        <div className="chart-hilo muted small-text">
          <span>Tinggi <strong>{fmtUsd(chart.max)}</strong></span>
          <span>Rendah <strong>{fmtUsd(chart.min)}</strong></span>
        </div>
      </div>
      <svg className="price-chart" viewBox="0 0 320 96" role="img"
        aria-label={`Grafik nilai portofolio, perubahan ${fmtChangePercent(chart.changePercent)}`}>
        <defs>
          <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#ff842e" stopOpacity="0.32" />
            <stop offset="100%" stopColor="#ff842e" stopOpacity="0.02" />
          </linearGradient>
        </defs>
        {[0.25, 0.5, 0.75].map((f) => (
          <line key={f} x1={4} x2={316} y1={96 * f} y2={96 * f} className="chart-grid" />
        ))}
        <path d={chart.areaPath} fill={`url(#${gradId})`} />
        <path d={chart.path} className="chart-line-main" fill="none" />
      </svg>
      {firstT && lastT ? (
        <div className="chart-foot muted small-text">
          <span>{fmtChartTime(firstT, 30)}</span>
          <span>{fmtChartTime(lastT, 30)}</span>
        </div>
      ) : null}
    </div>
  );
}

/** Tampilan pratinjau generik SPL/TRC-20/revoke dari kontrak Rust. */
export function GenericPreviewView({ preview, title }: { preview: GenericPreview; title: string }) {
  const extraKeys = Object.keys(preview).filter((k) =>
    /rent|energy|bandwidth|ata|resource|fee|total|amount/i.test(k) &&
    !['fee_display', 'total_display', 'amount_display'].includes(k) &&
    (typeof preview[k] === 'string' || typeof preview[k] === 'number'),
  );
  const labelOf = (k: string) =>
    ({
      ata_rent_display: 'Rent akun token (ATA) baru',
      ata_rent: 'Rent akun token (ATA) baru',
      rent_display: 'Rent',
      energy_display: 'Estimasi energy',
      energy: 'Estimasi energy',
      bandwidth_display: 'Estimasi bandwidth',
      bandwidth: 'Estimasi bandwidth',
    } as Record<string, string>)[k] ?? k.replace(/_/g, ' ');
  return (
    <div className="inspect-box">
      <h3 className="subhead">{title}</h3>
      {preview.network_name ? <KvRow label="Jaringan">{preview.network_name}</KvRow> : null}
      {preview.from ? <KvRow label="Dari"><span className="mono break">{preview.from}</span></KvRow> : null}
      {preview.to ? <KvRow label="Ke"><span className="mono break">{preview.to}</span></KvRow> : null}
      {preview.amount_display ? (
        <KvRow label="Jumlah">{preview.amount_display} {preview.symbol ?? ''}</KvRow>
      ) : null}
      {preview.fee_display ? <KvRow label="Biaya jaringan (fee)">{preview.fee_display}</KvRow> : null}
      {preview.total_display ? <KvRow label="Total">{preview.total_display}</KvRow> : null}
      {extraKeys.map((k) => (
        <KvRow key={k} label={labelOf(k)}>{String(preview[k])}</KvRow>
      ))}
      {(preview.warnings ?? []).map((w, i) => (
        <p className="warn-text" key={i}>{w}</p>
      ))}
    </div>
  );
}

/**
 * Panel Signing Guard anti-drain v1.1.1: ringkasan manusiawi, simulasi,
 * temuan pola drain, pengakuan wajib untuk risiko tinggi, penjelasan
 * blocked + jalan keluar aman, dan edukasi frasa pemulihan.
 */
export function SigningGuardPanel({
  assessment,
  acks,
  onAckChange,
  domain,
  peerName,
  isNewSession,
  showSessionExit,
}: {
  assessment: GuardAssessment;
  acks: Record<string, boolean>;
  onAckChange: (ackText: string, checked: boolean) => void;
  /** Domain/URL dApp bila diketahui; ditampilkan besar. */
  domain?: string;
  peerName?: string;
  isNewSession?: boolean;
  /** Tampilkan jalan keluar sesi (tolak/putuskan/revoke) saat blocked. */
  showSessionExit?: boolean;
}) {
  const { summary, simulation, findings } = assessment;
  const riskClass =
    assessment.risk === 'critical' || assessment.risk === 'high'
      ? 'guard-high'
      : assessment.risk === 'medium'
        ? 'guard-medium'
        : 'guard-low';
  return (
    <div className={`guard-panel ${riskClass}`} role="group" aria-label="Pemeriksaan keamanan tanda tangan">
      {domain || peerName ? (
        <div className="guard-domain">
          <span className="muted small-text">Permintaan dari dApp</span>
          <span className="guard-domain-name break">{domain || peerName}</span>
          {domain && peerName ? <span className="muted small-text">{peerName}</span> : null}
          {isNewSession ? (
            <span className="chip warn">Sesi baru — pertama kali terhubung</span>
          ) : null}
        </div>
      ) : isNewSession ? (
        <p><span className="chip warn">Sesi baru — pertama kali terhubung</span></p>
      ) : null}

      <div className="guard-head">
        <Icon d={ICONS.shield} />
        <strong>Pemeriksaan Keamanan</strong>
        <span className={`chip ${assessment.risk === 'low' ? 'ok' : assessment.risk === 'medium' ? 'warn' : 'danger'}`}>
          {riskLabel(assessment.risk)}
        </span>
      </div>
      <p className="muted small-text">
        {assessment.source === 'local'
          ? 'Analisis lokal di perangkat (decode fungsi & pola drain); guard server belum tersedia untuk permintaan ini.'
          : assessment.source === 'backend+local'
            ? 'Guard server + analisis lokal di perangkat.'
            : 'Guard server aplikasi.'}
      </p>

      {summary.function_name || summary.token || summary.amount_display ||
      summary.spender || summary.to || summary.native_value_display || summary.contract ? (
        <div className="guard-summary">
          {summary.function_name ? <KvRow label="Fungsi">{summary.function_name}</KvRow> : null}
          {summary.token ? <KvRow label="Token">{summary.token}</KvRow> : null}
          {summary.amount_display ? <KvRow label="Jumlah">{summary.amount_display}</KvRow> : null}
          {summary.spender ? (
            <KvRow label="Spender/operator">
              <span className="mono break">{summary.spender}</span>
            </KvRow>
          ) : null}
          {summary.to ? (
            <KvRow label="Penerima"><span className="mono break">{summary.to}</span></KvRow>
          ) : null}
          {summary.native_value_display ? (
            <KvRow label="Nilai native">{summary.native_value_display}</KvRow>
          ) : null}
          {summary.contract ? (
            <KvRow label="Kontrak">
              <span className="mono break">{summary.contract}</span>
              {summary.contract_label ? (
                <span className="block-text muted small-text">{summary.contract_label}</span>
              ) : null}
              {summary.contract_verified === true ? (
                <span className="chip ok block-chip">Kontrak dikenal/terverifikasi</span>
              ) : summary.contract_verified === false ? (
                <span className="chip danger block-chip">Kontrak tak dikenal/belum terverifikasi</span>
              ) : null}
            </KvRow>
          ) : summary.contract_label ? (
            <KvRow label="Kontrak">{summary.contract_label}</KvRow>
          ) : null}
        </div>
      ) : null}

      {simulation ? (
        simulation.ok ? (
          <p className="ok-text small-text">
            Simulasi berhasil: transaksi diperkirakan tidak revert. Simulasi bukan
            jaminan aman — tetap periksa fungsi, spender, dan jumlah di atas.
          </p>
        ) : (
          <p className="error small-text">
            Simulasi GAGAL{simulation.revert_reason ? `: ${sanitizeErrorText(simulation.revert_reason)}` : ''}.
            Transaksi kemungkinan revert dan tetap membakar fee; menolak adalah pilihan aman.
          </p>
        )
      ) : (
        <p className="muted small-text">Hasil simulasi tidak tersedia untuk permintaan ini.</p>
      )}

      {findings.map((f, i) => (
        <div key={`${f.code}-${i}`}
          className={`guard-finding ${f.severity === 'high' || f.severity === 'critical' ? 'danger' : f.severity === 'warn' ? 'warn' : 'info'}`}>
          <strong>{f.title}</strong>
          {f.detail ? <p>{f.detail}</p> : null}
        </div>
      ))}

      {assessment.blocked ? (
        <div className="danger-box">
          <div className="danger-box-title">
            <Icon d={ICONS.alert} /> Permintaan Diblokir
          </div>
          <p>{assessment.blockReason}</p>
          <p>
            Jalan keluar aman: <strong>tolak permintaan ini</strong>
            {showSessionExit
              ? ', putuskan sesi dApp di Pengaturan → WalletConnect → Sesi Aktif, dan cabut approval mencurigakan di menu Aset → Approval Token'
              : ' dan jangan ulangi dari tautan/situs yang sama'}
            . dApp yang sah tidak akan memaksa tanda tangan pola drain.
          </p>
        </div>
      ) : assessment.ackTexts.length > 0 ? (
        <div className="guard-acks">
          {assessment.ackTexts.map((text) => (
            <label className="check-row guard-ack" key={text}>
              <input
                type="checkbox"
                checked={acks[text] === true}
                onChange={(e) => onAckChange(text, e.target.checked)}
              />
              <span>{text}</span>
            </label>
          ))}
          <p className="muted small-text">
            Tombol setuju aktif setelah semua pengakuan di atas dicentang dan kata
            sandi vault diisi.
          </p>
        </div>
      ) : null}

      <p className="guard-education">
        Ingat: dApp yang sah <strong>tidak pernah</strong> meminta frasa pemulihan
        (seed phrase) atau kunci privat. Siapa pun yang memintanya adalah penipu.
      </p>
    </div>
  );
}

/** Banner mencolok aktivitas tidak biasa (saldo keluar bukan dari aplikasi). */
export function UnusualActivityBanner({
  activity,
  onOpenHistory,
  onOpenSecurity,
}: {
  activity: UnusualActivity;
  onOpenHistory?: () => void;
  onOpenSecurity?: () => void;
}) {
  if (!activity.active) return null;
  return (
    <div className="danger-box unusual-banner" role="alert">
      <div className="danger-box-title">
        <Icon d={ICONS.alert} /> Aktivitas Tidak Biasa Terdeteksi
      </div>
      <p>{activity.message}</p>
      <p>
        Bila ini bukan kamu: jangan tanda tangani apa pun dari dApp, putuskan sesi
        WalletConnect, dan ikuti panduan darurat “Wallet terindikasi bocor” di
        Pusat Keamanan.
      </p>
      {onOpenHistory || onOpenSecurity ? (
        <div className="btn-row">
          {onOpenHistory ? (
            <button type="button" className="btn small danger" onClick={onOpenHistory}>
              Lihat Riwayat
            </button>
          ) : null}
          {onOpenSecurity ? (
            <button type="button" className="btn small ghost" onClick={onOpenSecurity}>
              Pusat Keamanan
            </button>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
