import { $, boot, h, icon, invoke, label, logo, prefs, save, toast } from './core.js';
import { hour, loadGuide, onAir, programs } from './guide.js';
import { isFile, isShort, videoLink } from './links.js';
import { sameKey } from './names.js';
import { apply, close, ended, goLive, length, live, open, player, seek } from './player.js';
import { countryName, fame, languageName, listPlace, placesOf } from './places.js';
import { rec, record } from './record.js';
import { room, share, toggle } from './room.js';
import { checkUpdate, applySettings, lists, openSettings, setLists } from './settings.js';

const win = window.__TAURI__.window.getCurrentWindow();
const video = $('video'), menu = $('menu'), screen = $('screen');
const NAMES = { Animation: 'Animazione', Auto: 'Motori', Classic: 'Classici', Comedy: 'Commedia', Cooking: 'Cucina', Culture: 'Cultura', Documentary: 'Documentari', Education: 'Istruzione', Entertainment: 'Intrattenimento', Family: 'Famiglia', General: 'Generalisti', Interactive: 'Interattivi', Kids: 'Bambini', Legislative: 'Parlamento', Lifestyle: 'Stile di vita', Movies: 'Film', Music: 'Musica', News: 'Notizie', Outdoor: "Aria aperta", Public: 'Servizio pubblico', Religious: 'Religione', Science: 'Scienza', Series: 'Serie', Shop: 'Shopping', Sports: 'Sport', Travel: 'Viaggi', Weather: 'Meteo', Undefined: 'Altri' };

/** Un canale per nome: gli altri con lo stesso nome sono le sue fonti. */
let channels = [], sources = new Map(), byUrl = new Map(), groups = new Map(), tab = 'all';
const opened = new Set();
/** L'ultimo file scelto su questo computer. */
let mine = null;
room.find = url => byUrl.get(url) ?? (url === mine?.url ? mine : undefined);

const LINK = 'Video da link';
const keyOf = ch => ch.groups?.[0] === LINK || isFile(ch.url) ? ch.url : sameKey(ch.name);
/** Canale delle liste dell'altra persona: vale solo finché dura la stanza e non si salva. */
const isBorrowed = ch => !!ch?.peer && !videoLink(ch.url);
const isCurrent = ch => !!player.channel && keyOf(ch) === keyOf(player.channel);
/** La fonte scelta dall'utente, altrimenti quella richiesta. */
function pick(ch) {
  const all = sources.get(keyOf(ch)) ?? [];
  const want = all.find(c => c.url === prefs.sources[keyOf(ch)]) ?? byUrl.get(ch.url) ?? ch;
  return prefs.dead[want.url] ? all.find(c => !prefs.dead[c.url]) ?? want : want;
}
/** Vero se nessuna fonte del canale è raggiungibile. */
const isDead = ch => !!sources.get(keyOf(ch))?.every(c => prefs.dead[c.url]);
const DEAD = 'Non raggiungibili';

// ---- Guida TV ----
const air = ch => onAir([ch, ...sources.get(keyOf(ch)) ?? []]);
const airing = ({ now, next }) => [now && `In onda: ${now.title} (${hour(now.start)}–${hour(now.stop)})`, next && `Dopo: ${next.title} (${hour(next.start)})`].filter(Boolean).join('\n');
/** Aggiorna i programmi nelle righe già disegnate e nella barra. */
function showAir() {
  for (const el of menu.querySelectorAll('.ch')) airRow(el);
  if (player.channel) nowInfo();
}
function airRow(el) {
  const it = air(el.channel), text = airing(it), { name, hint } = label(el.channel);
  el.querySelector('small').textContent = it.now?.title ?? '';
  el.title = [name, hint, text].filter(Boolean).join('\n');
}
const guide = load => loadGuide(load).then(showAir, () => {});
let asking;
const guideSoon = () => { clearTimeout(asking); asking = setTimeout(() => guide(true), 1500); };
setInterval(showAir, 60e3);
setInterval(() => guide(true), 30 * 60e3);
lists.onguide = async () => { await loadGuide(true, true); showAir(); return channels.filter(c => air(c).now).length; };
$('guide').onbeforetoggle = e => e.newState === 'open' && $('guide').replaceChildren(h('h2', {}, `Programmi di ${label(player.channel).name}`), ...programs([player.channel, ...sources.get(keyOf(player.channel)) ?? []]).map(s => h('div', { className: s.start <= Date.now() ? 'show on' : 'show' }, h('time', {}, hour(s.start)), h('span', {}, s.title))));

// ---- Menù ----
/** Vero mentre il menù si ridisegna da solo: le righe non rifanno l'entrata. */
let calm = false;
/** I popolari, se il canale è stato scelto lì: Pag↑ e Pag↓ restano tra loro. */
let lane = null;
function row(ch, i, from) {
  const { name, tag } = label(ch);
  const on = isCurrent(ch);
  const el = h('button', { className: 'ch' + (calm ? ' calm' : '') + (on ? ' on' : '') + (isFavorite(ch) ? ' fav' : '') + (isDead(ch) ? ' dead' : ''), onclick: () => { lane = from; choose(ch); } }, logo(ch), h('span', {}, name, h('small')), tag && h('em', {}, tag), on && eq(),
    // Da tastiera la stessa azione è nel menù contestuale.
    h('i', { className: 'star', ariaHidden: 'true', title: 'Preferito', onclick: e => { e.stopPropagation(); favorite(ch); } }, icon('star')));
  el.channel = ch;
  el.style.setProperty('--i', Math.min(i, 14));
  el.dataset.key = keyOf(ch);
  airRow(el);
  return el;
}
const eq = () => h('div', { className: 'eq' }, h('i'), h('i'), h('i'));

