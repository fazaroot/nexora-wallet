# NEXORA Wallet — Personal Edition

Non-custodial multi-chain cryptocurrency wallet Android pribadi.
Rust core + React/TypeScript + Capacitor, SQLite lokal, MCP relay
Cloudflare Workers untuk Muse AI.

> **Peringatan:** aplikasi ini belum diaudit keamanan secara independen.
> Uji dulu dengan testnet dan jumlah sangat kecil. Jangan simpan aset
> bernilai besar sebelum review keamanan dan uji perangkat selesai.
> Recovery phrase adalah satu-satunya backup: tulis offline, jangan
> screenshot, jangan kirim ke siapa pun termasuk AI.

## Fitur

- Buat/impor wallet BIP-39 (12/24 kata), vault Argon2id + AES-256-GCM,
  auto-lock, unlock biometrik opt-in (Android Keystore).
- Alamat + saldo nyata: BTC/LTC (BIP-84), ETH/BNB Smart Chain/Polygon
  (BIP-44, alamat EVM sama), Solana (SLIP-0010), TRON (BIP-44).
  USDT prioritas: BEP-20, ERC-20, Polygon. Testnet Sepolia & BSC Testnet.
- Kirim nyata dengan pratinjau fee + konfirmasi manual + password
  re-auth: EVM native/token (EIP-1559/legacy), BTC/LTC SegWit
  (BIP-143), SOL, TRX. Receive dengan QR code.
- Custom token EVM: metadata on-chain (name/symbol/decimals/supply),
  saldo nyata, favorite, inspector risiko (selector bytecode, owner,
  likuiditas DEX) dengan kategori + alasan. Tidak pernah label "aman"
  absolut.
- Swap DEX V2 on-chain tanpa API key: PancakeSwap V2 (BSC),
  Uniswap V2 (Ethereum), QuickSwap V2 (Polygon, router
  `0xa5E0829CaCEd8fFDD4De3c43696c57F7D7A678ff`). Quote
  `getAmountsOut`, slippage, minimum received, price impact,
  approval exact amount, simulasi `eth_call` sebelum kirim.
- Riwayat transaksi lokal SQLite + status receipt + riwayat chain
  BTC/LTC/Solana/TRON dari API publik.
- Muse AI via MCP: token 256-bit buatan aplikasi (hash saja yang
  disimpan), relay Cloudflare Workers di
  `https://wallet.xcode.eu.org/mcp` (configurable di Settings),
  tools read-only + draft transaksi. AI tidak bisa signing, mengirim,
  atau mengakses private key/mnemonic.

## v1.2.0 — Gasless Pimlico (2026-12-29)

- Kirim USDT tanpa koin native di BNB Smart Chain, Ethereum, dan
  Polygon lewat Pimlico ERC-20 Paymaster: Pimlico membayar gas
  native, ongkos dipotong langsung dari USDT yang sama dalam satu
  UserOperation ERC-4337 EntryPoint 0.8. Aplikasi tidak menalangi
  gas dan tidak ada deposit gas dari kami. Markup Pimlico 10%
  (pay-as-you-go) tercermin di quote; quote berlaku 10 menit,
  ongkos maksimum + total potong + sisa ditampilkan sebelum
  konfirmasi, dan eksekusi membatalkan diri bila ongkos naik
  melewati maksimum yang disetujui. Saldo harus cukup untuk jumlah
  kirim + ongkos (jangan kirim seluruh saldo).
- API key Pimlico milik pengguna diisi di Pengaturan (input
  password, tidak ditampilkan lagi, tidak di-log, tidak ikut
  backup, hanya dikirim ke api.pimlico.io). Tanpa API key gasless
  nonaktif dengan penjelasan; kirim biasa tetap jalan. Plan gratis
  Pimlico hanya testnet dan tidak mencakup ERC-20 Paymaster;
  mainnet membutuhkan pay-as-you-go dengan kartu terdaftar di
  dashboard.pimlico.io (tanpa biaya bulanan).
- Akun EOA didelegasikan EIP-7702 ke Simple7702Account
  `0xe6Cae83BdE06E4c305530e199D7217f42808555B` (alamat/saldo tetap)
  hanya setelah penjelasan + pengakuan eksplisit + password.
  Signing Guard memblokir delegasi asing dan paymaster asing.
  Approval ke paymaster persis ongkos maksimum quote (tidak
  unlimited) dan tercatat di Approval Manager. Status delegasi per
  jaringan dan pencabutan delegasi (butuh sedikit koin native)
  tersedia di Pengaturan.
- Belum terbukti live: belum ada transaksi gasless mainnet yang
  berhasil dari aplikasi ini (butuh API key + plan mainnet
  pengguna dan uji POCO M6). Probe endpoint tanpa API key
  mengembalikan HTTP 401 sesuai harapan.

