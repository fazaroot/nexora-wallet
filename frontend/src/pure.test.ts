// Test modul murni v1.1.1 (termasuk v1.1.0): QR pembayaran, URI WalletConnect, grafik,
// deteksi perubahan saldo. Dijalankan via `npm test` (tsc + node).
import { networkMismatchWarning, normalizeAmount, parsePaymentQr, weiToEtherString } from './qr.js';
import {
  caipChainToNetwork,
  chainLabel,
  decodeSignMessage,
  networkToCaipChain,
  parseWcUri,
  personalSignParts,
  summarizeWcTransaction,
} from './wc.js';
import { buildLineChart, downsample, fmtChangePercent } from './chart.js';
import { detectBalanceChanges, parseBalanceDisplay, snapshotFromAssets } from './balance.js';

let passed = 0;
function check(name: string, cond: boolean) {
  if (!cond) throw new Error(`GAGAL: ${name}`);
  passed++;
  console.log(`ok - ${name}`);
}
const nameOf = (id: string) => id;

// --- QR: alamat polos ---
check('alamat EVM polos -> evm',
  parsePaymentQr('0xdAC17F958D2ee523a2206206994597C13D831ec7')?.network === 'evm');
check('alamat BTC bech32 polos',
  parsePaymentQr('bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq')?.network === 'bitcoin');
check('alamat TRON polos',
  parsePaymentQr('TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t')?.network === 'tron');
check('alamat Solana polos',
  parsePaymentQr('7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU')?.network === 'solana');
check('teks ngawur -> null', parsePaymentQr('halo dunia') === null);
check('kosong -> null', parsePaymentQr('   ') === null);
check('skema http -> null', parsePaymentQr('https://contoh.com/bayar') === null);

// --- QR: ethereum: EIP-681 ---
const eth = parsePaymentQr('ethereum:0xdAC17F958D2ee523a2206206994597C13D831ec7@1?value=1500000000000000000');
check('ethereum URI jaringan ethereum', eth?.network === 'ethereum' && eth.chainId === 1);
check('ethereum URI value wei -> ether', eth?.amount === '1.5');
const bnb = parsePaymentQr('ethereum:0xdAC17F958D2ee523a2206206994597C13D831ec7@56?value=2e18');
check('ethereum URI chain 56 -> bnb, notasi ilmiah', bnb?.network === 'bnb' && bnb.amount === '2');
const noChain = parsePaymentQr('ethereum:0xdAC17F958D2ee523a2206206994597C13D831ec7');
check('ethereum URI tanpa chain -> evm ambigu', noChain?.network === 'evm');
const unknownChain = parsePaymentQr('ethereum:0xdAC17F958D2ee523a2206206994597C13D831ec7@999');
check('chain tak dikenal -> network null + peringatan',
  unknownChain?.network === null && (unknownChain?.warnings.length ?? 0) > 0);
const transfer = parsePaymentQr(
  'ethereum:0xdAC17F958D2ee523a2206206994597C13D831ec7@1/transfer?address=0x1111111111111111111111111111111111111111&uint256=5000000',
);
check('EIP-681 transfer: penerima benar', transfer?.address === '0x1111111111111111111111111111111111111111');
check('EIP-681 transfer: contract + amountRaw',
  transfer?.tokenContract?.startsWith('0xdAC') === true && transfer?.amountRaw === '5000000');
check('EIP-681 transfer: amount desimal tidak ditebak', transfer?.amount === undefined);

// --- QR: bitcoin/solana/tron URI ---
const btc = parsePaymentQr('bitcoin:bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq?amount=0.0010&label=Donasi');
check('bitcoin URI amount+label', btc?.amount === '0.001' && btc?.label === 'Donasi' && btc?.network === 'bitcoin');
const sol = parsePaymentQr('solana:7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU?amount=2.5');
check('solana URI amount', sol?.amount === '2.5' && sol?.network === 'solana');
const spl = parsePaymentQr(
  'solana:7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU?amount=10&spl-token=EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v',
);
check('solana URI spl-token terbaca + peringatan',
  spl?.splTokenMint?.startsWith('EPj') === true && (spl?.warnings.length ?? 0) > 0);
const trx = parsePaymentQr('tron:TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t?amount=100');
check('tron URI amount', trx?.amount === '100' && trx?.network === 'tron');
check('bitcoin URI alamat invalid -> null', parsePaymentQr('bitcoin:bukanalamat?amount=1') === null);

