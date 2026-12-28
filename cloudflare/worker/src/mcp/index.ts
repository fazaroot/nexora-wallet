// Tipe dan validasi payload JSON-RPC (MCP) yang diteruskan apa adanya
// ke HP. Relay tidak menafsirkan isi tools; validasi di sini hanya memastikan
// payload adalah satu objek JSON-RPC, bukan array batch atau skalar.

export type JsonRpcId = string | number | null;

export interface JsonRpcObject {
  jsonrpc?: unknown;
  id?: unknown;
  method?: unknown;
  params?: unknown;
  result?: unknown;
  error?: unknown;
  [key: string]: unknown;
}

export interface JsonRpcErrorResponse {
  jsonrpc: "2.0";
  id: JsonRpcId;
  error: {
    code: number;
    message: string;
  };
}

/** Kode error JSON-RPC relay (rentang server error -32000..-32099). */
export const RPC_ERROR_CODES = {
  parseError: -32700,
  invalidRequest: -32600,
  unauthorized: -32001,
  deviceOffline: -32002,
  timeout: -32003,
  rateLimited: -32004,
  payloadTooLarge: -32005,
} as const;

export function isPlainObject(value: unknown): value is JsonRpcObject {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export type ParsePayloadResult =
  | { ok: true; payload: JsonRpcObject }
  | { ok: false; reason: "invalid_json" | "not_object" };

/** Parse body POST /mcp; payload sah adalah satu objek JSON. */
export function parseJsonRpcPayload(text: string): ParsePayloadResult {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return { ok: false, reason: "invalid_json" };
  }
  if (!isPlainObject(parsed)) {
    return { ok: false, reason: "not_object" };
  }
  return { ok: true, payload: parsed };
}

/** Id JSON-RPC untuk dibalas di error; null bila tidak ada/tidak sah. */
export function extractRpcId(payload: JsonRpcObject): JsonRpcId {
  const id = payload.id;
  return typeof id === "string" || typeof id === "number" ? id : null;
}

/**
 * Nama method JSON-RPC untuk audit log (tanpa params/payload).
 * Dibatasi panjang dan karakter agar log tetap bersih.
 */
export function extractRpcMethod(payload: JsonRpcObject): string | null {
  const method = payload.method;
  if (typeof method !== "string" || method.length === 0) return null;
  return method.slice(0, 128).replace(/[^\x20-\x7e]/g, "?");
}

export function makeJsonRpcError(
  id: JsonRpcId,
  code: number,
  message: string,
): JsonRpcErrorResponse {
  return { jsonrpc: "2.0", id, error: { code, message } };
}