/** Aggiunge le righe a blocchi, man mano che si scorre: una categoria può avere migliaia di canali. */
function fill(box, items, top = false) {
  let done = 0;
  const end = h('div', { style: 'height:1px' });
  box.append(end);
  const more = () => {
    end.before(...items.slice(done, done += 100).map((c, i) => row(c, i, top ? items : null)));
    if (done >= items.length) { seen.disconnect(); end.remove(); }
  };
  const seen = new IntersectionObserver(e => e[0].isIntersecting && more(), { root: menu, rootMargin: '600px' });
  more();
  if (end.isConnected) seen.observe(end);
}

function draw() {
  for (const b of $('tabs').children) { b.classList.toggle('on', b.dataset.tab === tab); b.ariaPressed = b.dataset.tab === tab; }
  const q = $('q').value.trim().toLowerCase();
  $('by').hidden = !!q || tab !== 'all' || !channels.length;
  for (const b of $('by').children) { b.classList.toggle('on', b.dataset.by === prefs.by); b.ariaPressed = b.dataset.by === prefs.by; }
  menu.replaceChildren();
  if (q || tab !== 'all') {
    const found = shown();
    if (found.length) fill(menu, found);
    else menu.append(h('p', { className: 'note' }, q ? 'Nessun canale trovato.' : tab === 'favorites' ? 'Premi la stella durante la visione per aggiungere un preferito.' : 'Qui trovi gli ultimi canali visti.'));
    return;
  }
  for (const [name, items] of groups) section(menu, name, items, prefs.by !== 'category');
}

/** Una voce che si apre. Un paese o una lingua con molti canali si divide a sua volta in categorie. */
function section(parent, name, items, deep, path = prefs.by) {
  const key = `${path}/${name}`, inner = deep && name !== DEAD && name !== TOP && items.length > MANY ? split(items, 'category') : null;
  const box = h('div', { className: inner?.size > 1 ? 'inner' : '' });
  const open = () => {
    if (name === DEAD) box.append(h('button', { className: 'chip back', onclick: () => { prefs.dead = {}; save(); regroup(); } }, 'Rimetti tutti nelle categorie'));
    if (inner?.size > 1) for (const [sub, some] of inner) section(box, sub, some, false, key);
    else fill(box, items, name === TOP);
  };
  const head = h('button', { className: 'group', ariaExpanded: opened.has(key), onclick: () => {
    const show = !opened.has(key);
    show ? opened.add(key) : opened.delete(key);
    head.ariaExpanded = show;
    box.replaceChildren();
    if (show) open();
  } }, icon('up'), name, h('small', {}, items.length.toLocaleString('it')));
  parent.append(head, box);
  if (opened.has(key)) open();
}

/** Canali cercati, preferiti o recenti. */
function shown() {
  const q = $('q').value.trim().toLowerCase();
  return (tab === 'all' ? channels : prefs[tab]).filter(c => c.name.toLowerCase().includes(q));
}
/** Canali visibili nell'ordine del menù, per Pag↑ e Pag↓. */
function flat() {
  if ($('q').value.trim() || tab !== 'all') return shown();
  return [...groups].filter(([name]) => name !== TOP).flatMap(([name, items]) => prefs.by === 'category' || name === DEAD || items.length <= MANY ? items : [...split(items, 'category')].filter(([sub]) => sub !== TOP).flatMap(([, some]) => some));
}

const TOP = 'Più popolari', MANY = 60;
const KEYS = {
  category: c => c.groups.map(g => NAMES[g] ?? g),
  country: c => c.countries.map(countryName),
  language: c => c.languages.map(languageName),
};
/** Divide i canali per categoria, paese o lingua. In cima i più conosciuti, che restano anche al loro posto. */
function split(items, by) {
  const all = new Map(), add = (name, c) => all.get(name)?.push(c) ?? all.set(name, [c]);
  for (const c of items) { const names = new Set(KEYS[by](c)); for (const name of names.size ? names : ['Altri']) add(name, c); }
  const sorted = [...all].sort(([a], [b]) => (a === 'Altri') - (b === 'Altri') || a.localeCompare(b, 'it'));
  const top = items.filter(c => c.fame >= 0).sort((a, b) => a.fame - b.fame);
  return new Map(top.length && sorted.length > 1 ? [[TOP, top], ...sorted] : sorted);
}

let stale = false;
/** Distribuisce i canali nelle categorie. */
function regroup() {
  stale = false;
  const dead = channels.filter(isDead);
  groups = split(channels.filter(c => !isDead(c)), prefs.by);
  if (groups.size === 1) opened.add(`${prefs.by}/${[...groups.keys()][0]}`);
  if (dead.length) groups.set(DEAD, dead);
  const top = menu.scrollTop;
  calm = true;
  draw();
  calm = false;
  menu.scrollTop = top;
}

