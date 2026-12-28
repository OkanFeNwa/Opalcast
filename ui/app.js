import { $, boot, h, icon, invoke, label, logo, prefs, save, toast } from './core.js';
import { sameKey } from './names.js';
import { apply, goLive, live, open, player } from './player.js';
import { room, share, toggle } from './room.js';
import { checkUpdate, applySettings, lists, openSettings, setLists } from './settings.js';

const win = window.__TAURI__.window.getCurrentWindow();
const video = $('video'), menu = $('menu'), screen = $('screen');
const NAMES = { Animation: 'Animazione', Auto: 'Motori', Classic: 'Classici', Comedy: 'Commedia', Cooking: 'Cucina', Culture: 'Cultura', Documentary: 'Documentari', Education: 'Istruzione', Entertainment: 'Intrattenimento', Family: 'Famiglia', General: 'Generalisti', Interactive: 'Interattivi', Kids: 'Bambini', Legislative: 'Parlamento', Lifestyle: 'Stile di vita', Movies: 'Film', Music: 'Musica', News: 'Notizie', Outdoor: "Aria aperta", Public: 'Servizio pubblico', Religious: 'Religione', Science: 'Scienza', Series: 'Serie', Shop: 'Shopping', Sports: 'Sport', Travel: 'Viaggi', Weather: 'Meteo', Undefined: 'Altri' };

/** Un canale per nome: gli altri con lo stesso nome sono le sue fonti. */
let channels = [], sources = new Map(), byUrl = new Map(), groups = new Map(), tab = 'all';
const opened = new Set();
/** Canali visibili nell'ordine del menù, per Pag↑ e Pag↓. */
let order = [];
room.find = url => byUrl.get(url);

const keyOf = ch => sameKey(ch.name);
const isCurrent = ch => !!player.channel && keyOf(ch) === keyOf(player.channel);
/** La fonte scelta dall'utente, altrimenti quella richiesta. */
function pick(ch) {
  const all = sources.get(keyOf(ch)) ?? [];
  return all.find(c => c.url === prefs.sources[keyOf(ch)]) ?? byUrl.get(ch.url) ?? ch;
}

// ---- Menù ----
function row(ch, i) {
  const { name, tag, hint } = label(ch);
  const on = isCurrent(ch);
  const el = h('button', { className: 'ch' + (on ? ' on' : '') + (isFavorite(ch) ? ' fav' : ''), title: hint ? `${name}\n${hint}` : name, onclick: () => choose(ch) }, logo(ch), h('span', {}, name), tag && h('em', {}, tag), on && eq(),
    // Da tastiera la stessa azione è nel menù contestuale.
    h('i', { className: 'star', ariaHidden: 'true', title: 'Preferito', onclick: e => { e.stopPropagation(); favorite(ch); } }, icon('star')));
  el.channel = ch;
  el.style.setProperty('--i', Math.min(i, 14));
  el.dataset.key = keyOf(ch);
  return el;
}
const eq = () => h('div', { className: 'eq' }, h('i'), h('i'), h('i'));

/** Aggiunge le righe a blocchi, man mano che si scorre: una categoria può avere migliaia di canali. */
function fill(box, items) {
  let done = 0;
  const end = h('div', { style: 'height:1px' });
  box.append(end);
  const more = () => {
    end.before(...items.slice(done, done += 100).map((c, i) => row(c, i)));
    if (done >= items.length) { seen.disconnect(); end.remove(); }
  };
  const seen = new IntersectionObserver(e => e[0].isIntersecting && more(), { root: menu, rootMargin: '600px' });
  more();
  if (end.isConnected) seen.observe(end);
}

function draw() {
  for (const b of $('tabs').children) { b.classList.toggle('on', b.dataset.tab === tab); b.ariaPressed = b.dataset.tab === tab; }
  const q = $('q').value.trim().toLowerCase();
  const base = tab === 'all' ? channels : prefs[tab];
  menu.replaceChildren();
  if (q || tab !== 'all') {
    order = base.filter(c => c.name.toLowerCase().includes(q));
    if (order.length) fill(menu, order);
    else menu.append(h('p', { className: 'note' }, q ? 'Nessun canale trovato.' : tab === 'favorites' ? 'Premi la stella durante la visione per aggiungere un preferito.' : 'Qui trovi gli ultimi canali visti.'));
    return;
  }
  order = [...groups.values()].flat();
  for (const [name, items] of groups) {
    const box = h('div');
    const head = h('button', { className: 'group', ariaExpanded: opened.has(name), onclick: () => {
      const show = !opened.has(name);
      show ? opened.add(name) : opened.delete(name);
      head.ariaExpanded = show;
      box.replaceChildren();
      if (show) fill(box, items);
    } }, icon('up'), name, h('small', {}, items.length.toLocaleString('it')));
    menu.append(head, box);
    if (opened.has(name)) fill(box, items);
  }
}

