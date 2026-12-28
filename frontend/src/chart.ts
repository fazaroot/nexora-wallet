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
