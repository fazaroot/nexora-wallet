import { describe, expect, it } from "vitest";
import { SlidingWindowRateLimiter } from "../src/security/rate-limit";

describe("SlidingWindowRateLimiter", () => {
  it("mengizinkan sampai batas lalu menolak dengan Retry-After", () => {
    const limiter = new SlidingWindowRateLimiter(3, 60_000);
    const now = 1_000_000;
    expect(limiter.check("1.2.3.4", now)).toMatchObject({
      allowed: true,
      remaining: 2,
    });
    expect(limiter.check("1.2.3.4", now + 1000).allowed).toBe(true);
    expect(limiter.check("1.2.3.4", now + 2000)).toMatchObject({
      allowed: true,
      remaining: 0,
    });
    const blocked = limiter.check("1.2.3.4", now + 3000);
    expect(blocked.allowed).toBe(false);
    expect(blocked.remaining).toBe(0);
    expect(blocked.retryAfterSeconds).toBe(57);
  });

  it("key berbeda punya kuota sendiri", () => {
    const limiter = new SlidingWindowRateLimiter(1, 60_000);
    expect(limiter.check("ip-a", 0).allowed).toBe(true);
    expect(limiter.check("ip-a", 1).allowed).toBe(false);
    expect(limiter.check("ip-b", 1).allowed).toBe(true);
  });

  it("kuota pulih setelah jendela lewat", () => {
    const limiter = new SlidingWindowRateLimiter(1, 60_000);
    expect(limiter.check("ip", 0).allowed).toBe(true);
    expect(limiter.check("ip", 59_999).allowed).toBe(false);
    expect(limiter.check("ip", 60_001).allowed).toBe(true);
  });

  it("hit yang ditolak tidak memperpanjang masa blokir", () => {
    const limiter = new SlidingWindowRateLimiter(1, 60_000);
    expect(limiter.check("ip", 0).allowed).toBe(true);
    // Terus menembak selama diblokir tidak menggeser jendela.
    for (let t = 10_000; t < 60_000; t += 10_000) {
      expect(limiter.check("ip", t).allowed).toBe(false);
    }
    expect(limiter.check("ip", 60_001).allowed).toBe(true);
  });
});