// --- QR: mismatch jaringan ---
const parsedBtc = parsePaymentQr('bitcoin:bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq')!;
check('mismatch BTC vs ethereum diperingatkan',
  networkMismatchWarning(parsedBtc, 'ethereum', nameOf) !== null);
check('cocok BTC vs bitcoin tanpa peringatan',
  networkMismatchWarning(parsedBtc, 'bitcoin', nameOf) === null);
const parsedEvm = parsePaymentQr('0xdAC17F958D2ee523a2206206994597C13D831ec7')!;
check('alamat evm cocok di bnb', networkMismatchWarning(parsedEvm, 'bnb', nameOf) === null);
check('alamat evm mismatch di solana', networkMismatchWarning(parsedEvm, 'solana', nameOf) !== null);

// --- helper jumlah ---
check('normalizeAmount buang nol belakang', normalizeAmount('0.0010') === '0.001');
check('normalizeAmount nol ditolak', normalizeAmount('0') === null);
check('normalizeAmount teks ditolak', normalizeAmount('abc') === null);
check('wei 1 ether', weiToEtherString('1000000000000000000') === '1');
check('wei notasi ilmiah 2.5e17', weiToEtherString('2.5e17') === '0.25');
check('wei invalid', weiToEtherString('xyz') === null);

// --- WalletConnect URI ---
const wcUri = `wc:${'a'.repeat(64)}@2?relay-protocol=irn&symKey=${'b'.repeat(64)}&expiryTimestamp=1893456000`;
const wc = parseWcUri(wcUri);
check('wc URI valid terparse', wc?.version === 2 && wc.relayProtocol === 'irn' && wc.expiryTimestamp === 1893456000);
check('wc URI tanpa symKey -> null', parseWcUri(`wc:${'a'.repeat(64)}@2?relay-protocol=irn`) === null);
check('wc URI topic pendek -> null', parseWcUri('wc:abc@2?relay-protocol=irn&symKey=' + 'b'.repeat(64)) === null);
check('bukan wc URI -> null', parseWcUri('ethereum:0xdAC17F958D2ee523a2206206994597C13D831ec7') === null);
check('caip bnb', caipChainToNetwork('eip155:56') === 'bnb' && networkToCaipChain('polygon') === 'eip155:137');
check('caip tak didukung', caipChainToNetwork('eip155:42161') === null && networkToCaipChain('solana') === null);
check('label chain', chainLabel('eip155:1').includes('Ethereum'));
const hexMsg = '0x' + [...'Halo NEXORA'].map((c) => c.charCodeAt(0).toString(16).padStart(2, '0')).join('');
check('decode personal_sign hex', decodeSignMessage(hexMsg).text === 'Halo NEXORA');
check('decode personal_sign teks', decodeSignMessage('Halo').text === 'Halo');
check('personal_sign parts urutan normal',
  personalSignParts(['pesan', '0x1111111111111111111111111111111111111111'])?.message === 'pesan');
check('personal_sign parts urutan terbalik',
  personalSignParts(['0x1111111111111111111111111111111111111111', 'pesan'])?.message === 'pesan');
const txSum = summarizeWcTransaction([{ to: '0x1111111111111111111111111111111111111111', value: '0xde0b6b3a7640000', data: '0xa9059cbb' }]);
check('ringkasan tx WC value ether', txSum?.valueEther === '1' && txSum.hasData);
check('ringkasan tx WC tanpa data',
  summarizeWcTransaction([{ to: '0x1111111111111111111111111111111111111111' }])?.hasData === false);
check('ringkasan tx WC invalid -> null', summarizeWcTransaction([{ to: 'bukan' }]) === null);

// --- Grafik ---
const chart = buildLineChart([10, 12, 11, 15], 300, 80, 4);
check('grafik path terbentuk', !!chart && chart.path.startsWith('M4.0,'));
check('grafik min/max/first/last', chart?.min === 10 && chart.max === 15 && chart.first === 10 && chart.last === 15);
check('grafik changePercent +50', chart?.changePercent === 50 && chart.up);
check('grafik turun', buildLineChart([15, 10])?.up === false);
check('grafik rata tidak NaN', !(buildLineChart([5, 5, 5])?.path.includes('NaN') ?? true));
check('grafik <2 titik -> null', buildLineChart([5]) === null && buildLineChart([]) === null);
check('grafik abaikan NaN', buildLineChart([1, NaN, 2]) !== null);
check('downsample membatasi titik', downsample(Array.from({ length: 500 }, (_, i) => i), 90).length === 90);
check('downsample pertahankan ujung', (() => { const d = downsample([0, 1, 2, 3, 4], 3); return d[0] === 0 && d[2] === 4; })());
check('format persen ID', fmtChangePercent(2.5) === '+2,50%' && fmtChangePercent(-1) === '−1,00%' && fmtChangePercent(null) === '—');

