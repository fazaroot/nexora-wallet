// Logika murni grafik SVG (sparkline & garis) tanpa library.
// Semua fungsi aman untuk data kosong/rata: kembalikan null, UI menampilkan
// teks jujur "grafik tidak tersedia".

export interface LineChart {
  /** Path SVG polyline, mis. "M2,20 L40,8 …" */
  path: string;
  /** Path area di bawah garis (untuk fill transparan). */
  areaPath: string;
  min: number;
  max: number;
  first: number;
  last: number;
  /** Perubahan persen first->last; null bila first 0. */
  changePercent: number | null;
  up: boolean;
}

function cleanValues(values: readonly number[]): number[] {
  return values.filter((v) => Number.isFinite(v));
}

/** Turunkan jumlah titik agar path ringan, mempertahankan titik pertama/terakhir. */
export function downsample(values: readonly number[], maxPoints = 90): number[] {
  const vals = cleanValues(values);
  if (vals.length <= maxPoints || maxPoints < 2) return vals;
  const out: number[] = [];
  const step = (vals.length - 1) / (maxPoints - 1);
  for (let i = 0; i < maxPoints; i++) {
    out.push(vals[Math.round(i * step)]);
  }
  return out;
}

/**
 * Bangun path garis SVG dari deret nilai.
 * width/height = viewBox; pad = ruang tepi. Null bila < 2 nilai valid.
 */
export function buildLineChart(
  values: readonly number[],
  width = 300,
  height = 80,
  pad = 4,
): LineChart | null {
  const vals = downsample(values);
  if (vals.length < 2) return null;
  const min = Math.min(...vals);
  const max = Math.max(...vals);
  const span = max - min;
  const innerW = Math.max(1, width - pad * 2);
  const innerH = Math.max(1, height - pad * 2);
  const x = (i: number) => pad + (i / (vals.length - 1)) * innerW;
  const y = (v: number) =>
    span === 0 ? height / 2 : pad + (1 - (v - min) / span) * innerH;
  const pts = vals.map((v, i) => `${x(i).toFixed(1)},${y(v).toFixed(1)}`);
  const path = `M${pts.join(' L')}`;
  const areaPath = `${path} L${x(vals.length - 1).toFixed(1)},${height} L${x(0).toFixed(1)},${height} Z`;
  const first = vals[0];
  const last = vals[vals.length - 1];
  return {
    path,
    areaPath,
    min,
    max,
    first,
    last,
    changePercent: first !== 0 ? ((last - first) / Math.abs(first)) * 100 : null,
    up: last >= first,
  };
}

/** Format persen perubahan dengan tanda, format Indonesia (koma desimal). */
export function fmtChangePercent(p: number | null): string {
  if (p === null || !Number.isFinite(p)) return '—';
  const sign = p > 0 ? '+' : p < 0 ? '−' : '';
  return `${sign}${Math.abs(p).toFixed(2).replace('.', ',')}%`;
}

// --- v1.1.1: candlestick trading (OHLC, MA, volume, crosshair) ---

export interface PricePointLike {
  t: string | number;
  price: number;
}

export interface Candle {
  /** Waktu mulai candle, epoch milidetik; 0 bila sumber tidak memberi waktu valid. */
  t: number;
  open: number;
  high: number;
  low: number;
  close: number;
}

export interface VolumePoint {
  t: string | number;
  volume: number;
}

/**
 * Parse waktu dari backend: epoch detik/milidetik (angka atau string),
 * format lama "epoch:<detik>", atau string tanggal ISO. Null bila tidak valid.
 */
export function parseTimeMs(t: string | number | null | undefined): number | null {
  if (t === null || t === undefined) return null;
  if (typeof t === 'number') {
    if (!Number.isFinite(t) || t <= 0) return null;
    // < 1e11 dianggap detik (tahun 5138 dalam ms tidak masuk akal untuk harga).
    return t < 1e11 ? t * 1000 : t;
  }
  const s = t.trim();
  if (!s) return null;
  const epochMatch = /^epoch:(\d+(?:\.\d+)?)$/.exec(s);
  if (epochMatch) return parseTimeMs(Number(epochMatch[1]));
  if (/^\d+(?:\.\d+)?$/.test(s)) return parseTimeMs(Number(s));
  const d = new Date(s);
  return Number.isNaN(d.getTime()) ? null : d.getTime();
}

function isFinitePositive(v: unknown): v is number {
  return typeof v === 'number' && Number.isFinite(v) && v > 0;
}