## v1.1.1 (backend, 2026-12-29)

- Signing Guard anti-drain untuk WalletConnect: decode
  approve/transfer/transferFrom/setApprovalForAll/permit/multicall/
  swap, deteksi unlimited approve, blind personal_sign, Permit
  EIP-2612/Permit2, simulasi `eth_call` (revert = blokir), dan
  pengakuan eksplisit wajib untuk risiko high/critical. Approval
  dari sesi WC tercatat berlabel nama/domain dApp.
- TRON tahan rate limit: retry terbatas 429/5xx dengan Retry-After,
  API key TronGrid opsional di Pengaturan (hanya dikirim ke
  api.trongrid.io/base TRON terkonfigurasi, tidak pernah ikut
  backup), metadata TRC-20 sekuensial terbatas, dan cache saldo
  TRC-20 terakhir per wallet yang ditandai stale saat 429 — bukan
  saldo 0 palsu. Tanpa fallback TRON baru (endpoint alternatif yang
  diprobe rusak/deprecated).
- Grafik harga CoinGecko: points + candles OHLC + volumes untuk
  1/7/30 hari, cache per simbol+hari, satu sumber gagal tidak
  menggagalkan semuanya.
- Anti-dust/drain: riwayat terima sangat kecil dari pengirim tak
  dikenal ditandai dust/spam, dan saldo keluar besar tanpa transaksi
  lokal dicatat sebagai aktivitas tidak biasa untuk banner UI.
- Router QuickSwap Polygon diperbaiki dan catatan approval router
  lama yang salah dibersihkan saat migrasi; semua alamat bawaan EVM
  teruji checksum EIP-55.

## v1.1.0 (semua fitur, 2026-12-29)

- Scan QR alamat tujuan (ML Kit terbundel, offline) + parse URI
  pembayaran `ethereum:`/`bitcoin:`/`solana:`/`tron:`, buku alamat
  SQLite, peringatan address poisoning.
- Approval manager: approval tercatat aplikasi + cek router DEX
  dikenal, allowance on-chain, cabut approval dengan konfirmasi
  password. Bukan daftar lengkap semua approval on-chain.
- Multi-wallet: beberapa wallet terpisah, masing-masing vault
  terenkripsi sendiri; wallet lama hasil migrasi otomatis jadi
  wallet pertama tanpa kehilangan data.
- Notifikasi transaksi lokal + foreground service opsional yang
  menjaga relay MCP tetap hidup di latar belakang (batas HyperOS
  dan Android 15 berlaku, bukan push server).
- Grafik harga 24j/7h (CoinGecko, cache) + riwayat nilai
  portofolio dari snapshot lokal.
- WalletConnect v2: pairing scan/tempel URI, proposal dan request
  selalu pratinjau + konfirmasi password, tidak pernah auto-sign.
  Project ID bawaan tersedia dan bisa diganti di Pengaturan.
- Token Solana SPL dan TRON TRC-20: daftar, saldo, terima, kirim
  dengan pratinjau biaya (rent ATA / energy).
- Backup `.nexorabackup` terenkripsi password (Argon2id +
  AES-256-GCM), ekspor/impor dengan pratinjau isi; tidak ada
  mnemonic/private key plaintext di file.

## v1.0.2 (masukan Astr 2026-12-29)

- Konfirmasi backup wallet baru tanpa mengetik: kata frasa ditampilkan
  teracak sebagai chip, ketuk untuk mengurutkan sesuai catatan; bisa
  dibatalkan, tombol lanjut aktif hanya bila urutan benar.
- Impor frasa dari dompet lain tanpa ketik manual penuh: slot 12/24
  kata, ketik huruf awal lalu ketuk saran kata BIP-39, atau tempel
  frasa utuh yang otomatis terpecah ke slot. Wordlist Inggris
  terbundel lokal dari paket `@scure/bip39` lisensi MIT; validasi
  checksum final tetap di Rust.
- Kartu coin Beranda/Aset benar-benar terpisah (gap 17px, border +
  radius + glow sendiri, tanpa kontainer bersama), animasi masuk
  berurutan, efek tekan, shimmer saat loading, transisi halaman;
  menghormati `prefers-reduced-motion`.
- Palette orange + hitam soft di semua halaman.

## v1.0.1 (perbaikan tes POCO M6 2026-12-29)

- RPC default Ethereum/Polygon/Sepolia diganti endpoint publik yang
  hidup (PublicNode) + fallback otomatis (dRPC dll) untuk balance,
  token, quote, gas, receipt, dan broadcast. Setting lama yang persis
  default mati v1.0.0 dimigrasikan otomatis saat install-over.
- Error jaringan disanitasi: tidak ada lagi body HTML/JSON mentah atau
  label "Input tidak valid" untuk kegagalan RPC.
