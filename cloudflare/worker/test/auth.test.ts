import { describe, expect, it } from "vitest";
import {
  isTokenHash,
  normalizeTokenHash,
  parseBearerToken,
  sha256Hex,
} from "../src/auth/index";

describe("parseBearerToken", () => {
  it("menerima Bearer token yang sah", () => {
    expect(parseBearerToken("Bearer abcdef0123456789")).toBe(
      "abcdef0123456789",
    );
    expect(parseBearerToken("bearer Token-With_Underscore.123")).toBe(
      "Token-With_Underscore.123",
    );
  });

  it("menolak header kosong atau skema bukan Bearer", () => {
    expect(parseBearerToken(null)).toBeNull();
    expect(parseBearerToken("")).toBeNull();
    expect(parseBearerToken("Basic abcdef0123456789")).toBeNull();
    expect(parseBearerToken("abcdef0123456789")).toBeNull();
  });

  it("menolak token berformat salah", () => {
    expect(parseBearerToken("Bearer pendek")).toBeNull();
    expect(parseBearerToken("Bearer ada spasi di tengah token")).toBeNull();
    expect(parseBearerToken(`Bearer ${"a".repeat(513)}`)).toBeNull();
  });
});

describe("sha256Hex", () => {
  it("menghasilkan hash SHA-256 hex yang benar", async () => {
    // Vektor uji baku SHA-256("abc").
    await expect(sha256Hex("abc")).resolves.toBe(
      "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    );
  });
});

describe("validasi hash token", () => {
  const hash = "a".repeat(64);

  it("menerima hex 64 karakter dan menormalisasi huruf besar", () => {
    expect(isTokenHash(hash)).toBe(true);
    expect(normalizeTokenHash("A".repeat(64))).toBe(hash);
  });

  it("menolak format selain hex 64 karakter", () => {
    expect(isTokenHash("a".repeat(63))).toBe(false);
    expect(isTokenHash("g".repeat(64))).toBe(false);
    expect(isTokenHash(123)).toBe(false);
    expect(normalizeTokenHash(null)).toBeNull();
  });
});
