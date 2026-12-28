import { describe, expect, it } from "vitest";
import { parseDeviceMessage } from "../src/relay/messages";
import { MAX_WS_MESSAGE_BYTES } from "../src/types/index";

const HASH_A = "a".repeat(64);
const HASH_B = "b".repeat(64);

describe("parseDeviceMessage register", () => {
  it("menerima register sah, menormalisasi dan mendedupe hash", () => {
    const result = parseDeviceMessage(
      JSON.stringify({
        type: "register",
        token_hashes: [HASH_A.toUpperCase(), HASH_A, HASH_B],
        device_label: "  POCO   M6 ",
      }),
    );
    expect(result).toEqual({
      ok: true,
      message: {
        type: "register",
        tokenHashes: [HASH_A, HASH_B],
        deviceLabel: "POCO M6",
      },
    });
  });

  it("menerima register tanpa device_label dan daftar kosong", () => {
    expect(
      parseDeviceMessage(
        JSON.stringify({ type: "register", token_hashes: [] }),
      ),
    ).toEqual({
      ok: true,
      message: { type: "register", tokenHashes: [] },
    });
  });

  it("menolak hash berformat salah dan lebih dari 20 hash", () => {
    expect(
      parseDeviceMessage(
        JSON.stringify({ type: "register", token_hashes: ["bukan-hash"] }),
      ).ok,
    ).toBe(false);
    expect(
      parseDeviceMessage(
        JSON.stringify({
          type: "register",
          token_hashes: Array.from({ length: 21 }, (_, i) =>
            i.toString(16).padStart(64, "0"),
          ),
        }),
      ).ok,
    ).toBe(false);
    expect(
      parseDeviceMessage(JSON.stringify({ type: "register" })).ok,
    ).toBe(false);
  });

  it("menolak device_label terlalu panjang atau bukan string", () => {
    expect(
      parseDeviceMessage(
        JSON.stringify({
          type: "register",
          token_hashes: [HASH_A],
          device_label: "x".repeat(65),
        }),
      ).ok,
    ).toBe(false);
    expect(
      parseDeviceMessage(
        JSON.stringify({
          type: "register",
          token_hashes: [HASH_A],
          device_label: 42,
        }),
      ).ok,
    ).toBe(false);
  });
});

describe("parseDeviceMessage revoke/ping/mcp_response", () => {
  it("menerima revoke dan ping", () => {
    expect(
      parseDeviceMessage(
        JSON.stringify({ type: "revoke", token_hashes: [HASH_A] }),
      ),
    ).toEqual({
      ok: true,
      message: { type: "revoke", tokenHashes: [HASH_A] },
    });
    expect(parseDeviceMessage(JSON.stringify({ type: "ping" }))).toEqual({
      ok: true,
      message: { type: "ping" },
    });
  });

  it("menerima mcp_response dengan payload objek", () => {
    const payload = { jsonrpc: "2.0", id: 1, result: { ok: true } };
    expect(
      parseDeviceMessage(
        JSON.stringify({ type: "mcp_response", id: "req-1", payload }),
      ),
    ).toEqual({
      ok: true,
      message: { type: "mcp_response", id: "req-1", payload },
    });
  });

  it("menolak mcp_response tanpa id sah atau payload bukan objek", () => {
    expect(
      parseDeviceMessage(
        JSON.stringify({ type: "mcp_response", payload: {} }),
      ).ok,
    ).toBe(false);
    expect(
      parseDeviceMessage(
        JSON.stringify({ type: "mcp_response", id: "x", payload: [1] }),
      ).ok,
    ).toBe(false);
  });
});

describe("parseDeviceMessage tidak valid", () => {
  it("menolak JSON rusak, bukan objek, dan type tidak dikenal", () => {
    expect(parseDeviceMessage("{rusak").ok).toBe(false);
    expect(parseDeviceMessage("[1,2]").ok).toBe(false);
    expect(parseDeviceMessage(JSON.stringify({ tanpa: "type" })).ok).toBe(
      false,
    );
    // HP tidak boleh mengirim mcp_request; arah itu hanya Worker -> HP.
    expect(
      parseDeviceMessage(
        JSON.stringify({ type: "mcp_request", id: "x", payload: {} }),
      ).ok,
    ).toBe(false);
  });

  it("menolak pesan melebihi batas ukuran", () => {
    const huge = JSON.stringify({
      type: "ping",
      padding: "x".repeat(MAX_WS_MESSAGE_BYTES),
    });
    const result = parseDeviceMessage(huge);
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error).toBe("pesan terlalu besar");
  });
});