async function reload() {
  const listed = await invoke('channels');
  byUrl = new Map(listed.map(c => [c.url, c]));
  sources = Map.groupBy(listed, keyOf);
  channels = [...sources.values()].map(all => ({ ...pick(all[0]), groups: [...new Set(all.flatMap(c => c.groups))] }));
  const all = {};
  for (const c of channels) for (const g of c.groups.length ? c.groups : ['Undefined']) (all[NAMES[g] ?? g] ??= []).push(c);
  groups = new Map(Object.keys(all).sort((a, b) => (a === 'Altri') - (b === 'Altri') || a.localeCompare(b, 'it')).map(g => [g, all[g]]));
  if (groups.size === 1) opened.add([...groups.keys()][0]);
  const on = lists.all.filter(l => l.enabled).length;
  $('summary').replaceChildren(`${channels.length.toLocaleString('it')} canali`, h('br'), h('small', {}, on === 1 ? '1 lista attiva' : `${on} liste attive`));
  draw();
  if (!player.channel) cover('empty'); else sourceButton();
}
lists.onchange = () => reload().catch(toast);
$('tabs').onclick = e => { if (e.target.dataset.tab) { tab = e.target.dataset.tab; draw(); } };
let typing;
$('q').oninput = () => { clearTimeout(typing); typing = setTimeout(draw, 120); };

// ---- Riproduzione ----
function choose(ch) {
  if (isCurrent(ch)) { if (screen.dataset.state === 'error') open(player.channel); return; }
  start(pick(ch));
}
const start = ch => share({ channel: ch }) || open(ch);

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
    } }, h('span', {}, tag ? `${name} · ${tag}` : name), h('small', {}, `${ch.list} · ${new URL(ch.url).hostname}`));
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
    item(isFavorite(ch) ? 'Togli dai preferiti' : 'Aggiungi ai preferiti', () => favorite(ch)),
    onVideo && !document.body.classList.contains('full') && item(document.body.classList.contains('fill') ? 'Riduci nella finestra' : 'Riempi la finestra', () => fillWindow()),
    onVideo && item(document.body.classList.contains('full') ? 'Esci da schermo intero' : 'Schermo intero', () => full()),
    boot.vlc && !ch.peer && item('Apri in VLC', () => vlc(ch)),
    ...sourceList(box, ch),
  ].filter(Boolean));
  box.showPopover();
  box.style.left = `${Math.max(8, Math.min(e.clientX, innerWidth - box.offsetWidth - 8))}px`;
  box.style.top = `${Math.max(8, Math.min(e.clientY, innerHeight - box.offsetHeight - 8))}px`;
  box.querySelector('button').focus();
}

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

function playPause() {
  if (!player.channel) return;
  if (screen.dataset.state === 'error') return open(player.channel);
  if (!share({ playing: !player.playing })) apply(!player.playing);
}
function step(by) {
  if (!order.length) return;
  const i = order.findIndex(isCurrent);
  choose(order[(i + by + order.length) % order.length] ?? order[0]);
}

function cover(state, info) {
  const box = $('cover'), ch = player.channel;
  screen.dataset.state = state;
  if (state === 'on') return box.replaceChildren(...(info === 'audio' ? [h('div', { className: 'msg' }, h('h1', {}, 'Solo audio'), h('p', {}, 'Se questo canale dovrebbe avere un video, il suo formato non è supportato qui: prova in VLC.'))] : []));
  if (state === 'loading') return box.replaceChildren(h('div', { className: 'msg' }, h('div', { className: 'load' }, logo(ch)), h('p', {}, label(ch).name)));
  if (state === 'error') return box.replaceChildren(h('div', { className: 'msg' }, h('h1', {}, label(ch).name), h('p', {}, info),
    h('div', { className: 'row' }, h('button', { className: 'btn main', onclick: () => open(ch) }, 'Riprova'), boot.vlc && !ch.peer && h('button', { className: 'btn', onclick: () => vlc() }, 'Apri in VLC'), h('button', { className: 'btn', onclick: () => step(1) }, 'Canale successivo'))));
  const some = channels.length > 0;
  box.replaceChildren(h('div', { className: 'msg' }, h('img', { src: 'icona.svg', width: 92, height: 92, alt: '' }),
    h('h1', {}, some ? 'Scegli un canale' : 'Aggiungi la tua prima lista'),
    h('p', {}, some ? 'Apri una categoria nel menù o cerca un canale per nome.' : 'Incolla il link di una lista M3U oppure scegli un file dal PC.'),
    !some && h('div', { className: 'row' }, h('button', { className: 'btn main', onclick: () => openSettings('Liste') }, lists.all.length ? 'Gestisci le liste' : 'Aggiungi una lista'))));
}

