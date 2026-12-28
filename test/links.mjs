// node test/links.mjs
import assert from 'node:assert/strict';
import { isShort, videoLink } from '../ui/links.js';
const url = t => videoLink(t)?.url;
for (const t of ['https://www.youtube.com/watch?v=M7lc1UVf-VE&list=x', 'https://youtu.be/M7lc1UVf-VE?si=abc', 'https://m.youtube.com/shorts/M7lc1UVf-VE', 'https://www.youtube.com/live/M7lc1UVf-VE'])
  assert.equal(url(t), 'https://www.youtube.com/watch?v=M7lc1UVf-VE', t);
assert.equal(videoLink('https://youtu.be/M7lc1UVf-VE?t=1m30s').start, 90);
assert.equal(url('https://youtu.be/M7lc1UVf-VE?t=90'), 'https://www.youtube.com/watch?v=M7lc1UVf-VE&t=90');
assert.equal(url('https://www.twitch.tv/Monstercat?x=1'), 'https://www.twitch.tv/Monstercat');
assert.equal(url('https://www.twitch.tv/videos/123456789?t=1h2m3s'), 'https://www.twitch.tv/videos/123456789?t=3723');
assert.equal(url('https://www.tiktok.com/@scout2015/video/6718335390845095173?lang=it'), 'https://www.tiktok.com/@scout2015/video/6718335390845095173');
// Il link salvato deve restare riconoscibile.
for (const t of ['https://youtu.be/M7lc1UVf-VE?t=90', 'https://www.twitch.tv/videos/123456789?t=5s', 'https://www.tiktok.com/player/v1/6718335390845095173']) assert.equal(url(url(t)), url(t));
for (const t of ['ciao', 'javascript:alert(1)', 'https://youtube.com.evil.it/watch?v=M7lc1UVf-VE', 'https://www.youtube.com/@canale', 'https://www.youtube.com/watch?v="><script>', 'https://www.twitch.tv/x/clip/y', 'https://x.it/a.m3u8']) assert.equal(videoLink(t), null, t);
assert.ok(isShort('https://vm.tiktok.com/ZMabc123/') && isShort('https://www.tiktok.com/t/ZT8abc/') && !isShort('https://vm.tiktok.com.evil.it/x'));
console.log('ok');