async function reload() {
  const listed = await invoke('channels');
  byUrl = new Map(listed.map(c => [c.url, c]));
  sources = Map.groupBy(listed, keyOf);
  const places = new Map(lists.all.map(l => [l.id, listPlace(l)]));
  const where = all => { const found = all.map(c => placesOf(c, places)); return { countries: [...new Set(found.flatMap(f => f.countries))], languages: [...new Set(found.flatMap(f => f.languages))] }; };
  channels = [...sources.values()].map(all => ({ ...pick(all[0]), groups: [...new Set(all.flatMap(c => c.groups))], ...where(all), fame: fame(all[0]) }));
  // I link cambiano a ogni aggiornamento: si dimentica chi non c'è più.
  for (const url in prefs.dead) if (!byUrl.has(url)) delete prefs.dead[url];
  regroup();
  const on = lists.all.filter(l => l.enabled).length;
  $('summary').replaceChildren(`${channels.length.toLocaleString('it')} canali`, h('br'), h('small', {}, on === 1 ? '1 lista attiva' : `${on} liste attive`));
  // Il messaggio iniziale cambia solo tra nessun canale e qualcuno.
  const start = `${channels.length > 0} ${lists.all.length > 0}`;
  if (player.channel) sourceButton();
  else if (screen.dataset.state !== 'empty' || $('cover').dataset.start !== start) { $('cover').dataset.start = start; cover('empty'); }
  guideSoon();
}
lists.onchange = () => reload().catch(toast);
$('tabs').onclick = e => { if (e.target.dataset.tab) { tab = e.target.dataset.tab; draw(); } };
$('by').onclick = e => { const by = e.target.dataset.by; if (!by || by === prefs.by) return; prefs.by = by; save(); regroup(); menu.scrollTop = 0; };
let typing;
$('q').oninput = () => { clearTimeout(typing); typing = setTimeout(draw, 120); };

// ---- Riproduzione ----
function choose(ch) {
  if (isCurrent(ch)) { if (screen.dataset.state === 'error') retry(); return; }
  start(pick(ch));
}
const start = ch => {
  if (isFile(ch.url) && room.active && !room.files) return toast('Per vedere insieme un file, chi ospita deve aggiornare Opalcast');
  tried.clear(); share({ channel: ch }) || open(ch);
};
const retry = () => { tried.clear(); open(player.channel); };

// ---- Link di YouTube, Twitch e TikTok ----
/** Il canale che corrisponde a un link, con il titolo del video. */
async function fromLink(text) {
  let link = videoLink(text), name = link?.site === 'twitch' ? link.video ? 'Video di Twitch' : link.id : '';
  if (!link && !isShort(text)) throw 'Link non riconosciuto: usa un video di YouTube o TikTok, oppure un canale o un video di Twitch';
  if (!name) {
    const [full, title] = await invoke('video_info', { url: link?.url ?? text.trim() });
    link ??= videoLink(full);
    if (!link) throw 'Questo link di TikTok non porta a un video';
    name = title.trim() || `Video di ${link.site === 'youtube' ? 'YouTube' : 'TikTok'}`;
  }
  return { name, url: link.url, logo: '', groups: [LINK] };
}
const openLink = async text => start(await fromLink(text));

// ---- File del computer ----
function openFile(ch) {
  if (!ch) return;
  mine = ch;
  $('link').hidePopover();
  start(ch);
}
$('open-file').onclick = () => invoke('open_file').then(openFile, toast);
// Trascinato nella finestra: lo prepara il programma, qui il percorso non arriva.
window.__TAURI__.event.listen('file', ({ payload: { Ok: ch, Err: error } }) => error ? toast(error) : openFile(ch));

// ---- Coda dei video ----
function drawQueue() {
  const all = prefs.queue;
  $('link-toggle').querySelector('span').textContent = all.length ? `Apri video · ${all.length} in coda` : 'Apri video';
  $('queue').replaceChildren(...all.length ? [h('h2', {}, 'In coda'), ...all.map(ch => h('div', { className: 'item' },
    h('button', { type: 'button', title: ch.name, onclick: () => { playNext(ch); $('link').hidePopover(); } }, ch.name),
    h('button', { type: 'button', className: 'icon', ariaLabel: `Togli ${ch.name} dalla coda`, title: 'Togli dalla coda', onclick: () => unqueue(ch) }, icon('x'))))] : []);
}
function unqueue(ch) { prefs.queue = prefs.queue.filter(c => c !== ch); save(); drawQueue(); }
function playNext(ch = prefs.queue[0]) { if (ch) { unqueue(ch); start(ch); } }
async function enqueue(text) {
  const ch = await fromLink(text);
  if (!player.channel || ended()) return start(ch);
  if (prefs.queue.some(c => c.url === ch.url)) return toast('Questo video è già in coda');
  prefs.queue = [...prefs.queue, ch].slice(-100);
  save(); drawQueue();
  toast(`In coda: ${ch.name}`);
}
/** In stanza ognuno ha la sua coda: va avanti prima quella di chi ospita, le altre solo se il video resta finito. */
function advance() {
  const { channel } = player;
  setTimeout(() => { if (player.channel === channel && (ended() || screen.dataset.state === 'error')) playNext(); }, room.active && !room.host ? 3000 + Math.random() * 3000 : 0);
}
player.onended = advance;
drawQueue();
$('link-queue').onclick = async () => { try { await enqueue($('link-url').value); $('link-url').value = ''; } catch (e) { toast(e); } };
$('browse').onclick = e => { const { site } = e.target.dataset; if (site) { $('link').hidePopover(); invoke('browse', { site }).catch(toast); } };
window.__TAURI__.event.listen('browse', ({ payload: { url, queue } }) => {
  // Il link arriva dalla pagina di un sito: vale solo se è davvero un video.
  if (!videoLink(url)) return toast('Questo link non porta a un video');
  if (queue) return enqueue(url).catch(toast);
  invoke('browse_hide');
  openLink(url).catch(toast);
});
$('link').onsubmit = async e => {
  e.preventDefault();
  const go = $('link').querySelector('.btn');
  go.disabled = true;
  try { await openLink($('link-url').value); $('link').hidePopover(); $('link-url').value = ''; } catch (e) { toast(e); }
  go.disabled = false;
};
$('link').ontoggle = e => { if (e.newState === 'open') $('link-url').focus(); };
// Un link incollato fuori dai campi si apre subito.
addEventListener('paste', e => {
  const text = e.clipboardData.getData('text');
  if (!e.target.closest?.('input') && !$('settings').open && (videoLink(text) || isShort(text))) openLink(text).catch(toast);
});
room.onend = async () => {
  if (!isBorrowed(player.channel)) return;
  await mini(false);
  if (document.body.classList.contains('full')) await full(false);
  fillWindow(false);
  close();
  cover('empty');
  draw();
};
player.onuser = playing => { if (!share({ playing })) apply(playing); };

