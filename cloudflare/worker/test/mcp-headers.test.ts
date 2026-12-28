import { describe, expect, it } from "vitest";
import {
  extractRpcId,
  extractRpcMethod,
  makeJsonRpcError,
  parseJsonRpcPayload,
} from "../src/mcp/index";
import { applySecurityHeaders, jsonResponse } from "../src/security/headers";

describe("parseJsonRpcPayload", () => {
  it("menerima satu objek JSON-RPC", () => {
    const result = parseJsonRpcPayload(
      '{"jsonrpc":"2.0","id":1,"method":"tools/list"}',
    );
    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(extractRpcId(result.payload)).toBe(1);
      expect(extractRpcMethod(result.payload)).toBe("tools/list");
    }
  });

  it("menolak JSON rusak dan payload bukan objek", () => {
    expect(parseJsonRpcPayload("{rusak")).toEqual({
      ok: false,
      reason: "invalid_json",
    });
    expect(parseJsonRpcPayload('[{"jsonrpc":"2.0"}]')).toEqual({
      ok: false,
      reason: "not_object",
    });
    expect(parseJsonRpcPayload('"teks"')).toEqual({
      ok: false,
      reason: "not_object",
    });
  });

  it("id/method tidak sah menjadi null dan method dibersihkan untuk log", () => {
    expect(extractRpcId({ id: { aneh: true } })).toBeNull();
    expect(extractRpcId({})).toBeNull();
    expect(extractRpcMethod({ method: 42 })).toBeNull();
    expect(extractRpcMethod({ method: "tools/call\npalsu" })).toBe(
      "tools/call?palsu",
    );
  });

  it("makeJsonRpcError membentuk error JSON-RPC 2.0", () => {
    expect(makeJsonRpcError(7, -32002, "offline")).toEqual({
      jsonrpc: "2.0",
      id: 7,
      error: { code: -32002, message: "offline" },
    });
  });
});

describe("header keamanan", () => {
  it("memasang header keamanan tanpa membuka CORS", () => {
    const headers = applySecurityHeaders(new Headers());
    expect(headers.get("Cache-Control")).toBe("no-store");
    expect(headers.get("X-Content-Type-Options")).toBe("nosniff");
    expect(headers.get("X-Frame-Options")).toBe("DENY");
    expect(headers.get("Access-Control-Allow-Origin")).toBeNull();
  });

  it("jsonResponse berstatus dan content-type JSON", async () => {
    const response = jsonResponse({ ok: true }, 201, {
      "Retry-After": "5",
    });
    expect(response.status).toBe(201);
    expect(response.headers.get("Content-Type")).toContain(
      "application/json",
    );
    expect(response.headers.get("Retry-After")).toBe("5");
    await expect(response.json()).resolves.toEqual({ ok: true });
  });
});
