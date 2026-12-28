// Test logika frasa (dijalankan via `npm test`, dikompilasi tsc ke folder
// sementara lalu dijalankan node). Tanpa framework: assert sederhana.
import {
  BIP39_WORDS,
  correctPrefixLength,
  isKnownWord,
  isOrderCorrect,
  shuffledIndices,
  splitPhrase,
  suggestWords,
} from './mnemonic.js';

let passed = 0;
function check(name: string, cond: boolean) {
  if (!cond) throw new Error(`GAGAL: ${name}`);
  passed++;
  console.log(`ok - ${name}`);
}

// Wordlist utuh 2048 kata
check('wordlist 2048 kata', BIP39_WORDS.length === 2048);
check('kata pertama abandon, terakhir zoo',
  BIP39_WORDS[0] === 'abandon' && BIP39_WORDS[2047] === 'zoo');

// Saran kata dari huruf awal
check('saran "aban" -> abandon', suggestWords('aban')[0] === 'abandon');
check('saran kosong tanpa prefix', suggestWords('').length === 0);
check('saran dibatasi limit', suggestWords('a', 6).length === 6);
check('semua saran diawali prefix',
  suggestWords('ze').every((w) => w.startsWith('ze')) && suggestWords('ze').includes('zero'));
check('prefix huruf besar tetap jalan', suggestWords('ABA')[0] === 'abandon');

// Validasi kata dikenal
check('abandon dikenal', isKnownWord('abandon'));
check('kata ngawur tidak dikenal', !isKnownWord('bionicx'));
check('spasi/kapital dinormalisasi', isKnownWord('  Zoo '));

// Pecah tempelan
check('paste frasa utuh terpecah',
  splitPhrase('abandon ability able about').join(' ') === 'abandon ability able about');
check('paste bernomor + baris baru terpecah bersih',
  splitPhrase('1. abandon\n2) ability\n3. able').join(' ') === 'abandon ability able');
check('paste kapital jadi kecil', splitPhrase('Abandon ABILITY')[1] === 'ability');

// Acakan chip
const idx = shuffledIndices(12, () => 0.42);
check('acakan berisi semua indeks sekali',
  [...idx].sort((a, b) => a - b).join(',') === '0,1,2,3,4,5,6,7,8,9,10,11');
check('acakan tidak sama urutan asli', idx.some((v, i) => v !== i));

// Cek urutan pilihan
const target = ['abandon', 'ability', 'able', 'about'];
check('urutan benar diterima', isOrderCorrect([...target], target));
check('urutan salah ditolak',
  !isOrderCorrect(['ability', 'abandon', 'able', 'about'], target));
check('belum lengkap ditolak', !isOrderCorrect(['abandon', 'ability'], target));
check('prefix benar dihitung',
  correctPrefixLength(['abandon', 'ability', 'about'], target) === 2);

console.log(`\n${passed} test frasa hijau`);
