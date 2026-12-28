// Rate limiter sliding-window sederhana di memori Durable Object.
//
// Semua request /mcp lewat satu instance Durable Object bernama "global",
// jadi hitungan per IP dan per hash konsisten. State rate limit sengaja
// tidak dipersist: bila Durable Object hibernasi/evict, jendela mulai dari
// nol lagi. Itu dapat diterima untuk batas kasar anti-abuse ini dan
// menghindari tulis storage di setiap request.

export interface RateLimitResult {
  allowed: boolean;
  /** Sisa kuota dalam jendela setelah request ini (0 bila ditolak). */
  remaining: number;
  /** Detik sampai kuota tersedia lagi; 0 bila request diizinkan. */
  retryAfterSeconds: number;
}

export class SlidingWindowRateLimiter {
  private readonly hits = new Map<string, number[]>();

  constructor(
    private readonly limit: number,
    private readonly windowMs: number,
    /** Batas jumlah key agar memori tidak tumbuh tanpa batas. */
    private readonly maxKeys = 10_000,
  ) {}

  /**
   * Catat satu hit untuk key dan tentukan boleh/tidak.
   * Hit yang ditolak tidak dicatat, jadi penyerang tidak bisa memperpanjang
   * masa blokirnya sendiri dengan terus menembak.
   */
  check(key: string, now: number = Date.now()): RateLimitResult {
    const cutoff = now - this.windowMs;
    let timestamps = this.hits.get(key);
    if (timestamps) {
      timestamps = timestamps.filter((t) => t > cutoff);
      if (timestamps.length === 0) {
        this.hits.delete(key);
        timestamps = undefined;
      } else {
        this.hits.set(key, timestamps);
      }
    }

    if (timestamps && timestamps.length >= this.limit) {
      const oldest = timestamps[0] ?? now;
      const retryAfterMs = Math.max(0, oldest + this.windowMs - now);
      return {
        allowed: false,
        remaining: 0,
        retryAfterSeconds: Math.max(1, Math.ceil(retryAfterMs / 1000)),
      };
    }

    if (!timestamps) {
      // Evict key tertua (urutan sisip Map) bila sudah penuh.
      if (this.hits.size >= this.maxKeys) {
        const oldestKey = this.hits.keys().next().value;
        if (oldestKey !== undefined) this.hits.delete(oldestKey);
      }
      timestamps = [];
      this.hits.set(key, timestamps);
    }
    timestamps.push(now);
    return {
      allowed: true,
      remaining: this.limit - timestamps.length,
      retryAfterSeconds: 0,
    };
  }
}