/**
 * Normalisasi candle mentah dari backend: buang yang tidak valid, paksa
 * high >= max(open,close) dan low <= min(open,close), urutkan per waktu,
 * gabungkan candle dengan waktu sama (open pertama, close terakhir).
 */
export function normalizeCandles(
  raw: readonly { t: string | number; open: number; high: number; low: number; close: number }[] | null | undefined,
): Candle[] {
  if (!raw) return [];
  const cleaned: Candle[] = [];
  for (const c of raw) {
    if (!c || !isFinitePositive(c.open) || !isFinitePositive(c.close)) continue;
    const hi = isFinitePositive(c.high) ? c.high : Math.max(c.open, c.close);
    const lo = isFinitePositive(c.low) ? c.low : Math.min(c.open, c.close);
    cleaned.push({
      t: parseTimeMs(c.t) ?? 0,
      open: c.open,
      close: c.close,
      high: Math.max(hi, c.open, c.close),
      low: Math.min(lo, c.open, c.close),
    });
  }
  cleaned.sort((a, b) => a.t - b.t);
  const out: Candle[] = [];
  for (const c of cleaned) {
    const prev = out[out.length - 1];
    if (prev && c.t !== 0 && prev.t === c.t) {
      prev.high = Math.max(prev.high, c.high);
      prev.low = Math.min(prev.low, c.low);
      prev.close = c.close;
    } else {
      out.push({ ...c });
    }
  }
  return out;
}

/**
 * Turunkan candle secara jujur dari titik harga (bucket berurutan):
 * open = titik pertama bucket, close = titik terakhir, high/low = ekstrem.
 * Dipakai hanya bila backend tidak memberi OHLC; UI wajib melabelinya.
 */
export function candlesFromPoints(
  points: readonly PricePointLike[] | null | undefined,
  maxCandles = 48,
): Candle[] {
  if (!points) return [];
  const pts = points
    .filter((p) => p && isFinitePositive(p.price))
    .map((p) => ({ t: parseTimeMs(p.t) ?? 0, price: p.price }))
    .sort((a, b) => a.t - b.t);
  if (pts.length < 2) return [];
  let bucket = Math.max(1, Math.ceil(pts.length / Math.max(2, maxCandles)));
  // Minimal 2 titik per candle bila data cukup, agar open != close bermakna
  // dan candle tidak jadi doji datar hasil 1 titik.
  if (pts.length >= 20) bucket = Math.max(bucket, 2);
  const out: Candle[] = [];
  for (let i = 0; i < pts.length; i += bucket) {
    const slice = pts.slice(i, i + bucket);
    const prices = slice.map((p) => p.price);
    out.push({
      t: slice[0].t,
      open: slice[0].price,
      close: slice[slice.length - 1].price,
      high: Math.max(...prices),
      low: Math.min(...prices),
    });
  }
  return out;
}

/** Gabungkan candle berurutan sampai <= maxCandles (OHLC tetap benar). */
export function downsampleCandles(candles: readonly Candle[], maxCandles = 90): Candle[] {
  if (candles.length <= maxCandles || maxCandles < 2) return [...candles];
  const bucket = Math.ceil(candles.length / maxCandles);
  const out: Candle[] = [];
  for (let i = 0; i < candles.length; i += bucket) {
    const slice = candles.slice(i, i + bucket);
    out.push({
      t: slice[0].t,
      open: slice[0].open,
      close: slice[slice.length - 1].close,
      high: Math.max(...slice.map((c) => c.high)),
      low: Math.min(...slice.map((c) => c.low)),
    });
  }
  return out;
}

/** Moving average sederhana; null untuk indeks sebelum periode penuh. */
export function movingAverage(values: readonly number[], period: number): (number | null)[] {
  if (period < 1) return values.map(() => null);
  const out: (number | null)[] = [];
  let sum = 0;
  for (let i = 0; i < values.length; i++) {
    sum += Number.isFinite(values[i]) ? values[i] : 0;
    if (i >= period) sum -= Number.isFinite(values[i - period]) ? values[i - period] : 0;
    out.push(i >= period - 1 ? sum / period : null);
  }
  return out;
}

/** Periode MA yang masuk akal untuk jumlah candle yang ditampilkan. */
export function pickMaPeriods(candleCount: number): number[] {
  if (candleCount >= 30) return [7, 20];
  if (candleCount >= 12) return [7];
  return [];
}

/**
 * Selaraskan volume ke candle yang ditampilkan: tiap titik volume masuk ke
 * candle dengan waktu terdekat (dijumlahkan). Bila waktu tidak terbaca,
 * petakan berdasarkan posisi indeks secara proporsional.
 */