// ---- Fonti di riserva ----
/** Fonti già provate per il canale aperto. */
const tried = new Set();
let trying = '';
const nextSource = ch => ch.peer ? undefined : (sources.get(keyOf(ch)) ?? []).filter(c => c.url !== ch.url && !tried.has(c.url)).sort((a, b) => !!prefs.dead[a.url] - !!prefs.dead[b.url])[0];
function mark(ch, dead) {
  if (!byUrl.has(ch.url) || !!prefs.dead[ch.url] === dead) return;
  if (dead) prefs.dead[ch.url] = Date.now(); else delete prefs.dead[ch.url];
  save();
  // Le categorie cambiano al prossimo canale, per non spostare il menù sotto il mouse.
  stale = true;
  for (const el of menu.querySelectorAll('.ch.on')) el.classList.toggle('dead', isDead(ch));
}
/** Aggiorna lo stato delle fonti. Vero se ne prova un'altra. */
function sourceState(state, gone) {
  const ch = player.channel;
  if (state === 'loading') {
    if (trying !== keyOf(ch)) { trying = keyOf(ch); tried.clear(); if (stale) regroup(); }
    player.wait = nextSource(ch) ? 15000 : 30000;
  } else if (state === 'on') mark(ch, false);
  // Senza rete la colpa non è del canale.
  else if (navigator.onLine) {
    if (gone) mark(ch, true);
    tried.add(ch.url);
    const other = nextSource(ch);
    // In stanza l'indirizzo andrebbe all'altra persona e può contenere credenziali: lì sceglie solo l'utente.
    if (!other || room.active) return false;
    toast(`Provo un'altra fonte: ${other.list}`);
    open(other, player.playing);
    return true;
  }
  return false;
}

// ---- Fonti e diretta ----
function sourceButton() {
  const count = sources.get(keyOf(player.channel))?.length ?? 0;
  $('source').hidden = count < 2;
  $('source').title = `Scegli la fonte (${count} disponibili)`;
}
function sourceList(box, current) {
  const all = sources.get(keyOf(current)) ?? [];
  if (all.length < 2) return [];
  return [h('h2', {}, 'Fonti del canale'), ...all.map(ch => {
    const { name, tag } = label(ch), on = ch.url === current.url;
    return h('button', { className: on ? 'on' : '', ariaCurrent: on ? 'true' : null, onclick: () => {
      box.hidePopover();
      prefs.sources[keyOf(ch)] = ch.url;
      save();
      if (ch.url !== player.channel?.url) start(ch);
    } }, h('span', {}, tag ? `${name} · ${tag}` : name), h('small', {}, `${ch.list} · ${prefs.dead[ch.url] ? 'non raggiungibile' : new URL(ch.url).hostname}`));
  })];
}
$('sources').onbeforetoggle = e => e.newState === 'open' && $('sources').replaceChildren(...sourceList($('sources'), player.channel));

// ---- Menù contestuale ----
function contextMenu(e) {
  const row = e.target.closest('.ch'), onVideo = !row && player.channel && e.target.closest('#screen') && !e.target.closest('#room');
  if (!row && !onVideo) return;
  const box = $('context'), ch = row ? pick(row.channel) : player.channel;
  const item = (text, run) => h('button', { role: 'menuitem', onclick: () => { box.hidePopover(); run(); } }, text);
  if (box.matches(':popover-open')) box.hidePopover();
  box.replaceChildren(...[
    row && !isCurrent(ch) && item('Guarda', () => choose(ch)),
    onVideo && item(player.playing ? 'Pausa' : 'Riproduci', playPause),
    onVideo && live() && item('Torna in diretta', toLive),
    !isFile(ch.url) && item(isFavorite(ch) ? 'Togli dai preferiti' : 'Aggiungi ai preferiti', () => favorite(ch)),
    onVideo && !document.body.classList.contains('full') && item(document.body.classList.contains('fill') ? 'Riduci nella finestra' : 'Riempi la finestra', () => fillWindow()),
    onVideo && item(before ? 'Finestra normale' : 'Mini player', () => mini()),
    onVideo && item(document.body.classList.contains('full') ? 'Esci da schermo intero' : 'Schermo intero', () => full()),
    rec.on ? item('Ferma la registrazione', () => record()) : !ch.peer && !videoLink(ch.url) && !isFile(ch.url) && item('Registra', () => record(ch, air(ch).now?.title)),
    canVlc(ch) && item('Apri in VLC', () => vlc(ch)),
    ...sourceList(box, ch),
  ].filter(Boolean));
  box.showPopover();
  box.style.left = `${Math.max(8, Math.min(e.clientX, innerWidth - box.offsetWidth - 8))}px`;
  box.style.top = `${Math.max(8, Math.min(e.clientY, innerHeight - box.offsetHeight - 8))}px`;
  box.querySelector('button').focus();
}