// --- Deteksi perubahan saldo ---
check('parse saldo ribuan', parseBalanceDisplay('1,234.5') === 1234.5);
check('parse saldo kecil', parseBalanceDisplay('0.001') === 0.001);
check('parse saldo null', parseBalanceDisplay(null) === null && parseBalanceDisplay('—') === null);
const snap = (bal: string, usd: number | null, error: string | null = null) =>
  snapshotFromAssets([{ id: 1, network_id: 'ethereum', symbol: 'ETH', contract_address: null, balance_display: bal, usd_value: usd, error }]);
check('saldo naik berarti terdeteksi',
  detectBalanceChanges(snap('1', 3000), snap('1.1', 3300))[0]?.direction === 'masuk');
check('saldo turun berarti terdeteksi',
  detectBalanceChanges(snap('1', 3000), snap('0.9', 2700))[0]?.direction === 'keluar');
check('perubahan debu persen kecil diabaikan',
  detectBalanceChanges(snap('1', 3000), snap('1.001', 3003)).length === 0);
check('perubahan persen besar tapi USD debu diabaikan',
  detectBalanceChanges(snap('100', 0.10), snap('200', 0.20)).length === 0);
check('dari nol ke ada terdeteksi bila USD berarti',
  detectBalanceChanges(snap('0', 0), snap('0.5', 1500)).length === 1);
check('aset error tidak dianggap perubahan',
  detectBalanceChanges(snap('1', 3000), snap('0', 0, 'RPC gagal')).length === 0);
check('tanpa harga USD persen menentukan',
  detectBalanceChanges(snap('10', null), snap('11', null)).length === 1);
check('saldo sama tidak ada perubahan',
  detectBalanceChanges(snap('1', 3000), snap('1', 3100)).length === 0);


// --- Chart trading v1.1.1 ---
import {
  alignVolumes, candleChangePercent, candlesFromPoints, crosshairIndex,
  downsampleCandles, fmtPriceAdaptive, fmtVolume, movingAverage,
  normalizeCandles, parseTimeMs, pickMaPeriods, priceDomain,
} from './chart.js';
import {
  analyzeCalldata, analyzePersonalSign, analyzeTypedData, calldataAddress,
  decodeSelector, dustLabel, extractUnusualActivity, guardAcksSatisfied,
  isDustTx, isUnlimitedAmount, mergeGuard, normalizeBackendGuard,
  normalizeUnusualActivity, parseAmountNumber,
} from './guard.js';

check('parseTimeMs detik', parseTimeMs(1700000000) === 1700000000000);
check('parseTimeMs milidetik', parseTimeMs(1700000000000) === 1700000000000);
check('parseTimeMs epoch lama', parseTimeMs('epoch:1700000000') === 1700000000000);
check('parseTimeMs ISO', parseTimeMs('2026-12-29T00:00:00.000Z') === Date.parse('2026-12-29T00:00:00.000Z'));
check('parseTimeMs invalid null', parseTimeMs('bukan tanggal') === null && parseTimeMs(0) === null);

const norm = normalizeCandles([
  { t: 1700003600, open: 10, high: 9, low: 11, close: 12 },
  { t: 1700000000, open: 8, high: 9, low: 7, close: 10 },
  { t: 1700000000, open: 10, high: 10.5, low: 9.5, close: 10.2 },
  { t: 1700007200, open: -1, high: 1, low: 1, close: 1 },
]);
check('normalizeCandles urut+gabung+buang invalid', norm.length === 2 && norm[0].close === 10.2);
check('normalizeCandles high/low dipaksa konsisten',
  norm[1].high >= 12 && norm[1].low <= 10);
check('normalizeCandles kosong/absen', normalizeCandles(null).length === 0 && normalizeCandles([]).length === 0);