- Timestamp tampil sebagai tanggal/jam lokal; portofolio sebagian
  gagal ditandai tidak lengkap, bukan stale.
- Kartu aset Beranda/Aset berjarak lega dengan logo kripto asli
  terbundel lokal (offline). Logo dari paket
  [cryptocurrency-icons](https://github.com/atomiclabs/cryptocurrency-icons)
  lisensi CC0-1.0; custom token tanpa logo memakai monogram.

## Arsitektur

```text
nexora-wallet/
├── android/            Capacitor Android (Java plugin + JNI + relay WS + biometrik)
├── frontend/           React + TypeScript + Vite (UI Bahasa Indonesia)
├── rust/               Workspace crate wallet-*
│   ├── wallet-core     tipe bersama, error, parse/format unit
│   ├── wallet-crypto   BIP-39/32, SLIP-0010, vault Argon2id+AES-GCM
│   ├── wallet-storage  SQLite (vault ciphertext, settings, token, MCP hash, riwayat, draft)
│   ├── wallet-networks registry jaringan, USDT, DEX config
│   ├── wallet-bitcoin  BIP-84 + transaksi P2WPKH BIP-143
│   ├── wallet-litecoin BIP-84 Litecoin
│   ├── wallet-evm      EIP-55, ABI ERC-20/DEX, tx legacy+EIP-1559
│   ├── wallet-solana   SLIP-0010 + transfer SOL
│   ├── wallet-tron     base58check + signing txID
│   ├── wallet-token-manager  validasi/registry custom token
│   ├── wallet-security model indikator risiko
│   ├── wallet-swap     validasi quote + matematika slippage
│   ├── wallet-mcp      token MCP + izin read-only
│   └── wallet-ffi      sesi, JSON command, JNI/C ABI, RPC, MCP exec
├── cloudflare/worker/  MCP relay (Durable Object, WSS outbound dari HP)
├── docs/ROADMAP.md     status phase 1-8 jujur
└── SECURITY.md         model ancaman dan batasan
```

Private key/mnemonic tidak pernah keluar HP: signing lokal di Rust,
yang dikirim ke RPC hanya raw transaction bertanda tangan dan query
publik. Relay hanya meneruskan JSON-RPC MCP read-only dan menyimpan
hash token.

## Build

Prasyarat: Rust + cargo-ndk, Node 20+, JDK 21, Android SDK + NDK 26.

```bash
cargo test --workspace --manifest-path rust/Cargo.toml
npm --prefix frontend ci && npm --prefix frontend run build
cd cloudflare/worker && npm ci && npm run typecheck && npm test
ANDROID_NDK_HOME=~/Android/Sdk/ndk/26.3.11579264 ./scripts/build-android.sh
```

APK debug ARM64: `android/app/build/outputs/apk/debug/app-debug.apk`.
CI GitHub Actions (`.github/workflows/android.yml`) menjalankan test
Rust + Worker, build APK, cek undefined symbols `.so`, dan upload
artifact.

## Konek Muse ke MCP relay

1. Di aplikasi: AI Assistant → buat token MCP → copy token (hanya
   ditampilkan sekali).
2. Tekan Hubungkan relay (HP harus online; wallet harus terbuka untuk
   tools data).
3. Di Muse, tambahkan MCP server HTTP:
   - URL: `https://wallet.xcode.eu.org/mcp`
   - Header: `Authorization: Bearer <token dari aplikasi>`
4. Tools yang tersedia read-only: `wallet.get_balance`,
   `wallet.get_assets`, `wallet.get_transactions`,
   `wallet.get_address`, `token.inspect`, `token.verify_contract`,
   `network.get_fee`, `transaction.explain`,
   `transaction.create_draft`, `wallet.get_networks`.
   Draft muncul di aplikasi untuk ditinjau manual; AI tidak pernah
   mengirim transaksi.

Relay URL bisa diganti di Settings bila domain Worker berubah, tanpa
rebuild APK.

## Deploy Worker ulang

```bash
cd cloudflare/worker
npx wrangler login   # sekali, akun pemilik zona xcode.eu.org
npx wrangler deploy
```

Custom domain `wallet.xcode.eu.org` terkonfigurasi di
`wrangler.jsonc`. Jangan mengubah record `hub.xcode.eu.org`.

## Batasan jujur

Lihat `docs/ROADMAP.md` dan `SECURITY.md`. Ringkasnya: belum audit,
belum terbukti penuh di POCO M6, verifikasi source contract via
explorer butuh API key (status ditampilkan tidak dapat diverifikasi),
konsentrasi holder/honeypot penuh belum diperiksa, harga USD dari
CoinGecko bisa gagal (ditampilkan —), API publik (mempool.space,
TronGrid, RPC publik) punya rate limit.
