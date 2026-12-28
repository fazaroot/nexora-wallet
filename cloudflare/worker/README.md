# NEXORA Wallet — MCP Relay (Cloudflare Worker)

Relay yang menghubungkan client MCP (Muse) ke aplikasi NEXORA Wallet di HP
Android. HP membuka koneksi WebSocket **outbound** ke relay, jadi HP tidak
perlu IP publik atau port terbuka. Tools MCP yang read-only dieksekusi di HP;
relay hanya meneruskan payload JSON-RPC.

> **Status: BELUM DEPLOY.** Kode ini dibangun dan diverifikasi lokal
> (typecheck + unit test + `wrangler deploy --dry-run`). Deploy ke
> `wallet.xcode.eu.org` dilakukan coordinator setelah review.

## Arsitektur

```text
Muse (client MCP)
  │  POST https://wallet.xcode.eu.org/mcp
  │  Authorization: Bearer <token MCP dari aplikasi>
  ▼
Cloudflare Worker (entry point: routing, /health, header keamanan)
  │  semua /mcp dan /relay/connect ke satu Durable Object "global"
  ▼
Durable Object RelayHub
  ├─ koneksi WebSocket HP aktif (Hibernation API + attachment berisi hash)
  ├─ set hash yang pernah terdaftar (DO storage) → bedakan 401 vs 503
  ├─ pending request map + timeout 30 detik
  └─ rate limit per IP / per hash / per koneksi (in-memory)
  │  WebSocket: {type:"mcp_request", id, payload}
  ▼
HP Android (NEXORA Wallet) — eksekusi tools read-only, balas mcp_response
```

### Keamanan token

- Token MCP dibuat aplikasi di HP. HP hanya mendaftarkan **SHA-256 hash**
  token ke relay; token plaintext tidak pernah didaftarkan.
- Saat client MCP memanggil `POST /mcp`, Worker menghitung SHA-256 dari
  Bearer token dan mencocokkannya dengan hash terdaftar. Token plaintext
  hanya hidup sesaat di memori untuk di-hash: tidak disimpan, tidak masuk
  log, tidak diteruskan ke HP.
- Private key dan mnemonic **tidak pernah** melewati relay. Relay tidak
  punya kemampuan menandatangani atau mengirim transaksi.
- Audit log terstruktur (`console.log` JSON) hanya berisi event, status,
  method JSON-RPC, jumlah, dan durasi. Tidak ada token, header
  Authorization, hash penuh, device label, atau payload/params.
- CORS tidak dibuka (tidak ada `Access-Control-Allow-Origin`); client MCP
  bersifat server-side. `OPTIONS` dijawab 405.
- Catatan batasan desain: siapa pun yang tahu **hash** token bisa
  mendaftarkan diri sebagai perangkat untuk hash itu dan menerima request
  MCP-nya. Hash karena itu tetap harus diperlakukan rahasia, sama seperti
  token. Tools di HP tetap read-only dan tidak bisa menandatangani apa pun.

### Kenapa Hibernation API

`RelayHub` memakai WebSocket Hibernation API (`ctx.acceptWebSocket` +
`serializeAttachment`). Koneksi HP yang idle tidak menahan Durable Object
tetap hidup; daftar hash per koneksi selamat di attachment dan set hash
yang pernah terdaftar selamat di DO storage. Pending request dan rate
limit in-memory: pending hanya hidup selama request `/mcp` menunggu
(maksimum 30 detik, selama itu DO tidak hibernasi), dan jendela rate limit
yang reset saat DO evict dapat diterima untuk batas anti-abuse kasar ini.

## Protokol

### `GET /health`

Tanpa autentikasi, tanpa data wallet:

```json
{ "ok": true, "service": "nexora-wallet-mcp-relay", "version": "1.0.0" }
```

### WebSocket `GET /relay/connect` (HP → relay)

Pesan pertama dari HP adalah register; register ulang mengganti daftar
hash koneksi tersebut (maksimum 20 hash SHA-256 hex 64 karakter):

```json
{ "type": "register", "token_hashes": ["<sha256 hex 64>"], "device_label": "POCO M6" }
```

Balasan relay: `{ "type": "registered", "count": 1 }`

Pesan lain:

| Arah | Pesan | Balasan |
| --- | --- | --- |
| HP → relay | `{ "type": "ping" }` | `{ "type": "pong" }` |
| HP → relay | `{ "type": "revoke", "token_hashes": ["<hash>"] }` | `{ "type": "revoked", "count": <jumlah dihapus dari known set> }` |
| relay → HP | `{ "type": "mcp_request", "id": "<uuid>", "payload": { "...JSON-RPC..." } }` | — |
| HP → relay | `{ "type": "mcp_response", "id": "<uuid>", "payload": { "...JSON-RPC..." } }` | diteruskan ke client MCP |
| relay → HP | `{ "type": "error", "error": "<pesan>" }` | pesan tidak valid / rate limit |

Pencabutan token: HP mengirim register penuh berisi hash yang masih aktif
**plus** pesan `revoke` untuk hash yang dicabut. Hash yang di-revoke
dihapus dari known set (bila tidak ada koneksi lain yang mendaftarkannya),
sehingga token lama sesudah itu mendapat **401**, bukan 503.