const pts = Array.from({ length: 96 }, (_, i) => ({
  t: 1700000000 + i * 900,
  price: 100 + Math.sin(i / 5) * 5 + i * 0.05,
}));
const derived = candlesFromPoints(pts, 48);
check('candlesFromPoints bucket 2 titik -> 48 candle', derived.length === 48);
check('candlesFromPoints OHLC dari bucket',
  derived[0].open === pts[0].price && derived[0].close === pts[1].price &&
  derived[0].high === Math.max(pts[0].price, pts[1].price));
check('candlesFromPoints data kurang -> kosong',
  candlesFromPoints([{ t: 1, price: 5 }]).length === 0 && candlesFromPoints(null).length === 0);
check('candlesFromPoints buang harga invalid',
  candlesFromPoints([{ t: 1, price: NaN }, { t: 2, price: 5 }, { t: 3, price: 6 }]).length >= 1);

const manyCandles = Array.from({ length: 200 }, (_, i) => ({
  t: 1700000000000 + i * 3600000, open: i + 1, high: i + 2, low: i, close: i + 1.5,
}));
const down = downsampleCandles(manyCandles, 90);
check('downsampleCandles maks 90', down.length <= 90 && down.length >= 60);
check('downsampleCandles OHLC gabungan benar',
  down[0].open === 1 && down[down.length - 1].close === 200.5);

const ma = movingAverage([1, 2, 3, 4, 5], 3);
check('movingAverage periode 3', ma[0] === null && ma[1] === null && ma[2] === 2 && ma[4] === 4);
check('pickMaPeriods sesuai jumlah',
  pickMaPeriods(48).join() === '7,20' && pickMaPeriods(15).join() === '7' && pickMaPeriods(5).length === 0);

const volCandles = [0, 1, 2].map((i) => ({
  t: 1700000000000 + i * 3600000, open: 1, high: 1, low: 1, close: 1,
}));
const aligned = alignVolumes(volCandles, [
  { t: 1700000000, volume: 10 },
  { t: 1700003600 + 60, volume: 5 },
  { t: 1700007200 - 60, volume: 7 },
  { t: 1700007200, volume: 3 },
]);
check('alignVolumes bucket terdekat dijumlah', aligned.join() === '10,5,10');
check('alignVolumes absen -> nol', alignVolumes(volCandles, null).join() === '0,0,0');
check('alignVolumes tanpa waktu proporsional',
  alignVolumes(volCandles, [{ t: 'x', volume: 4 }, { t: 'y', volume: 6 }]).reduce((a, b) => a + b, 0) === 10);

check('crosshairIndex tengah', crosshairIndex(150, 0, 300, 31) === 15);
check('crosshairIndex clamp kiri/kanan',
  crosshairIndex(-50, 0, 300, 31) === 0 && crosshairIndex(999, 0, 300, 31) === 30);
check('crosshairIndex satu candle', crosshairIndex(10, 0, 300, 1) === 0);

const domain = priceDomain([10, 20], 4);
check('priceDomain padding + ticks', !!domain && domain.min < 10 && domain.max > 20 && domain.ticks.length === 4);
check('priceDomain rata tidak NaN', (() => { const d = priceDomain([5, 5]); return !!d && d.max > d.min; })());
check('fmtPriceAdaptive besar', fmtPriceAdaptive(97412.5) === '$97,412.50');
check('fmtPriceAdaptive kecil tidak nol', fmtPriceAdaptive(0.0000123) === '$0.00001230');
check('fmtPriceAdaptive USDT', fmtPriceAdaptive(1) === '$1.00');
check('fmtVolume ringkas', fmtVolume(1500000) === '1,5 jt' && fmtVolume(0) === '—');
check('candleChangePercent', candleChangePercent({ t: 0, open: 100, high: 110, low: 90, close: 110 }) === 10);

// --- Signing Guard lokal ---
const addrWord = (a: string) => a.replace('0x', '').padStart(64, '0');
const uintWord = (v: bigint) => v.toString(16).padStart(64, '0');
const SPENDER = '0x1111111111111111111111111111111111111111';
const MAX_UINT = (1n << 256n) - 1n;

