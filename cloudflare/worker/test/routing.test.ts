import { describe, expect, it } from "vitest";
import { routeRequest } from "../src/router";

describe("routeRequest", () => {
  it("mengarahkan path sah dengan method yang benar", () => {
    expect(routeRequest("GET", "/health")).toEqual({ kind: "health" });
    expect(routeRequest("POST", "/mcp")).toEqual({ kind: "mcp" });
    expect(routeRequest("GET", "/relay/connect")).toEqual({
      kind: "relay_connect",
    });
  });

  it("method salah di path sah adalah 405 dengan daftar Allow", () => {
    expect(routeRequest("POST", "/health")).toEqual({
      kind: "method_not_allowed",
      allow: ["GET"],
    });
    expect(routeRequest("GET", "/mcp")).toEqual({
      kind: "method_not_allowed",
      allow: ["POST"],
    });
    // CORS tidak dibuka: preflight OPTIONS juga 405.
    expect(routeRequest("OPTIONS", "/mcp")).toEqual({
      kind: "method_not_allowed",
      allow: ["POST"],
    });
    expect(routeRequest("POST", "/relay/connect")).toEqual({
      kind: "method_not_allowed",
      allow: ["GET"],
    });
  });

  it("path lain adalah 404, termasuk trailing slash", () => {
    expect(routeRequest("GET", "/")).toEqual({ kind: "not_found" });
    expect(routeRequest("GET", "/mcp/")).toEqual({ kind: "not_found" });
    expect(routeRequest("POST", "/admin")).toEqual({ kind: "not_found" });
  });
});