Satu pesan WebSocket maksimum 1 MiB. Pesan kontrol (register/revoke/ping)
dibatasi 30 per menit per koneksi.

### `POST /mcp` (client MCP → relay)

Header wajib: `Authorization: Bearer <token MCP dari aplikasi>`.
Body adalah satu objek JSON-RPC (maksimum 256 KB), diteruskan apa adanya
ke HP; balasan HP dikembalikan sebagai JSON.

| Kondisi | Status | Keterangan |
| --- | --- | --- |
| Tanpa token / format salah | 401 | Error JSON-RPC `-32001` |
| Hash token tidak pernah terdaftar (atau sudah di-revoke) | 401 | Error JSON-RPC `-32001` |
| Token dikenal tetapi HP offline | 503 | Jujur: buka aplikasi di HP lalu coba lagi |
| HP online, balasan diterima | 200 | Payload JSON-RPC dari HP apa adanya |
| HP tidak merespons 30 detik | 504 | Error JSON-RPC `-32003` |
| Body bukan JSON valid / bukan objek | 400 | Error JSON-RPC `-32700` / `-32600` |
| Body > 256 KB | 413 | Error JSON-RPC `-32005` |
| Rate limit terlampaui | 429 | Header `Retry-After` (detik) |
| Method salah di path sah | 405 | Header `Allow` |
| Path lain | 404 | — |
| `/relay/connect` tanpa upgrade WebSocket | 426 | Header `Upgrade: websocket` |

Rate limit `POST /mcp`: 60 request/menit per IP dan 120 request/menit per
hash token (sliding window di Durable Object).

## Cara Muse terhubung

1. Di aplikasi NEXORA Wallet, buat token MCP dan aktifkan relay. Aplikasi
   mendaftarkan hash token ke `wss://wallet.xcode.eu.org/relay/connect`.
2. Konfigurasikan client MCP (transport Streamable HTTP) dengan:
   - URL: `https://wallet.xcode.eu.org/mcp`
   - Header: `Authorization: Bearer <token MCP dari aplikasi>`
3. Contoh uji manual:

   ```bash
   curl -s https://wallet.xcode.eu.org/health

   curl -s -X POST https://wallet.xcode.eu.org/mcp \
     -H "Authorization: Bearer <token MCP dari aplikasi>" \
     -H "Content-Type: application/json" \
     -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
   ```

   Token jangan ditempel ke chat, log, atau repo. Simpan hanya di
   konfigurasi client MCP dan aplikasi.

## Batasan yang harus diketahui

- **HP harus online dan aplikasi wallet terbuka/terhubung** agar tools
  yang butuh data wallet bisa dijawab. Bila HP offline, relay menjawab
  503 apa adanya — relay tidak menyimpan salinan data wallet dan tidak
  mengarang jawaban.
- Relay hanya meneruskan; ketersediaan dan isi tools sepenuhnya ditentukan
  aplikasi di HP. Tools bersifat read-only.
- Satu instance Durable Object global menampung semua koneksi; cukup untuk
  pemakaian personal, bukan multi-tenant publik.
- Balasan HP yang datang setelah timeout 30 detik diabaikan.

## Pengembangan dan deploy ulang

Prasyarat: Node.js dan akun Cloudflare pemilik zona `xcode.eu.org`.
Subdomain `wallet.xcode.eu.org` dipasang sebagai custom domain lewat
`routes` di `wrangler.jsonc` saat deploy.

```bash
npm install
npm run typecheck   # tsc --noEmit, harus bersih
npm test            # vitest unit test logika murni
npm run dev         # wrangler dev (lokal)
```

Deploy (dilakukan coordinator setelah review):

```bash
npx wrangler login   # sekali, akun pemilik zona xcode.eu.org
npm run deploy       # wrangler deploy
curl -s https://wallet.xcode.eu.org/health
```

Migrasi Durable Object pertama (`new_sqlite_classes: ["RelayHub"]`, tag
`v1`) berjalan otomatis pada deploy pertama.

## Struktur file

```text
wrangler.jsonc          konfigurasi Worker, binding RELAY_HUB, custom domain
package.json            script dev/deploy/typecheck/test
tsconfig.json           TypeScript strict + @cloudflare/workers-types
vitest.config.ts        unit test logika murni (tanpa pool Workers)
src/index.ts            entry point: routing, /health, forward ke RelayHub
src/router.ts           routing HTTP murni (di-unit-test)
src/auth/index.ts       parse Bearer, SHA-256 hex, validasi hash
src/mcp/index.ts        tipe JSON-RPC, parse payload, bentuk error
src/relay/RelayHub.ts   Durable Object: WS HP, known set, pending, /mcp
src/relay/messages.ts   validasi pesan WebSocket dari HP
src/security/           rate limit, header keamanan, audit log
src/types/index.ts      konstanta protokol dan tipe bersama
test/                   unit test auth/routing/rate-limit/pesan/MCP/header
```