const canVlc = ch => boot.vlc && !ch.peer && !videoLink(ch.url);

const clock = s => s < 60 ? `${s} s` : [s / 3600, s / 60 % 60, s % 60].map(Math.floor).filter((n, i) => i || n).map((n, i) => i ? String(n).padStart(2, '0') : n).join(':');
setInterval(() => {
  const now = screen.dataset.state === 'on' ? live() : null;
  $('live').hidden = !now;
  if (!now) return;
  $('live').lastElementChild.textContent = `Diretta −${clock(Math.round(now.lag))}`;
  $('live').classList.toggle('now-live', !now.behind);
  $('live').title = now.behind ? 'Torna in diretta (D)' : 'Sei in diretta: qualche secondo di riserva è normale';
}, 500);
function toLive() {
  if (!live()) return;
  if (!room.active) return goLive();
  if (!player.playing) share({ playing: true });
  share({ playing: true });
}
$('live').onclick = toLive;

// ---- Posizione nel video ----
const [passed, slider, total] = $('seek').children;
const time = s => [s / 3600, s / 60 % 60, s % 60].map(Math.floor).filter((n, i) => i || n).map((n, i) => i ? String(n).padStart(2, '0') : n).join(':');
/** Vero mentre si trascina il cursore: il video non deve riportarlo indietro. */
let dragging = false;
function drawSeek() {
  const end = length(), at = dragging ? +slider.value : video.currentTime;
  $('seek').hidden = !end || screen.dataset.state !== 'on';
  if ($('seek').hidden) return;
  slider.max = end;
  if (!dragging) slider.value = at;
  slider.style.setProperty('--v', `${at / end * 100}%`);
  slider.setAttribute('aria-valuetext', time(at));
  slider.disabled = room.active && !room.host;
  slider.title = slider.disabled ? 'In stanza la posizione la decide chi ospita' : '';
  passed.textContent = time(at);
  total.textContent = time(end);
}
slider.oninput = () => { dragging = true; drawSeek(); };
slider.onchange = () => { dragging = false; seek(+slider.value); drawSeek(); slider.blur(); };
// Se il cursore torna dov'era non arriva nessun cambiamento.
slider.onpointerup = slider.onpointercancel = () => setTimeout(() => { dragging = false; });
function jump(by) {
  if (!length()) return;
  if (room.active && !room.host) return toast('In stanza la posizione la decide chi ospita');
  seek(video.currentTime + by);
  drawSeek();
}
for (const e of ['timeupdate', 'durationchange', 'seeking', 'emptied', 'playing']) video.addEventListener(e, drawSeek);
for (const e of ['waiting', 'playing', 'canplay']) video.addEventListener(e, () => player.channel && isFile(player.channel.url) && nowInfo());
// L'audio in un formato non supportato, come AC3 o DTS, si perde senza errori.
let heard = '';
video.addEventListener('timeupdate', () => {
  const url = player.channel?.url ?? '';
  if (heard === url || !isFile(url) || video.played.length === 0 || video.played.end(0) - video.played.start(0) < 3) return;
  heard = url;
  if (!video.webkitAudioDecodedByteCount) toast(`Questo video non ha audio, oppure è in un formato non supportato${canVlc(player.channel) ? ': prova in VLC' : ''}`);
});
// Arrivati in fondo, il tasto torna su Riproduci e riparte dall'inizio.
video.addEventListener('ended', () => { if (length() && (!room.active || room.host)) player.onuser(false); });

function playPause() {
  if (!player.channel) return;
  if (screen.dataset.state === 'error') return retry();
  if (!share({ playing: !player.playing })) apply(!player.playing);
}
function step(by) {
  if (by > 0 && prefs.queue.length && player.channel?.groups?.[0] === LINK) return playNext();
  const order = lane?.some(isCurrent) ? lane : flat();
  if (!order.length) return;
  let i = order.findIndex(isCurrent);
  if (i < 0 && by < 0) i = 0;
  // Salta i canali che non si raggiungono.
  for (let n = 0; n < order.length; n++) if (!isDead(order[i = (i + by + order.length) % order.length])) return choose(order[i]);
}

