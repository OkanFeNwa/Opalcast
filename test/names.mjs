// node test/names.mjs
import assert from 'node:assert/strict';
import { sameKey } from '../ui/names.js';
const same = (...names) => assert.equal(new Set(names.map(sameKey)).size, 1, names.join(' = '));
const differ = (a, b) => assert.notEqual(sameKey(a), sameKey(b), `${a} ≠ ${b}`);
same('Rai 1', 'RAI 1 HD', 'Rai 1 Ⓖ', 'Rai 1 (1080p) [Geo-blocked]', 'Rai 1 FHD');
same('Télé Sud', 'Tele Sud [Not 24/7]');
differ('Rai 1', 'Rai 2');
differ('Canale 5', 'Canale 5 +1');
differ('HGTV (Italy)', 'HGTV (US)');
differ('Первый канал', 'Россия 1');
differ('★', '●');
console.log('ok');
