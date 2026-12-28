// Validasi pesan WebSocket dari HP Android ke relay.
//
// Protokol final:
// - HP -> Worker: {type:"register", token_hashes:[...], device_label?}
//                 {type:"revoke", token_hashes:[...]}
//                 {type:"ping"}
//                 {type:"mcp_response", id, payload}
// - Worker -> HP: {type:"registered", count}
//                 {type:"revoked", count}
//                 {type:"pong"}
//                 {type:"mcp_request", id, payload}
//                 {type:"error", error}

import { normalizeTokenHash } from "../auth/index";
import { isPlainObject, type JsonRpcObject } from "../mcp/index";
import {
  MAX_DEVICE_LABEL_LENGTH,
  MAX_TOKEN_HASHES,
  MAX_WS_MESSAGE_BYTES,
} from "../types/index";

export type DeviceMessage =
  | { type: "register"; tokenHashes: string[]; deviceLabel?: string }
  | { type: "revoke"; tokenHashes: string[] }
  | { type: "ping" }
  | { type: "mcp_response"; id: string; payload: JsonRpcObject };

export type ParseDeviceMessageResult =
  | { ok: true; message: DeviceMessage }
  | { ok: false; error: string };

function parseTokenHashes(
  value: unknown,
): { ok: true; hashes: string[] } | { ok: false; error: string } {
  if (!Array.isArray(value)) {
    return { ok: false, error: "token_hashes wajib array" };
  }
  if (value.length > MAX_TOKEN_HASHES) {
    return {
      ok: false,
      error: `token_hashes maksimum ${MAX_TOKEN_HASHES}`,
    };
  }
  const hashes: string[] = [];
  for (const item of value) {
    const normalized = normalizeTokenHash(item);
    if (!normalized) {
      return {
        ok: false,
        error: "token_hashes harus hash SHA-256 hex 64 karakter",
      };
    }
    if (!hashes.includes(normalized)) hashes.push(normalized);
  }
  return { ok: true, hashes };
}

function parseDeviceLabel(
  value: unknown,
): { ok: true; label?: string } | { ok: false; error: string } {
  if (value === undefined || value === null) return { ok: true };
  if (typeof value !== "string") {
    return { ok: false, error: "device_label harus string" };
  }
  // Buang karakter kontrol, rapikan spasi, lalu batasi panjang.
  const cleaned = value
    .replace(/[\u0000-\u001f\u007f]/g, " ")
    .replace(/\s+/g, " ")
    .trim();
  if (cleaned.length > MAX_DEVICE_LABEL_LENGTH) {
    return {
      ok: false,
      error: `device_label maksimum ${MAX_DEVICE_LABEL_LENGTH} karakter`,
    };
  }
  return cleaned ? { ok: true, label: cleaned } : { ok: true };
}

/** Parse dan validasi satu pesan teks WebSocket dari HP. */
export function parseDeviceMessage(raw: string): ParseDeviceMessageResult {
  if (new TextEncoder().encode(raw).byteLength > MAX_WS_MESSAGE_BYTES) {
    return { ok: false, error: "pesan terlalu besar" };
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return { ok: false, error: "pesan bukan JSON valid" };
  }
  if (!isPlainObject(parsed) || typeof parsed.type !== "string") {
    return { ok: false, error: "pesan wajib objek JSON dengan field type" };
  }

  switch (parsed.type) {
    case "register": {
      const hashes = parseTokenHashes(parsed.token_hashes);
      if (!hashes.ok) return hashes;
      const label = parseDeviceLabel(parsed.device_label);
      if (!label.ok) return label;
      return {
        ok: true,
        message: {
          type: "register",
          tokenHashes: hashes.hashes,
          ...(label.label !== undefined
            ? { deviceLabel: label.label }
            : {}),
        },
      };
    }
    case "revoke": {
      const hashes = parseTokenHashes(parsed.token_hashes);
      if (!hashes.ok) return hashes;
      return {
        ok: true,
        message: { type: "revoke", tokenHashes: hashes.hashes },
      };
    }
    case "ping":
      return { ok: true, message: { type: "ping" } };
    case "mcp_response": {
      const id = parsed.id;
      if (typeof id !== "string" || id.length === 0 || id.length > 128) {
        return { ok: false, error: "id mcp_response tidak valid" };
      }
      if (!isPlainObject(parsed.payload)) {
        return {
          ok: false,
          error: "payload mcp_response wajib objek JSON-RPC",
        };
      }
      return {
        ok: true,
        message: { type: "mcp_response", id, payload: parsed.payload },
      };
    }
    default:
      return { ok: false, error: "type pesan tidak dikenal" };
  }
}
