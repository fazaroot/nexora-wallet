// Autentikasi Bearer token MCP.
//
// Token plaintext hanya hidup sesaat di memori untuk di-hash SHA-256.
// Yang disimpan/dicocokkan Worker hanyalah hash hex-nya, sama seperti hash
// yang didaftarkan HP lewat pesan register. Token tidak pernah ditulis ke
// storage dan tidak pernah masuk log.

const TOKEN_HASH_PATTERN = /^[0-9a-fA-F]{64}$/;

// Token buatan aplikasi (256-bit, hex/base64url) jauh di atas batas minimum
// ini. Batas hanya untuk menolak format yang jelas bukan token.
const MIN_TOKEN_LENGTH = 8;
const MAX_TOKEN_LENGTH = 512;

/**
 * Ambil token dari header Authorization: Bearer <token>.
 * Mengembalikan null bila header kosong, skema bukan Bearer, atau format
 * token tidak wajar (mengandung spasi/kontrol, terlalu pendek/panjang).
 */
export function parseBearerToken(
  authorizationHeader: string | null,
): string | null {
  if (!authorizationHeader) return null;
  const match = /^Bearer[ \t]+([^ \t\r\n]+)$/i.exec(
    authorizationHeader.trim(),
  );
  if (!match) return null;
  const token = match[1];
  if (!token) return null;
  if (token.length < MIN_TOKEN_LENGTH || token.length > MAX_TOKEN_LENGTH) {
    return null;
  }
  // Tolak karakter kontrol; token sah adalah teks tercetak tanpa spasi.
  for (let i = 0; i < token.length; i++) {
    const code = token.charCodeAt(i);
    if (code < 0x21 || code === 0x7f) return null;
  }
  return token;
}

/** SHA-256 hex huruf kecil dari teks (token). */
export async function sha256Hex(text: string): Promise<string> {
  const digest = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(text),
  );
  let hex = "";
  for (const byte of new Uint8Array(digest)) {
    hex += byte.toString(16).padStart(2, "0");
  }
  return hex;
}

/** True bila nilai adalah hash SHA-256 hex 64 karakter. */
export function isTokenHash(value: unknown): value is string {
  return typeof value === "string" && TOKEN_HASH_PATTERN.test(value);
}

/** Normalisasi hash ke huruf kecil; null bila formatnya bukan hash sah. */
export function normalizeTokenHash(value: unknown): string | null {
  return isTokenHash(value) ? value.toLowerCase() : null;
}