check('decodeSelector approve', decodeSelector('0x095ea7b3' + '00'.repeat(64))?.name === 'approve');
check('decodeSelector tak dikenal', decodeSelector('0xdeadbeef' + '00'.repeat(32))?.name === null);
check('decodeSelector bukan data', decodeSelector('0x') === null && decodeSelector(null) === null);
check('calldataAddress spender', calldataAddress('0x095ea7b3' + addrWord(SPENDER) + uintWord(5n), 0) === SPENDER);
check('isUnlimitedAmount max uint256', isUnlimitedAmount(MAX_UINT));
check('isUnlimitedAmount permit2 max', isUnlimitedAmount((1n << 160n) - 1n));
check('isUnlimitedAmount jumlah normal bukan', !isUnlimitedAmount(1000000n));

const unlimitedApprove = analyzeCalldata({
  to: '0xdAC17F958D2ee523a2206206994597C13D831ec7',
  data: '0x095ea7b3' + addrWord(SPENDER) + uintWord(MAX_UINT),
});
check('guard unlimited approve risiko tinggi + ack',
  unlimitedApprove.risk === 'high' && unlimitedApprove.requiresAck &&
  unlimitedApprove.findings.some((f) => f.code === 'unlimited_approve'));
check('guard unlimited approve summary spender+jumlah',
  unlimitedApprove.summary.spender === SPENDER &&
  (unlimitedApprove.summary.amount_display ?? '').includes('TIDAK TERBATAS'));
check('guard ack belum dicentang tidak puas',
  !guardAcksSatisfied(unlimitedApprove, {}));
check('guard ack dicentang puas',
  guardAcksSatisfied(unlimitedApprove,
    Object.fromEntries(unlimitedApprove.ackTexts.map((t) => [t, true]))));

const exactApprove = analyzeCalldata({
  to: '0xdAC17F958D2ee523a2206206994597C13D831ec7',
  data: '0x095ea7b3' + addrWord(SPENDER) + uintWord(5000000n),
});
check('guard approve persis sedang tanpa ack',
  exactApprove.risk === 'medium' && !exactApprove.requiresAck);

const setAll = analyzeCalldata({
  to: '0x2222222222222222222222222222222222222222',
  data: '0xa22cb465' + addrWord(SPENDER) + uintWord(1n),
});
check('guard setApprovalForAll true risiko tinggi',
  setAll.risk === 'high' && setAll.findings.some((f) => f.code === 'set_approval_for_all'));
const setAllRevoke = analyzeCalldata({
  to: '0x2222222222222222222222222222222222222222',
  data: '0xa22cb465' + addrWord(SPENDER) + uintWord(0n),
});
check('guard setApprovalForAll false aman', setAllRevoke.risk === 'low');

const transferFrom = analyzeCalldata({
  to: '0xdAC17F958D2ee523a2206206994597C13D831ec7',
  data: '0x23b872dd' + addrWord('0x3333333333333333333333333333333333333333') +
    addrWord(SPENDER) + uintWord(100n),
  userAddress: '0x4444444444444444444444444444444444444444',
});
check('guard transferFrom orang lain risiko tinggi', transferFrom.risk === 'high');

const multicall = analyzeCalldata({
  to: SPENDER, data: '0xac9650d8' + '00'.repeat(64),
});
check('guard multicall risiko tinggi',
  multicall.risk === 'high' && multicall.findings.some((f) => f.code === 'multicall'));

const plainTransfer = analyzeCalldata({ to: SPENDER, data: '0x', valueWei: '1000000000000000000', nativeSymbol: 'ETH' });
check('guard transfer native biasa risiko rendah',
  plainTransfer.risk === 'low' && plainTransfer.summary.native_value_display === '1 ETH');

const unknownFn = analyzeCalldata({ to: SPENDER, data: '0xdeadbeef' + '00'.repeat(32) });
check('guard fungsi tak dikenal sedang', unknownFn.risk === 'medium');
const unknownFnValue = analyzeCalldata({
  to: SPENDER, data: '0xdeadbeef' + '00'.repeat(32),
  valueWei: '500000000000000000', nativeSymbol: 'ETH',
});
check('guard fungsi tak dikenal + nilai tinggi', unknownFnValue.risk === 'high');

const blind = analyzePersonalSign('0x' + 'ab'.repeat(32));
check('guard personal_sign hex buram blind signing',
  blind.risk === 'high' && blind.findings.some((f) => f.code === 'blind_signing'));
const readable = analyzePersonalSign('Login ke contoh.com\nNonce: 12345');
check('guard personal_sign teks terbaca rendah', readable.risk === 'low');
const permitText = analyzePersonalSign('Permit spender to use your tokens');
check('guard personal_sign permit tinggi', permitText.risk === 'high');

