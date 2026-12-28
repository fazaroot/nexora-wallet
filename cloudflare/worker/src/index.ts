// Entry point Worker relay MCP NEXORA Wallet.
//
// Routing:
// - GET  /health         -> status layanan, tanpa data wallet
// - POST /mcp            -> diteruskan ke Durable Object RelayHub
// - GET  /relay/connect  -> WebSocket HP, diteruskan ke RelayHub
// - method lain di path sah -> 405, path lain -> 404
//
// Semua /mcp dan /relay/connect lewat satu instance RelayHub bernama
// "global" agar koneksi HP, known hash set, pending request, dan rate
// limit konsisten. CORS tidak dibuka (client MCP server-side).

import { makeJsonRpcError, RPC_ERROR_CODES } from "./mcp/index";
import { RelayHub } from "./relay/RelayHub";
import { routeRequest } from "./router";
import { applySecurityHeaders, jsonResponse } from "./security/headers";
import {
  INTERNAL_CLIENT_IP_HEADER,
  SERVICE_NAME,
  SERVICE_VERSION,
  type Env,
} from "./types/index";

export { RelayHub };

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    const route = routeRequest(request.method, url.pathname);

    switch (route.kind) {
      case "health":
        return jsonResponse({
          ok: true,
          service: SERVICE_NAME,
          version: SERVICE_VERSION,
        });
      case "not_found":
        return jsonResponse(
          { error: "not_found", message: "Path tidak ditemukan." },
          404,
        );
      case "method_not_allowed": {
        const allow = route.allow.join(", ");
        if (url.pathname === "/mcp") {
          return jsonResponse(
            makeJsonRpcError(
              null,
              RPC_ERROR_CODES.invalidRequest,
              "Method tidak diizinkan; gunakan POST.",
            ),
            405,
            { Allow: allow },
          );
        }
        return jsonResponse(
          { error: "method_not_allowed", message: "Method tidak diizinkan." },
          405,
          { Allow: allow },
        );
      }
      case "relay_connect": {
        const upgrade = request.headers.get("Upgrade")?.toLowerCase() ?? "";
        if (!upgrade.includes("websocket")) {
          return jsonResponse(
            {
              error: "upgrade_required",
              message: "Endpoint ini wajib WebSocket.",
            },
            426,
            { Upgrade: "websocket" },
          );
        }
        return forwardToHub(request, env);
      }
      case "mcp":
        return forwardToHub(request, env);
    }
  },
} satisfies ExportedHandler<Env>;

async function forwardToHub(request: Request, env: Env): Promise<Response> {
  // Header internal selalu ditimpa: nilai dari client luar tidak dipercaya.
  const headers = new Headers(request.headers);
  headers.delete(INTERNAL_CLIENT_IP_HEADER);
  headers.set(
    INTERNAL_CLIENT_IP_HEADER,
    request.headers.get("cf-connecting-ip") ?? "unknown",
  );
  const forwarded = new Request(request, { headers });

  const stub = env.RELAY_HUB.get(env.RELAY_HUB.idFromName("global"));
  const response = await stub.fetch(forwarded);

  // Response upgrade WebSocket (101) diteruskan apa adanya.
  if (response.status === 101) return response;

  const responseHeaders = applySecurityHeaders(
    new Headers(response.headers),
  );
  return new Response(response.body, {
    status: response.status,
    statusText: response.statusText,
    headers: responseHeaders,
  });
}
