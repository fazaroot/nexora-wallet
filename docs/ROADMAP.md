# Roadmap & Status Phase

Status per v1.0.2. "Berfungsi" berarti kode nyata terhubung dan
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

- Install + buat/impor wallet + unlock (password dan biometrik).
- Balance nyata semua jaringan di jaringan seluler Astr (v1.0.0: BTC/LTC/BNB/SOL/TRX/USDT BEP-20 terbaca; ETH/POL gagal karena RPC default mati — diperbaiki v1.0.1, menunggu tes ulang).
- Kirim testnet Sepolia/BSC Testnet, lalu mainnet jumlah kecil.
- Swap quote + approval + swap jumlah kecil di BSC.
- Relay MCP: HP online, Muse memanggil tools, draft muncul.
- Auto-lock, FLAG_SECURE, performa Argon2id unlock.

## Di luar scope v1.0.2

- Hardware wallet, multisig, account abstraction.
- NFT, staking, bridge.
- Token Solana SPL / TRC-20 transfer (alamat+saldo native saja).
- Verifikasi source contract via explorer API key, holder indexer,
  simulasi honeypot penuh.
- iOS.
