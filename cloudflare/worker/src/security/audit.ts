// Audit log terstruktur ke console (terbaca lewat observability Workers).
//
// Aturan keras: pemanggil tidak boleh memasukkan token, header Authorization,
// hash penuh, device label, atau payload/params JSON-RPC ke fields.
// Cukup event, status HTTP, method JSON-RPC, jumlah, dan durasi.

export type AuditFields = Record<string, string | number | boolean | null>;

export function logEvent(event: string, fields: AuditFields = {}): void {
  console.log(
    JSON.stringify({
      ts: new Date().toISOString(),
      service: "nexora-wallet-mcp-relay",
      event,
      ...fields,
    }),
  );
}