player.onstate = (state, info) => {
  const ch = player.channel, { name } = label(ch);
  cover(state, info);
  $('now-name').textContent = name;
  $('now-info').textContent = state === 'loading' ? 'Collegamento…' : state === 'error' ? 'Non disponibile' : player.playing ? 'In riproduzione' : room.active ? 'In pausa per entrambi' : 'In pausa';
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
  if (state === 'on' && prefs.last?.url !== ch.url) {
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
  $('mute').replaceChildren(icon(shown ? 'sound' : 'mute'));
}
async function full(on = !document.body.classList.contains('full')) {
  await win.setFullscreen(on);
  document.body.classList.toggle('full', on);
}

/** Il video occupa tutta la finestra, senza passare allo schermo intero. */
function fillWindow(on = !document.body.classList.contains('fill')) {
  if (on && !player.channel) return;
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

$('fill').onclick = () => fillWindow();
$('side-toggle').onclick = () => side(!prefs.narrow);
$('play').onclick = playPause;
$('star').onclick = () => favorite();
$('vlc').onclick = () => vlc();
$('full').onclick = () => full();
$('mute').onclick = () => { volume(prefs.volume || 0.5, !prefs.muted); save(); };
$('volume').oninput = e => { volume(+e.target.value, false); save(); };
video.ondblclick = $('cover').ondblclick = e => { if (e.target === e.currentTarget) full(); };

// ---- Comandi che spariscono durante la visione ----
let idle;
function wake() {
  document.body.classList.remove('idle');
  clearTimeout(idle);
  idle = setTimeout(() => {
    if (screen.dataset.state === 'on' && !document.querySelector(':popover-open')) document.body.classList.add('idle');
  }, 2600);
}
let mouse = '';
// Quando i comandi si spostano il browser simula un movimento del mouse fermo: non deve riaprirli.
$('stage').onpointermove = e => { const at = `${e.screenX},${e.screenY}`; if (at !== mouse) { mouse = at; wake(); } };
$('stage').onpointerdown = $('sources').ontoggle = $('context').ontoggle = wake;

// ---- Finestra e tastiera ----
$('w-min').onclick = () => win.minimize();
$('w-max').onclick = () => win.toggleMaximize();
$('w-close').onclick = () => win.close();
addEventListener('contextmenu', e => { if (!e.target.matches('input:not([type=range])')) { e.preventDefault(); contextMenu(e); } });
addEventListener('keydown', e => {
  wake();
  if (e.ctrlKey) {
    if (e.key === 'f') { e.preventDefault(); fillWindow(false); side(false); $('q').select(); $('q').focus(); }
    if (e.key === ',') openSettings();
    return;
  }
  if ($('settings').open || e.altKey) return;
  const popup = document.querySelector(':popover-open');
  if (popup) {
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key], all = [...popup.querySelectorAll('button')];
    if (by) { e.preventDefault(); all.at((all.indexOf(document.activeElement) + by) % all.length).focus(); }
    return;
  }
  if (e.key === 'Escape') {
    if (document.body.classList.contains('full')) return full(false);
    if (document.body.classList.contains('fill')) return fillWindow(false);
    if ($('q').value) { $('q').value = ''; draw(); }
    return e.target.blur();
  }
  if (e.target.matches('input:not([type=range])')) return;
  if (e.key === ' ' && e.target.matches('button:focus-visible')) return;
  const run = { ' ': playPause, f: () => full(), t: () => fillWindow(), l: () => document.body.classList.contains('fill') || side(!prefs.narrow), d: toLive, m: () => $('mute').click(), s: favorite, g: () => toggle(), ArrowUp: () => { volume(prefs.volume + 0.05, false); save(); }, ArrowDown: () => { volume(prefs.volume - 0.05, false); save(); }, PageUp: () => step(-1), PageDown: () => step(1) }[e.key.length === 1 ? e.key.toLowerCase() : e.key];
  if (run) { e.preventDefault(); run(); }
});

// ---- Aggiornamenti ----
if (prefs.version && prefs.version !== boot.version) toast(`Opalcast aggiornato alla versione ${boot.version}`);
if (prefs.version !== boot.version) { prefs.version = boot.version; save(); }
// Senza rete si riprova più tardi, in silenzio.
const lookForUpdate = () => prefs.settings.autoUpdate && checkUpdate().catch(() => {});
setTimeout(lookForUpdate, 8000);
setInterval(lookForUpdate, 6 * 3600e3);

// ---- Avvio ----
applySettings();
volume();
side();
await reload();
if (prefs.settings.resume && prefs.last) open(byUrl.get(prefs.last.url) ?? prefs.last);
if (prefs.settings.autoRefresh) {
  const web = lists.all.filter(l => l.enabled && /^https?:/i.test(l.source));
  // Meglio una lista vecchia che nessuna: se l'aggiornamento fallisce resta quella salvata.
  Promise.allSettled(web.map(l => invoke('refresh_list', { id: l.id }))).then(async done => {
    if (web.length) setLists((await invoke('boot')).lists);
    if (done.some(d => d.status === 'rejected')) toast('Alcune liste non si sono aggiornate');
  });
}
