import { defineConfig } from "vitest/config";

// Unit test logika murni (auth, routing, rate limit, validasi pesan).
// Durable Object tidak diimpor di test, jadi pool Workers tidak diperlukan.
export default defineConfig({
  test: {
    environment: "node",
    include: ["test/**/*.test.ts"],
  },
});
