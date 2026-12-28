// Routing HTTP murni (tanpa efek samping) agar mudah di-unit-test.
// Path harus persis; trailing slash dianggap path lain (404).

export type Route =
  | { kind: "health" }
  | { kind: "mcp" }
  | { kind: "relay_connect" }
  | { kind: "not_found" }
  | { kind: "method_not_allowed"; allow: string[] };

const ROUTES: Record<string, { kind: Route["kind"]; methods: string[] }> = {
  "/health": { kind: "health", methods: ["GET"] },
  "/mcp": { kind: "mcp", methods: ["POST"] },
  "/relay/connect": { kind: "relay_connect", methods: ["GET"] },
};

export function routeRequest(method: string, pathname: string): Route {
  const route = ROUTES[pathname];
  if (!route) return { kind: "not_found" };
  if (!route.methods.includes(method.toUpperCase())) {
    return { kind: "method_not_allowed", allow: route.methods };
  }
  // kind di sini selalu salah satu route sah, bukan not_found/405.
  return { kind: route.kind } as Route;
}
