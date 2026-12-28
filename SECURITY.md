# Keamanan NEXORA Wallet

## Prinsip

- **Non-custodial.** Private key dan recovery phrase hanya ada di HP.
  Tidak ada backend custodial, tidak ada API key AI.
- **Signing lokal.** Transaksi ditandatangani Rust di perangkat setelah
  pratinjau + konfirmasi manual + password re-auth. RPC hanya menerima
  raw transaction bertanda tangan dan query publik.
- **AI read-only.** Muse via MCP hanya membaca saldo/aset/riwayat/
  alamat, memeriksa token, menjelaskan transaksi, dan membuat draft.
  Tools signing/kirim/akses secret tidak ada dan ditolak bila diminta.
  Draft harus ditinjau dan dikirim manual dari aplikasi.
- **Token MCP bukan kunci wallet.** Token 256-bit buatan aplikasi,
  yang disimpan di HP dan relay hanya hash SHA-256. Token bisa
  dicabut kapan pun. Jangan pernah memakai mnemonic/private key
  sebagai token.

## Vault

- Mnemonic dienkripsi Argon2id (m=64 MiB, t=3, p=1) + AES-256-GCM,
  salt dan nonce acak per vault. SQLite hanya menyimpan ciphertext.
- Password tidak disimpan di mana pun. Lupa password + hilang mnemonic
  = aset hilang permanen.
- Sesi seed di memori Rust dan di-zeroize saat lock/auto-lock.
- Unlock biometrik bersifat opt-in: password dienkripsi kunci
  AES-256-GCM Android Keystore yang mewajibkan biometrik kuat per
  pemakaian. Enkripsi software/Keystore tidak menjadikan wallet
  setara hardware wallet.
- `FLAG_SECURE` aktif, `allowBackup=false`, mnemonic tanpa tombol copy.

## Ancaman dan batasan yang diketahui

- **Belum ada audit keamanan independen.** Jangan simpan aset bernilai
  besar. Uji testnet dulu, lalu mainnet jumlah sangat kecil.
- Perangkat yang sudah dikompromikan (malware/root) bisa mencuri
  mnemonic saat ditampilkan/diketik. Aplikasi tidak bisa melawan itu.
- RPC/API publik bisa berbohong soal saldo/riwayat/fee atau offline.
  RPC URL per jaringan bisa diganti di Settings ke node sendiri.
  Transaksi yang sudah ditandatangani tidak bisa diubah RPC, tapi
  RPC bisa menahan broadcast atau memberi fee estimate buruk —
  selalu periksa pratinjau fee.
- Inspector token adalah analisis statis (selector bytecode, owner,
  pair likuiditas) + metadata on-chain. Contract terverifikasi saja
  bukan jaminan aman. Konsentrasi holder dan honeypot penuh belum
  diperiksa. Token micin bisa tetap rug/honeypot walau indikator
  terlihat rendah.
- Swap memakai router DEX V2 publik. Harga bisa bergerak antara quote
  dan konfirmasi; slippage dan minimum received adalah perlindungan
  utama. Approval diberikan sebesar jumlah swap persis, bukan
  unlimited.
- Relay MCP: HP konek outbound WSS; Worker menyimpan hash token dan
  meneruskan JSON-RPC. HP offline/terkunci = error jujur. Siapa pun
  yang memegang token MCP bisa membaca saldo/alamat/riwayat selama
  HP online dan wallet terbuka — jaga token seperti password baca,
  cabut bila bocor.
- Alamat EVM sama di semua jaringan EVM. Mengirim USDT ke jaringan
  yang salah bisa menghilangkan aset. Aplikasi memberi peringatan,
  keputusan akhir di pengguna.
- Address poisoning: periksa alamat tujuan karakter per karakter,
  jangan copy dari riwayat transaksi masuk.

## Pelaporan

Ini proyek pribadi. Bila menemukan celah, jangan eksploitasi aset
orang lain; catat langkah reproduksi tanpa menyertakan mnemonic,
private key, password, atau token asli.

## v1.1.0

- Setiap wallet punya vault terenkripsi sendiri; mengganti wallet
  aktif meminta password wallet tujuan, menghapus wallet meminta
  password wallet itu. Auto-lock mengunci sesi.
