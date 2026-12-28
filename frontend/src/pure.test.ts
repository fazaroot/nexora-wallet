// Test modul murni v1.1.0: QR pembayaran, URI WalletConnect, grafik,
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

console.log(`\n${passed} test modul murni v1.1.0 hijau`);