const permitTyped = analyzeTypedData(JSON.stringify({
  primaryType: 'Permit',
  domain: { name: 'USD Coin', verifyingContract: '0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48' },
  message: { owner: SPENDER, spender: '0x5555555555555555555555555555555555555555', value: MAX_UINT.toString() },
}));
check('guard typed permit unlimited tinggi + ack',
  permitTyped.risk === 'high' && permitTyped.requiresAck &&
  permitTyped.findings.some((f) => f.code === 'unlimited_permit'));
const permit2Typed = analyzeTypedData({
  primaryType: 'PermitSingle',
  domain: { name: 'Permit2', verifyingContract: '0x000000000022D473030F116dDEE9F6B43aC78BA3' },
  message: { details: { token: SPENDER, amount: '1000' }, spender: '0x5555555555555555555555555555555555555555' },
});
check('guard typed Permit2 terdeteksi',
  permit2Typed.findings.some((f) => f.code === 'permit2_typed'));
check('guard typed rusak blind signing', analyzeTypedData('{rusak').risk === 'high');

// Guard backend: normalisasi + blocked + merge
const backendBlocked = normalizeBackendGuard({
  guard: {
    risk: 'critical', blocked: true, block_reason: 'Pola drain terdeteksi.',
    findings: [{ code: 'drain', severity: 'critical', title: 'Drain', detail: 'x' }],
    summary: { function_name: 'approve', spender: SPENDER },
    simulation: { ok: false, revert_reason: 'insufficient allowance' },
  },
});
check('guard backend blocked terbaca',
  backendBlocked?.blocked === true && backendBlocked.blockReason.includes('drain') &&
  backendBlocked.simulation?.ok === false);
check('guard backend absen null', normalizeBackendGuard({ points: [] }) === null);
const merged = mergeGuard(backendBlocked, exactApprove);
check('merge guard blocked backend menang + temuan lokal unik ikut',
  merged.blocked && merged.source === 'backend+local' &&
  merged.findings.some((f) => f.code === 'approve_exact'));
const mergedNoBackend = mergeGuard(null, unlimitedApprove);
check('merge tanpa backend = lokal', mergedNoBackend.source === 'local' && mergedNoBackend.risk === 'high');

// --- Dust/spam ---
check('dust backend is_dust dihormati',
  isDustTx({ direction: 'out', amount: '5 USDT', is_dust: true }));
check('dust spam_label dihormati',
  isDustTx({ direction: 'in', amount: '5 USDT', spam_label: 'Spam' }));
check('dust fallback USDT sangat kecil masuk',
  isDustTx({ direction: 'masuk', amount: '0.0001 USDT' }));
check('dust fallback BTC kecil masuk',
  isDustTx({ direction: 'receive', amount: '0.000001 BTC' }));
check('bukan dust jumlah normal masuk',
  !isDustTx({ direction: 'masuk', amount: '25 USDT' }));
check('bukan dust kiriman keluar kecil',
  !isDustTx({ direction: 'keluar', amount: '0.0001 USDT' }));
check('bukan dust pengirim dikenal',
  !isDustTx({ direction: 'masuk', amount: '0.0001 USDT', sender_known: true }));
check('dust dari nilai USD kecil',
  isDustTx({ direction: 'in', amount: '1000 SHIB', usd_value: 0.01 }));
check('parseAmountNumber format ribuan', parseAmountNumber('1,234.5 USDT') === 1234.5);
check('dustLabel default jelas', dustLabel({}).includes('jangan salin alamat pengirimnya'));
check('dustLabel backend dipakai', dustLabel({ spam_label: 'Dust dari TronGrid' }) === 'Dust dari TronGrid');

// --- Aktivitas tidak biasa ---
check('unusual boolean', normalizeUnusualActivity(true).active);
check('unusual string pesan', normalizeUnusualActivity('Saldo keluar besar').message.includes('Saldo'));
check('unusual objek', normalizeUnusualActivity({ active: true, message: 'Aneh' }).message === 'Aneh');
check('unusual absen tidak aktif',
  !normalizeUnusualActivity(null).active && !extractUnusualActivity({}).active);
check('unusual extract dari respons',
  extractUnusualActivity({ unusual_activity: { detected: true, detail: 'Keluar 2 ETH' } }).active);


console.log(`\n${passed} test modul murni v1.1.1 hijau`);
