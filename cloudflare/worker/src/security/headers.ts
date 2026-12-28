// Header keamanan response HTTP dan helper response JSON.
//
// CORS sengaja tidak dibuka: client MCP adalah server-side dan memakai
// header Authorization, jadi tidak ada Access-Control-Allow-Origin sama
// sekali. Request OPTIONS dijawab 405 oleh router.

export function applySecurityHeaders(headers: Headers): Headers {
  headers.set("Cache-Control", "no-store");
  headers.set("X-Content-Type-Options", "nosniff");
  headers.set("X-Frame-Options", "DENY");
  headers.set("Referrer-Policy", "no-referrer");
  headers.set(
    "Content-Security-Policy",
    "default-src 'none'; frame-ancestors 'none'",
  );
  headers.set("Cross-Origin-Resource-Policy", "same-origin");
  headers.set(
    "Strict-Transport-Security",
    "max-age=31536000; includeSubDomains",
  );
  headers.set(
    "Permissions-Policy",
    "camera=(), microphone=(), geolocation=()",
  );
  return headers;
}

/** Response JSON dengan header keamanan; header tambahan boleh menimpa. */
export function jsonResponse(
  body: unknown,
  status = 200,
  extraHeaders?: Record<string, string>,
): Response {
  const headers = applySecurityHeaders(new Headers());
  headers.set("Content-Type", "application/json; charset=utf-8");
  if (extraHeaders) {
    for (const [name, value] of Object.entries(extraHeaders)) {
      headers.set(name, value);
    }
  }
  return new Response(JSON.stringify(body), { status, headers });
}
