// node test/names.mjs
import assert from 'node:assert/strict';
import { parseLinks, sameKey } from '../ui/names.js';
const same = (...names) => assert.equal(new Set(names.map(sameKey)).size, 1, names.join(' = '));
const differ = (a, b) => assert.notEqual(sameKey(a), sameKey(b), `${a} ≠ ${b}`);
same('Rai 1', 'RAI 1 HD', 'Rai 1 Ⓖ', 'Rai 1 (1080p) [Geo-blocked]', 'Rai 1 FHD');
same('Télé Sud', 'Tele Sud [Not 24/7]');
differ('Rai 1', 'Rai 2');
differ('Canale 5', 'Canale 5 +1');
differ('HGTV (Italy)', 'HGTV (US)');
differ('Первый канал', 'Россия 1');
differ('★', '●');

assert.deepEqual(parseLinks('Pluto | https://x/a.m3u\n\nRoku USA (263 canali)\nhttps://x/b.m3u\n| **Rai** | `https://x/c.m3u` |\nhttps://x/d.m3u'), [
  { url: 'https://x/a.m3u', name: 'Pluto' }, { url: 'https://x/b.m3u', name: 'Roku USA' }, { url: 'https://x/c.m3u', name: 'Rai' }, { url: 'https://x/d.m3u', name: '' }]);
assert.deepEqual(parseLinks('nessun link'), []);
console.log('ok');