- WalletConnect tidak pernah auto-sign: proposal sesi dan setiap
  request (personal_sign, typed data, transaksi) wajib pratinjau +
  konfirmasi password. dApp yang terhubung bisa meminta tanda
  tangan berbahaya — baca isi pratinjau, tolak bila ragu.
- File backup terenkripsi password backup; siapa pun yang punya
  file + password backup bisa memulihkan wallet. Simpan terpisah.
- Approval manager hanya mencakup approval tercatat aplikasi dan
  router DEX dikenal, bukan semua approval on-chain. Cabut approval
  yang tidak dikenal/dipakai.
- Foreground service menjaga proses dan relay MCP tetap hidup;
  relay tetap hanya meneruskan tools read-only + draft. HyperOS
  bisa tetap membunuh proses; itu batas platform, bukan jaminan.
- Scan QR tidak menyimpan gambar kamera; URI pembayaran tetap
  divalidasi jaringan dan alamatnya sebelum kirim.

## v1.1.1

- Signing Guard menganalisis permintaan WalletConnect sebelum tanda
  tangan: unlimited approve, setApprovalForAll, permit/Permit2,
  blind sign, multicall approve+transfer, dan transferFrom dari
  alamat sendiri (diblokir) ditandai dengan tingkat risiko dan teks
  pengakuan. Simulasi `eth_call` yang revert memblokir eksekusi.
  Guard adalah lapisan peringatan, bukan jaminan: dApp jahat tetap
  bisa meminta transaksi yang terlihat sah.
- API key TronGrid disimpan lokal sebagai setting, hanya dikirim
  sebagai header ke api.trongrid.io atau base TRON yang dikonfigurasi
  pengguna, tidak di-log, dan tidak pernah masuk file backup.
- Transaksi dust dari pengirim tak dikenal ditandai di riwayat;
  jangan berinteraksi dengan pengirimnya atau menyalin alamat dari
  riwayat masuk (address poisoning). Saldo keluar besar yang tidak
  dimulai dari aplikasi dicatat untuk banner peringatan.

## v1.2.0 — Gasless Pimlico & delegasi EIP-7702

- API key Pimlico disimpan lokal sebagai setting, hanya dikirim ke
  api.pimlico.io, tidak di-log, tidak ditampilkan lagi setelah
  disimpan, dan tidak pernah masuk file backup. Siapa pun yang
  memegang API key bisa memakai kuota/plan Pimlico-mu; jaga seperti
  password dan cabut/regenerasi di dashboard Pimlico bila bocor.
- Delegasi EIP-7702 mengubah akun EOA menjadi smart account
  Simple7702Account (`0xe6Cae83BdE06E4c305530e199D7217f42808555B`)
  sampai dicabut. Alamat dan aset tetap sama, tetapi kode kontrak
  itu kini mengatur validasi UserOperation akunmu. Aplikasi hanya
  mendelegasikan ke alamat itu setelah pengakuan eksplisit +
  password, dan memblokir gasless bila terdeteksi delegasi ke
  alamat asing. Jangan pernah menyetujui delegasi EIP-7702 ke
  alamat lain dari situs/aplikasi mana pun — delegasi jahat adalah
  pola drain baru. Pencabutan delegasi tersedia di Pengaturan dan
  membutuhkan sedikit koin native untuk gas.
- Approval USDT ke ERC-20 Paymaster Pimlico
  (`0x888888888888Ec68A58AB8094Cc1AD20Ba3D2402`) diberikan persis
  sebesar ongkos maksimum quote, tidak pernah unlimited, dan
  tercatat di Approval Manager. Sisa allowance setelah transaksi
  bisa dicabut dari Approval Manager (butuh koin native).
- Pimlico sebagai bundler/paymaster dapat melihat alamat, tujuan,
  dan jumlah UserOperation, serta bisa menolak/menunda transaksi;
  ia tidak bisa mengubah isi yang sudah ditandatangani atau
  mengambil aset di luar ongkos quote. Private key/frasa tetap
  lokal dan signing tetap lokal setelah password.
- Model biaya: markup Pimlico 10% di quote, tanpa deposit gas dari
  aplikasi. Mainnet membutuhkan plan pay-as-you-go Pimlico (kartu
  terdaftar); plan gratis hanya testnet. Belum ada audit keamanan
  independen dan gasless belum terbukti transaksi live di POCO M6;
  uji pertama gunakan jumlah sangat kecil (mis. 0,01 USDT).
