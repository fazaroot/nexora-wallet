// Tipe bersama dan konstanta relay. Semua batas di sini adalah kontrak
// protokol final antara client MCP, Worker, dan aplikasi Android.

export const SERVICE_NAME = "nexora-wallet-mcp-relay";
export const SERVICE_VERSION = "1.0.0";

/** Batas body POST /mcp: 256 KB. Lebih besar ditolak 413. */
export const MAX_MCP_BODY_BYTES = 256 * 1024;

/** Batas satu pesan WebSocket dari HP (termasuk mcp_response): 1 MiB. */
export const MAX_WS_MESSAGE_BYTES = 1024 * 1024;

/** Maksimum hash token yang boleh didaftarkan satu koneksi HP. */
export const MAX_TOKEN_HASHES = 20;

/** Maksimum panjang device_label dari HP. */
export const MAX_DEVICE_LABEL_LENGTH = 64;

/** Waktu tunggu balasan HP untuk satu request MCP: 30 detik. */
export const MCP_TIMEOUT_MS = 30_000;

/** Rate limit POST /mcp per IP: 60 request per menit. */
export const RATE_LIMIT_IP_PER_MINUTE = 60;

/** Rate limit POST /mcp per hash token: 120 request per menit. */
export const RATE_LIMIT_HASH_PER_MINUTE = 120;

/** Rate limit pesan kontrol WebSocket (register/revoke/ping) per koneksi. */
export const RATE_LIMIT_CONTROL_PER_MINUTE = 30;

export const RATE_WINDOW_MS = 60_000;

/** Header internal Worker -> Durable Object. Selalu ditimpa di entry point,
 * jadi nilai kiriman client dari luar tidak pernah dipercaya. */
export const INTERNAL_CLIENT_IP_HEADER = "x-nexora-client-ip";

/** Binding environment Worker (lihat wrangler.jsonc). */
export interface Env {
  RELAY_HUB: DurableObjectNamespace;
}

/**
 * State per koneksi WebSocket yang disimpan lewat serializeAttachment
 * (WebSocket Hibernation API), sehingga selamat saat Durable Object
 * hibernasi di antara pesan. Hanya hash token yang disimpan, tidak pernah
 * token plaintext, private key, atau mnemonic.
 */
export interface ConnectionAttachment {
  connectionId: string;
  hashes: string[];
  deviceLabel?: string;
  connectedAt: number;
}