export function alignVolumes(
  candles: readonly Candle[],
  volumes: readonly VolumePoint[] | null | undefined,
): number[] {
  const out = candles.map(() => 0);
  if (!volumes || candles.length === 0) return out;
  const valid = volumes.filter((v) => v && Number.isFinite(v.volume) && v.volume > 0);
  if (valid.length === 0) return out;
  const candleTimesOk = candles.every((c) => c.t > 0);
  valid.forEach((v, i) => {
    const t = parseTimeMs(v.t);
    let idx: number;
    if (t !== null && candleTimesOk) {
      idx = 0;
      let best = Math.abs(candles[0].t - t);
      for (let j = 1; j < candles.length; j++) {
        const d = Math.abs(candles[j].t - t);
        if (d < best) { best = d; idx = j; }
      }
    } else if (valid.length === candles.length) {
      idx = i;
    } else {
      idx = Math.min(
        candles.length - 1,
        Math.floor((i / valid.length) * candles.length),
      );
    }
    out[idx] += v.volume;
  });
  return out;
}

/** Indeks candle dari posisi x (koordinat viewBox) di area plot. */
export function crosshairIndex(
  x: number,
  plotLeft: number,
  plotWidth: number,
  count: number,
): number {
  if (count <= 1 || plotWidth <= 0) return 0;
  const ratio = (x - plotLeft) / plotWidth;
  const idx = Math.round(ratio * (count - 1));
  return Math.min(count - 1, Math.max(0, idx));
}

export interface PriceDomain {
  min: number;
  max: number;
  ticks: number[];
}

/** Domain harga dengan padding + tick sumbu yang rapi (4-5 garis grid). */
export function priceDomain(values: readonly number[], tickCount = 4): PriceDomain | null {
  const vals = values.filter((v) => Number.isFinite(v) && v > 0);
  if (vals.length === 0) return null;
  let min = Math.min(...vals);
  let max = Math.max(...vals);
  if (min === max) {
    const pad = min * 0.01 || 1;
    min -= pad;
    max += pad;
  } else {
    const pad = (max - min) * 0.06;
    min -= pad;
    max += pad;
  }
  const ticks: number[] = [];
  for (let i = 0; i < tickCount; i++) {
    ticks.push(min + ((max - min) * i) / (tickCount - 1));
  }
  return { min, max, ticks };
}

/**
 * Format harga USD adaptif: token mahal 2 desimal, token sangat kecil
 * desimal lebih banyak agar tidak tampil $0.00.
 */
export function fmtPriceAdaptive(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—';
  const abs = Math.abs(v);
  let decimals: number;
  if (abs >= 1) decimals = 2;
  else if (abs === 0) decimals = 2;
  else decimals = Math.min(10, Math.max(4, Math.ceil(-Math.log10(abs)) + 3));
  return `$${v.toLocaleString('en-US', {
    minimumFractionDigits: decimals,
    maximumFractionDigits: decimals,
  })}`;
}

/** Format volume ringkas: 1,2 jt / 340 rb (gaya Indonesia) atau angka polos. */
export function fmtVolume(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v) || v <= 0) return '—';
  const id = (n: number, d = 1) =>
    n.toLocaleString('id-ID', { minimumFractionDigits: 0, maximumFractionDigits: d });
  if (v >= 1e12) return `${id(v / 1e12)} T`;
  if (v >= 1e9) return `${id(v / 1e9)} M`;
  if (v >= 1e6) return `${id(v / 1e6)} jt`;
  if (v >= 1e3) return `${id(v / 1e3)} rb`;
  return id(v, 0);
}

/** Perubahan persen satu candle (open -> close). */
export function candleChangePercent(c: Candle): number | null {
  if (!c || c.open === 0) return null;
  return ((c.close - c.open) / Math.abs(c.open)) * 100;
}

/** Label waktu sumbu bawah/tooltip sesuai rentang hari. */
export function fmtChartTime(tMs: number, days: number): string {
  if (!tMs || !Number.isFinite(tMs)) return '—';
  const d = new Date(tMs);
  if (days <= 1) {
    return d.toLocaleTimeString('id-ID', { hour: '2-digit', minute: '2-digit' });
  }
  if (days <= 7) {
    return d.toLocaleDateString('id-ID', { day: 'numeric', month: 'short' }) +
      ' ' + d.toLocaleTimeString('id-ID', { hour: '2-digit', minute: '2-digit' });
  }
  return d.toLocaleDateString('id-ID', { day: 'numeric', month: 'short' });
}
