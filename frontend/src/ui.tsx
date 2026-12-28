// Komponen & helper UI bersama (dipakai App.tsx dan features.tsx).
// Tema orange-hitam soft v1.0.2 dipertahankan; logo kripto terbundel lokal
// (cryptocurrency-icons, CC0-1.0), tanpa fetch logo saat runtime.
import { useEffect, useState } from 'react';
import btcLogo from 'cryptocurrency-icons/svg/color/btc.svg';
import ltcLogo from 'cryptocurrency-icons/svg/color/ltc.svg';
import ethLogo from 'cryptocurrency-icons/svg/color/eth.svg';
import bnbLogo from 'cryptocurrency-icons/svg/color/bnb.svg';
import polLogo from 'cryptocurrency-icons/svg/color/matic.svg';
import solLogo from 'cryptocurrency-icons/svg/color/sol.svg';
import trxLogo from 'cryptocurrency-icons/svg/color/trx.svg';
import usdtLogo from 'cryptocurrency-icons/svg/color/usdt.svg';
import { bridge, type GenericPreview, type PortfolioAsset } from './bridge';
import { buildLineChart, fmtChangePercent } from './chart';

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

// --- Grafik SVG ---
const priceCache = new Map<string, Promise<{ t: string | number; price: number }[]>>();
export function fetchPriceHistory(symbol: string, days: number) {
  const key = `${symbol.toUpperCase()}:${days}`;
  let cached = priceCache.get(key);
  if (!cached) {
    cached = bridge.priceHistory(symbol.toUpperCase(), days).then((r) => r.points);
    // Kegagalan tidak di-cache permanen: percobaan berikutnya boleh ulang.
    cached.catch(() => priceCache.delete(key));
    priceCache.set(key, cached);
  }
  return cached;
}

export function Sparkline({ symbol }: { symbol: string }) {
  const [values, setValues] = useState<number[] | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let alive = true;
    fetchPriceHistory(symbol, 1)
      .then((pts) => { if (alive) setValues(pts.map((p) => p.price)); })
      .catch(() => { if (alive) setFailed(true); });
    return () => { alive = false; };
  }, [symbol]);
  if (failed) return null;
  const chart = values ? buildLineChart(values, 72, 24, 2) : null;
  if (!chart) return <span className="sparkline-placeholder" aria-hidden="true" />;
  return (
    <svg className="sparkline" viewBox="0 0 72 24" aria-label={`Grafik harga ${symbol} 24 jam, ${fmtChangePercent(chart.changePercent)}`}>
      <path d={chart.areaPath} className={chart.up ? 'chart-area up' : 'chart-area down'} />
      <path d={chart.path} className={chart.up ? 'chart-line up' : 'chart-line down'} fill="none" />
    </svg>
  );
}

export function PriceChart({ symbol }: { symbol: string }) {
  const [days, setDays] = useState<1 | 7>(1);
  const [values, setValues] = useState<number[] | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    let alive = true;
    setValues(null); setError('');
    fetchPriceHistory(symbol, days)
      .then((pts) => { if (alive) setValues(pts.map((p) => p.price)); })
      .catch((e) => { if (alive) setError(errText(e)); });
    return () => { alive = false; };
  }, [symbol, days]);
  const chart = values ? buildLineChart(values, 320, 110, 6) : null;
  return (
    <div className="chart-box">
      <div className="chart-head">
        <span className="muted small-text">Harga {symbol}</span>
        {chart ? (
          <span className={chart.up ? 'ok-text' : 'error'}>
            {fmtChangePercent(chart.changePercent)} ({days === 1 ? '24 jam' : '7 hari'})
          </span>
        ) : null}
        <div className="segmented chart-seg" role="group" aria-label="Rentang grafik harga">
          {([1, 7] as const).map((d) => (
            <button key={d} type="button" className={days === d ? 'seg active' : 'seg'}
              aria-pressed={days === d} onClick={() => setDays(d)}>
              {d === 1 ? '24j' : '7h'}
            </button>
          ))}
        </div>
      </div>
      {error ? (
        <p className="muted small-text">Grafik tidak tersedia: {error}</p>
      ) : !values ? (
        <p className="muted small-text">Memuat grafik harga…</p>
      ) : !chart ? (
        <p className="muted small-text">Grafik tidak tersedia (data harga belum cukup).</p>
      ) : (
        <>
          <svg className="price-chart" viewBox="0 0 320 110" role="img"
            aria-label={`Grafik harga ${symbol} ${days === 1 ? '24 jam' : '7 hari'}, perubahan ${fmtChangePercent(chart.changePercent)}`}>
            <path d={chart.areaPath} className={chart.up ? 'chart-area up' : 'chart-area down'} />
            <path d={chart.path} className={chart.up ? 'chart-line up' : 'chart-line down'} fill="none" />
          </svg>
          <div className="chart-foot muted small-text">
            <span>Rendah {fmtUsd(chart.min)}</span>
            <span>Tinggi {fmtUsd(chart.max)}</span>
          </div>
        </>
      )}
    </div>
  );
}

export function PortfolioChart({ refreshKey }: { refreshKey: string }) {
  const [values, setValues] = useState<number[] | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    let alive = true;
    bridge.portfolioHistory()
      .then((r) => { if (alive) setValues(r.points.map((p) => p.total_usd)); })
      .catch((e) => { if (alive) setError(errText(e)); });
    return () => { alive = false; };
  }, [refreshKey]);
  const chart = values ? buildLineChart(values, 320, 90, 6) : null;
  if (error) {
    return <p className="muted small-text">Grafik nilai portofolio tidak tersedia: {error}</p>;
  }
  if (!values) return <p className="muted small-text">Memuat grafik portofolio…</p>;
  if (!chart) {
    return (
      <p className="muted small-text">
        Grafik nilai portofolio belum ada: riwayat nilai tercatat dari waktu ke
        waktu saat portofolio dimuat. Buka aplikasi lagi nanti untuk melihat trennya.
      </p>
    );
  }
  return (
    <div className="chart-box">
      <div className="chart-head">
        <span className="muted small-text">Nilai portofolio tercatat</span>
        <span className={chart.up ? 'ok-text' : 'error'}>{fmtChangePercent(chart.changePercent)}</span>
      </div>
      <svg className="price-chart" viewBox="0 0 320 90" role="img"
        aria-label={`Grafik nilai portofolio, perubahan ${fmtChangePercent(chart.changePercent)}`}>
        <path d={chart.areaPath} className={chart.up ? 'chart-area up' : 'chart-area down'} />
        <path d={chart.path} className={chart.up ? 'chart-line up' : 'chart-line down'} fill="none" />
      </svg>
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