function cover(state, info) {
  const box = $('cover'), ch = player.channel;
  screen.dataset.state = state;
  if (state === 'on') return box.replaceChildren(...(info === 'audio' ? [h('div', { className: 'msg' }, h('h1', {}, 'Solo audio'), h('p', {}, 'Se questo canale dovrebbe avere un video, il suo formato non è supportato qui: prova in VLC.'))] : []));
  if (state === 'loading') return box.replaceChildren(h('div', { className: 'msg' }, h('div', { className: 'load' }, logo(ch)), h('p', {}, label(ch).name)));
  if (state === 'error') return box.replaceChildren(h('div', { className: 'msg' }, h('h1', {}, label(ch).name), h('p', {}, tried.size > 1 ? `Nessuna delle ${tried.size} fonti funziona. ${info}` : info),
    h('div', { className: 'row' }, h('button', { className: 'btn main', onclick: retry }, 'Riprova'), canVlc(ch) && h('button', { className: 'btn', onclick: () => vlc() }, 'Apri in VLC'), h('button', { className: 'btn', onclick: () => step(1) }, 'Canale successivo'))));
  const some = channels.length > 0;
  box.replaceChildren(h('div', { className: 'msg' }, h('img', { src: 'icona.svg', width: 92, height: 92, alt: '' }),
    h('h1', {}, some ? 'Scegli un canale' : 'Aggiungi la tua prima lista'),
    h('p', {}, some ? 'Apri una categoria nel menù o cerca un canale per nome.' : 'Incolla il link di una lista M3U oppure scegli un file dal PC.'),
    !some && h('div', { className: 'row' }, h('button', { className: 'btn main', onclick: () => openSettings('Liste') }, lists.all.length ? 'Gestisci le liste' : 'Aggiungi una lista'))));
}

function nowInfo(state = screen.dataset.state) {
  const it = air(player.channel), playing = state === 'on' && player.playing;
  $('now-info').textContent = state === 'loading' ? 'Collegamento…' : state === 'error' ? 'Non disponibile' : !playing ? room.active ? 'In pausa per tutti' : 'In pausa'
    : isFile(player.channel.url) && video.readyState < 3 ? 'Caricamento…'
    : it.now ? `${it.now.title} · fino alle ${hour(it.now.stop)}${it.next ? ` · poi ${it.next.title}` : ''}` : 'In riproduzione';
  $('now').disabled = !it.now && !it.next;
  $('now').title = airing(it);
}
player.onstate = (state, info, gone) => {
  if (sourceState(state, gone)) return;
  const ch = player.channel, { name } = label(ch);
  document.body.classList.toggle('file', isFile(ch.url));
  document.body.classList.toggle('mine', ch.url === mine?.url);
  drawSeek();
  // Un video bloccato non deve fermare la coda.
  if (state === 'error' && prefs.queue.length && ch.groups?.[0] === LINK && /non permette|non esiste/.test(info)) { toast(`${name}: non si può vedere qui, passo al prossimo`); advance(); }
  cover(state, info);
  $('now-name').textContent = name;
  nowInfo(state);
  const pic = player.playing && state !== 'error' ? 'pause' : 'play';
  if ($('play').dataset.pic !== pic) { $('play').dataset.pic = pic; $('play').replaceChildren(icon(pic, 'pop')); $('play').ariaLabel = pic === 'play' ? 'Riproduci' : 'Pausa'; }
  for (const el of menu.querySelectorAll('.ch')) {
    const on = el.dataset.key === keyOf(ch);
    if (on !== el.classList.contains('on')) { el.classList.toggle('on', on); on ? el.querySelector('.star').before(eq()) : el.querySelector('.eq')?.remove(); }
  }
  star();
  sourceButton();
  navigator.mediaSession.metadata = new MediaMetadata({ title: name, artist: 'Opalcast' });
  navigator.mediaSession.playbackState = player.playing ? 'playing' : 'paused';
  if (state === 'on' && !isBorrowed(ch) && !isFile(ch.url) && prefs.last?.url !== ch.url) {
    prefs.last = ch;
    prefs.recents = [ch, ...prefs.recents.filter(c => !isCurrent(c))].slice(0, 30);
    save();
    if (tab === 'recents') draw();
  }
  wake();
};
// I tasti multimediali devono passare dalla stanza come gli altri comandi.
for (const [a, fn] of Object.entries({ play: () => player.playing || playPause(), pause: () => player.playing && playPause(), nexttrack: () => step(1), previoustrack: () => step(-1) })) navigator.mediaSession.setActionHandler(a, fn);

const isFavorite = ch => prefs.favorites.some(c => keyOf(c) === keyOf(ch));
const star = () => { const on = !!player.channel && isFavorite(player.channel); $('star').classList.toggle('on', on); $('star').ariaPressed = on; };
function favorite(ch = player.channel) {
  if (!ch) return;
  if (isFile(ch.url)) return toast('I file del computer non si possono mettere nei preferiti');
  if (isBorrowed(ch)) return toast("Questo canale è dell'altra persona: puoi salvare solo quelli delle tue liste");
  const had = isFavorite(ch);
  prefs.favorites = had ? prefs.favorites.filter(c => keyOf(c) !== keyOf(ch)) : [...prefs.favorites, ch];
  save(); star();
  for (const el of menu.querySelectorAll('.ch')) if (el.dataset.key === keyOf(ch)) el.classList.toggle('fav', !had);
  toast(had ? 'Tolto dai preferiti' : 'Aggiunto ai preferiti');
  if (tab === 'favorites') draw();
}
function vlc(ch = player.channel) {
  if (!boot.vlc) return openSettings('Riproduzione');
  invoke('open_vlc', { channel: ch, peer: !!ch.peer }).then(() => { if (isCurrent(ch) && !room.active && player.playing && screen.dataset.state !== 'error') apply(false); }, toast);
}
function volume(v = prefs.volume, muted = prefs.muted) {
  prefs.volume = video.volume = Math.min(1, Math.max(0, v));
  prefs.muted = video.muted = muted;
  const shown = muted ? 0 : prefs.volume;
  $('volume').value = shown;
  $('volume').style.setProperty('--v', `${shown * 100}%`);
  $('volume-pct').value = `${Math.round(shown * 100)}%`;
  $('mute').replaceChildren(icon(shown ? 'sound' : 'mute'));
}
async function full(on = !document.body.classList.contains('full')) {
  if (on) await mini(false);
  await win.setFullscreen(on);
  document.body.classList.toggle('full', on);
}

