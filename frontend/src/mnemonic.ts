// Logika murni frasa pemulihan BIP-39 untuk UI onboarding.
// Wordlist Inggris terbundel lokal (offline) dari @scure/bip39 (lisensi MIT).
// Validasi checksum final tetap dilakukan Rust saat impor; file ini hanya
// membantu pengguna memilih kata yang benar tanpa mengetik manual penuh.
import { wordlist } from '@scure/bip39/wordlists/english.js';

export const BIP39_WORDS: readonly string[] = wordlist;
const WORD_SET = new Set(wordlist);

/** Kata dikenal di wordlist BIP-39 Inggris? (huruf kecil, tanpa spasi) */
export function isKnownWord(word: string): boolean {
  return WORD_SET.has(word.trim().toLowerCase());
}

/**
 * Saran kata BIP-39 yang diawali prefix yang diketik pengguna.
 * Prefix kosong -> tidak ada saran. Maksimal `limit` kata, urut abjad.
 */
export function suggestWords(prefix: string, limit = 6): string[] {
  const p = prefix.trim().toLowerCase();
  if (!p) return [];
  const out: string[] = [];
  for (const w of wordlist) {
    if (w.startsWith(p)) {
      out.push(w);
      if (out.length >= limit) break;
    }
  }
  return out;
}

/** Pecah teks tempelan menjadi kata-kata ternormalisasi (kecil, tanpa nomor). */
export function splitPhrase(text: string): string[] {
  return text
    .toLowerCase()
    .replace(/[0-9]+[.)]/g, ' ') // buang penomoran "1." / "2)" dari catatan
    .split(/[^a-z]+/)
    .filter(Boolean);
}

/**
 * Acak urutan indeks 0..n-1 (Fisher-Yates). `rng` bisa diinjeksi untuk test.
 * Hasil dijamin tidak sama persis urutan aslinya bila n > 1 dan memungkinkan.
 */
export function shuffledIndices(n: number, rng: () => number = Math.random): number[] {
  const idx = Array.from({ length: n }, (_, i) => i);
  for (let i = n - 1; i > 0; i--) {
    const j = Math.floor(rng() * (i + 1));
    [idx[i], idx[j]] = [idx[j], idx[i]];
  }
  if (n > 1 && idx.every((v, i) => v === i)) {
    [idx[0], idx[1]] = [idx[1], idx[0]];
  }
  return idx;
}

/**
 * Urutan kata yang dipilih pengguna sudah sama dengan frasa target?
 * Kata duplikat dalam frasa boleh tertukar posisinya (yang dinilai katanya).
 */
export function isOrderCorrect(picked: readonly string[], target: readonly string[]): boolean {
  return picked.length === target.length && picked.every((w, i) => w === target[i]);
}

/** Berapa kata awal yang sudah benar berurutan (untuk umpan balik lembut). */
export function correctPrefixLength(picked: readonly string[], target: readonly string[]): number {
  let n = 0;
  while (n < picked.length && n < target.length && picked[n] === target[n]) n++;
  return n;
}
