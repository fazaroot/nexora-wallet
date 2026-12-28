# Roadmap & Status Phase

Status per v1.2.0. "Berfungsi" berarti kode nyata terhubung dan
teruji unit/build; bukti perangkat POCO M6 dicatat terpisah dan
tidak diklaim sebelum Astr menguji.

| Phase | Isi | Status |
|---|---|---|
| 1 Foundation | Rust workspace 14 crate, vault Argon2id+AES-GCM, BIP-39, derivasi BTC/LTC/EVM/Solana/TRON teruji vektor publik, SQLite, UI onboarding/unlock, Capacitor+JNI | Selesai (unit test hijau) |
| 2 Blockchain core | Balance RPC/API publik, harga USD CoinGecko, receive QR, send EVM/BTC/LTC/SOL/TRX + testnet EVM, riwayat + receipt | Selesai di kode; uji mainnet/testnet nyata menunggu perangkat |
| 3 Asset management | Portfolio, USDT BEP-20/ERC-20/Polygon, custom token metadata on-chain, favorite/remove, transfer token | Selesai di kode |
| 4 Security analysis | Inspector selector bytecode mint/blacklist/pause/owner, owner(), pair likuiditas DEX, kategori risiko + alasan | Selesai sebagian jujur: verifikasi source explorer butuh API key (status tidak dapat diverifikasi), holder concentration & honeypot penuh belum |
| 5 Swap | Quote getAmountsOut PancakeSwap/Uniswap/QuickSwap V2, multi-hop, slippage, min received, price impact, approval exact, simulasi eth_call, broadcast | Selesai di kode; quote live bergantung likuiditas/RPC |
| 6 MCP | Token 256-bit hash-only, scope read-only, 10 tools dieksekusi di HP, draft transaksi, log request | Selesai di kode |
| 7 Cloudflare relay | Worker + Durable Object, WSS outbound HP, auth Bearer hash, 401/503/429, custom domain wallet.xcode.eu.org | Deploy + verifikasi live dicatat di laporan rilis |
| 8 Android final | FLAG_SECURE, allowBackup=false, auto-lock, biometrik Keystore opt-in, INTERNET permission, APK ARM64 CI + cek undefined symbols | Selesai di kode/CI; biometrik & relay latar belum terbukti di POCO M6 |

## Belum terbukti di POCO M6

- Install + buat/impor wallet + unlock biometrik. (Impor frasa dompet lain dan saldo 0,21 USDT BEP-20 terbukti di POCO M6 pada v1.0.2.)
- Balance nyata semua jaringan di jaringan seluler Astr (v1.0.0: BTC/LTC/BNB/SOL/TRX/USDT BEP-20 terbaca; ETH/POL gagal karena RPC default mati — diperbaiki v1.0.1, menunggu tes ulang).
- Kirim testnet Sepolia/BSC Testnet, lalu mainnet jumlah kecil.
- Swap quote + approval + swap jumlah kecil di BSC.
- Relay MCP: HP online, Muse memanggil tools, draft muncul.
- Auto-lock, FLAG_SECURE, performa Argon2id unlock.

## v1.1.0 (2026-12-29)

Selesai di kode + unit test: scan QR + buku alamat + anti-poisoning,
approval manager + revoke, multi-wallet dengan migrasi aman dari
v1.0.2, notifikasi lokal + foreground service relay, grafik harga
dan portofolio, WalletConnect v2 (Project ID bawaan, bisa diganti),
SPL + TRC-20, backup terenkripsi. Inisialisasi Web3Wallet dan
koneksi relay WalletConnect terverifikasi dari lingkungan build;
pairing nyata ke dApp menunggu uji perangkat.

Belum terbukti di POCO M6 untuk v1.1.0: scan QR kamera, foreground
service di HyperOS, notifikasi, pairing/sign WalletConnect ke dApp,
kirim SPL/TRC-20 nyata, restore backup antar-perangkat, ganti
wallet. Multi-akun turunan (index alamat) ditunda jujur; multi-
wallet penuh yang tersedia.

## v1.1.1 (2026-12-29)

- Perbaikan router QuickSwap Polygon (alamat lama salah checksum),
  audit on-chain semua kontrak bawaan, test checksum EIP-55, dan
  pembersihan catatan approval router lama.
- TRC-20 tahan rate-limit TronGrid: request dikurangi, retry
  terbatas backoff/Retry-After, cache saldo terakhir per wallet,
  API key TronGrid opsional lokal (tidak ikut backup).
- Chart trading candlestick OHLC 24J/7H/30H + MA + volume +
  crosshair, sparkline gradasi, UI glassmorphism orange-hitam soft.
- Signing Guard anti-drain, filter dust/spam, banner aktivitas
  tidak biasa, Pusat Keamanan + checklist anti-malware + panduan
  darurat wallet bocor.

Belum terbukti di POCO M6 untuk v1.1.1: chart/glass visual,
crosshair sentuh, TRC-20 saat TronGrid 429, Signing Guard ke dApp
nyata, Pusat Keamanan.

## v1.2.0 (2026-12-29) — Gasless Pimlico

Selesai di kode + unit test: kirim USDT gasless BSC/Ethereum/
Polygon via Pimlico ERC-20 Paymaster (EntryPoint 0.8, EIP-7702
Simple7702Account), quote ongkos USDT + total potong + sisa,
quote 10 menit dengan batas ongkos yang disetujui, API key
Pimlico lokal (tidak ditampilkan lagi/tidak ikut backup),
pengakuan delegasi eksplisit + password, Signing Guard untuk
delegasi/paymaster asing, approval persis ongkos tercatat di
Approval Manager, status + pencabutan delegasi di Pengaturan,
error spesifik (401 API key, 403 plan mainnet, 429, 5xx).
Markup Pimlico 10%; mainnet butuh pay-as-you-go berkartu, plan
gratis hanya testnet. Probe endpoint tanpa key: HTTP 401.

Belum terbukti: transaksi gasless live mainnet dan seluruh alur
di POCO M6 (butuh API key + plan mainnet Astr, lalu uji kirim
0,01 USDT). Account abstraction umum di luar gasless USDT ini
tetap di luar scope.

## Di luar scope v1.2.0

- Hardware wallet, multisig, account abstraction umum (selain gasless USDT Pimlico v1.2.0).
- NFT, staking, bridge.
- Verifikasi source contract via explorer API key, holder indexer,
  simulasi honeypot penuh.
- iOS.