/** Il video occupa tutta la finestra, senza passare allo schermo intero. */
function fillWindow(on = !document.body.classList.contains('fill')) {
  if (on && !player.channel) return;
  if (on) mini(false);
  document.body.classList.toggle('fill', on);
  $('fill').classList.toggle('active', on);
  $('fill').ariaPressed = on;
  side();
  wake();
}
function side(narrow = prefs.narrow) {
  if (narrow !== prefs.narrow) { prefs.narrow = narrow; save(); }
  document.body.classList.toggle('narrow', narrow);
  $('side').inert = narrow || document.body.classList.contains('fill');
  $('side-toggle').ariaExpanded = !narrow;
  $('side-toggle').ariaLabel = narrow ? 'Mostra il menù canali' : 'Nascondi il menù canali';
}

// ---- Mini player ----
const { LogicalSize, PhysicalPosition, PhysicalSize } = window.__TAURI__.dpi;
let before = null, moving = false;
/** Rimpicciolisce la finestra e la tiene sopra le altre; ricorda dove l'utente l'ha messa. */
async function mini(on = !before) {
  if (on === !!before || moving || (on && !player.channel)) return;
  moving = true;
  try {
    if (on) {
      if (document.body.classList.contains('full')) { await win.setFullscreen(false); document.body.classList.remove('full'); }
      fillWindow(false); toggle(false);
      const max = await win.isMaximized();
      if (max) await win.unmaximize();
      before = { max, size: await win.innerSize(), at: await win.outerPosition() };
      const screens = await window.__TAURI__.window.availableMonitors(), here = await window.__TAURI__.window.currentMonitor() ?? screens[0];
      const { position: p, size: a } = here.workArea, w = Math.round(420 * here.scaleFactor), tall = Math.round(236 * here.scaleFactor), gap = Math.round(16 * here.scaleFactor);
      const old = prefs.mini, fits = old && screens.some(({ position: s, size: z }) => old.x >= s.x - old.w / 2 && old.x + old.w / 2 <= s.x + z.width && old.y >= s.y && old.y + old.h / 2 <= s.y + z.height);
      const to = fits ? old : { x: p.x + a.width - w - gap, y: p.y + a.height - tall - gap, w, h: tall };
      document.body.classList.add('mini');
      await win.setMinSize(new LogicalSize(280, 158));
      await win.setSize(new PhysicalSize(to.w, to.h));
      await win.setPosition(new PhysicalPosition(to.x, to.y));
      await win.setAlwaysOnTop(true);
    } else {
      const { x, y } = await win.outerPosition(), { width, height } = await win.innerSize();
      prefs.mini = { x, y, w: width, h: height }; save();
      const { max, size, at } = before;
      before = null;
      document.body.classList.remove('mini');
      await win.setAlwaysOnTop(prefs.settings.onTop);
      await win.setSize(size);
      await win.setPosition(at);
      await win.setMinSize(new LogicalSize(720, 480));
      if (max) await win.maximize();
    }
  } catch (e) { toast(e); } finally { moving = false; }
  $('mini').title = `${before ? 'Torna alla finestra normale' : 'Mini player in primo piano'} (P)`;
  $('mini').ariaPressed = !!before;
  wake();
}
$('mini').onclick = () => mini();
// Nel mini player la finestra si sposta trascinando il video.
screen.addEventListener('mousedown', e => { if (before && e.button === 0 && !e.target.closest('#bar, button') && !document.querySelector(':popover-open')) e.detail === 2 ? mini(false) : win.startDragging(); });

$('fill').onclick = () => fillWindow();
$('side-toggle').onclick = () => side(!prefs.narrow);
$('play').onclick = playPause;
$('star').onclick = () => favorite();
$('vlc').onclick = () => vlc();
const recordNow = () => !rec.on && isFile(player.channel?.url ?? '') ? toast('Si registrano solo i canali delle liste') : record(player.channel, player.channel && air(player.channel).now?.title);
$('rec').onclick = recordNow;
$('full').onclick = () => full();
$('mute').onclick = () => { volume(prefs.volume || 0.5, !prefs.muted); save(); };
$('volume').oninput = e => { volume(+e.target.value, false); save(); };
video.ondblclick = $('cover').ondblclick = e => { if (e.target === e.currentTarget && !before && !moving) full(); };
const typed = $('volume-pct');
typed.onfocus = () => typed.select();
typed.onblur = () => volume();
typed.onkeydown = e => {
  if (e.key === 'Enter') {
    const n = parseInt(typed.value, 10);
    if (n >= 0) { volume(n / 100, false); save(); }
  }
  if (e.key === 'Enter' || e.key === 'Escape') { e.stopPropagation(); typed.blur(); }
};
for (const el of [$('mute'), $('volume'), typed]) el.addEventListener('wheel', e => { e.preventDefault(); volume(prefs.volume - Math.sign(e.deltaY) * 0.05, false); save(); }, { passive: false });

// ---- Comandi che spariscono durante la visione ----
let idle;
function wake() {
  document.body.classList.remove('idle');
  clearTimeout(idle);
  idle = setTimeout(() => {
    if (document.body.classList.contains('embed') && $('toasts').firstChild) return;
    if (screen.dataset.state === 'on' && !document.querySelector(':popover-open')) document.body.classList.add('idle');
  }, 2600);
}
// Gli avvisi stanno al posto dei comandi: finché ce n'è uno i lettori dei siti non si allargano.
new MutationObserver(() => document.body.classList.contains('embed') && wake()).observe($('toasts'), { childList: true });
let mouse = '';
// Quando i comandi si spostano il browser simula un movimento del mouse fermo: non deve riaprirli.
$('stage').onpointermove = e => { const at = `${e.screenX},${e.screenY}`; if (at !== mouse) { mouse = at; wake(); } };
// Sopra i lettori dei siti la pagina non vede il mouse: lo si chiede a Windows.
let cursor = '';
setInterval(async () => {
  if (!document.body.classList.contains('embed') || document.hidden) return;
  const { x, y } = await window.__TAURI__.window.cursorPosition(), p = await win.outerPosition(), z = await win.outerSize(), at = `${x},${y}`;
  if (at === cursor) return;
  cursor = at;
  if (x >= p.x && y >= p.y && x < p.x + z.width && y < p.y + z.height) wake();
}, 300);
$('stage').onpointerdown = $('sources').ontoggle = $('guide').ontoggle = $('context').ontoggle = wake;

// ---- Finestra e tastiera ----
$('w-min').onclick = () => win.minimize();
$('w-max').onclick = () => win.toggleMaximize();
let closing = 0;
$('w-close').onclick = () => {
  if (rec.on && Date.now() - closing > 4000) { closing = Date.now(); return toast('Stai registrando: premi di nuovo per fermare e chiudere'); }
  win.close();
};
addEventListener('contextmenu', e => { if (!e.target.matches('input:not([type=range])')) { e.preventDefault(); contextMenu(e); } });
addEventListener('keydown', e => {
  wake();
  if (e.ctrlKey) {
    if (before && (e.key === 'f' || e.key === ',')) mini(false);
    if (e.key === 'f') { e.preventDefault(); fillWindow(false); side(false); $('q').select(); $('q').focus(); }
    if (e.key === ',') openSettings();
    return;
  }
  if ($('settings').open || e.altKey) return;
  const popup = document.querySelector(':popover-open');
  if (popup) {
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key], all = [...popup.querySelectorAll('button')];
    if (by && all.length) { e.preventDefault(); all.at((all.indexOf(document.activeElement) + by) % all.length).focus(); }
    return;
  }
  if (e.key === 'Escape') {
    if (before) return mini(false);
    if (document.body.classList.contains('full')) return full(false);
    if (document.body.classList.contains('fill')) return fillWindow(false);
    if ($('q').value) { $('q').value = ''; draw(); }
    return e.target.blur();
  }
  if (e.target.matches('input:not([type=range])')) return;
  if (e.key === ' ' && e.target.matches('button:focus-visible')) return;
  // Sul cursore del volume queste frecce cambiano il volume.
  if (e.target === $('volume') && /^Arrow(Left|Right)$/.test(e.key)) return;
  const run = { ' ': playPause, f: () => full(), t: () => fillWindow(), l: () => document.body.classList.contains('fill') || side(!prefs.narrow), d: toLive, p: () => mini(), r: recordNow, m: () => $('mute').click(), s: favorite, g: () => toggle(), ArrowLeft: () => jump(-10), ArrowRight: () => jump(10), ArrowUp: () => { volume(prefs.volume + 0.05, false); save(); }, ArrowDown: () => { volume(prefs.volume - 0.05, false); save(); }, PageUp: () => step(-1), PageDown: () => step(1) }[e.key.length === 1 ? e.key.toLowerCase() : e.key];
  if (run) { e.preventDefault(); run(); }
});

// ---- Aggiornamenti ----
if (prefs.version && prefs.version !== boot.version) toast(`Opalcast aggiornato alla versione ${boot.version}`);
if (prefs.version !== boot.version) { prefs.version = boot.version; save(); }
// Senza rete si riprova più tardi, in silenzio.
const lookForUpdate = () => checkUpdate().catch(() => {});
setTimeout(lookForUpdate, 8000);
setInterval(lookForUpdate, 6 * 3600e3);

// ---- Avvio ----
applySettings();
volume();
side();
await reload();
guide(false);
// Le versioni fino alla 0.1.6 salvavano anche i canali ricevuti nella stanza.
if ([prefs.last, ...prefs.recents, ...prefs.favorites].some(isBorrowed)) {
  for (const k of ['recents', 'favorites']) prefs[k] = prefs[k].filter(c => !isBorrowed(c));
  if (isBorrowed(prefs.last)) prefs.last = null;
  save();
}
if (prefs.settings.resume && prefs.last) open(pick(prefs.last));
if (prefs.settings.autoRefresh) {
  const web = lists.all.filter(l => l.enabled && /^https?:/i.test(l.source));
  // Meglio una lista vecchia che nessuna: se l'aggiornamento fallisce resta quella salvata.
  Promise.allSettled(web.map(l => invoke('refresh_list', { id: l.id }))).then(async done => {
    if (web.length) setLists((await invoke('boot')).lists);
    if (done.some(d => d.status === 'rejected')) toast('Alcune liste non si sono aggiornate');
  });
}
