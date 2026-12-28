import { $, boot, h, icon, invoke, label, logo, prefs, save, toast } from './core.js';
import { apply, open, player } from './player.js';
import { room, share, toggle } from './room.js';
import { checkUpdate, applySettings, lists, openSettings, setLists } from './settings.js';

const win = window.__TAURI__.window.getCurrentWindow();
const video = $('video'), menu = $('menu'), screen = $('screen');
const USA = 'https://iptv-org.github.io/iptv/countries/us.m3u';
const NAMES = { Animation: 'Animazione', Auto: 'Motori', Classic: 'Classici', Comedy: 'Commedia', Cooking: 'Cucina', Culture: 'Cultura', Documentary: 'Documentari', Education: 'Istruzione', Entertainment: 'Intrattenimento', Family: 'Famiglia', General: 'Generalisti', Interactive: 'Interattivi', Kids: 'Bambini', Legislative: 'Parlamento', Lifestyle: 'Stile di vita', Movies: 'Film', Music: 'Musica', News: 'Notizie', Outdoor: "Aria aperta", Public: 'Servizio pubblico', Religious: 'Religione', Science: 'Scienza', Series: 'Serie', Shop: 'Shopping', Sports: 'Sport', Travel: 'Viaggi', Weather: 'Meteo', Undefined: 'Altri' };

let channels = [], byUrl = new Map(), groups = new Map(), tab = 'all';
const opened = new Set();
/** Canali visibili nell'ordine del menù, per Pag↑ e Pag↓. */
let order = [];
room.find = url => byUrl.get(url);

// ---- Menù ----
function row(ch, i) {
  const { name, tag, hint } = label(ch);
  const on = ch.url === player.channel?.url;
  const el = h('button', { className: 'ch' + (on ? ' on' : ''), title: hint ? `${name}\n${hint}` : name, onclick: () => choose(ch) }, logo(ch), h('span', {}, name), tag && h('em', {}, tag), on && eq());
  el.style.setProperty('--i', Math.min(i, 14));
  el.dataset.url = ch.url;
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
  channels = await invoke('channels');
  byUrl = new Map(channels.map(c => [c.url, c]));
  const all = {};
  for (const c of channels) for (const g of c.groups.length ? c.groups : ['Undefined']) (all[NAMES[g] ?? g] ??= []).push(c);
  groups = new Map(Object.keys(all).sort((a, b) => (a === 'Altri') - (b === 'Altri') || a.localeCompare(b, 'it')).map(g => [g, all[g]]));
  if (groups.size === 1) opened.add([...groups.keys()][0]);
  const on = lists.all.filter(l => l.enabled).length;
  $('summary').replaceChildren(`${channels.length.toLocaleString('it')} canali`, h('br'), h('small', {}, on === 1 ? '1 lista attiva' : `${on} liste attive`));
  draw();
  if (!player.channel) cover('empty');
}
lists.onchange = () => reload().catch(toast);
$('tabs').onclick = e => { if (e.target.dataset.tab) { tab = e.target.dataset.tab; draw(); } };
let typing;
$('q').oninput = () => { clearTimeout(typing); typing = setTimeout(draw, 120); };

// ---- Riproduzione ----
function choose(ch) {
  if (ch.url === player.channel?.url) { if (screen.dataset.state === 'error') open(ch); return; }
  if (!share({ channel: ch })) open(ch);
}
function playPause() {
  if (!player.channel) return;
  if (screen.dataset.state === 'error') return open(player.channel);
  if (!share({ playing: !player.playing })) apply(!player.playing);
}
function step(by) {
  if (!order.length) return;
  const i = order.findIndex(c => c.url === player.channel?.url);
  choose(order[(i + by + order.length) % order.length] ?? order[0]);
}

function cover(state, info) {
  const box = $('cover'), ch = player.channel;
  screen.dataset.state = state;
  if (state === 'on') return box.replaceChildren(...(info === 'audio' ? [h('div', { className: 'msg' }, h('h1', {}, 'Solo audio'), h('p', {}, 'Se questo canale dovrebbe avere un video, il suo formato non è supportato qui: prova in VLC.'))] : []));
  if (state === 'loading') return box.replaceChildren(h('div', { className: 'msg' }, h('div', { className: 'load' }, logo(ch)), h('p', {}, label(ch).name)));
  if (state === 'error') return box.replaceChildren(h('div', { className: 'msg' }, h('h1', {}, label(ch).name), h('p', {}, info),
    h('div', { className: 'row' }, h('button', { className: 'btn main', onclick: () => open(ch) }, 'Riprova'), boot.vlc && !ch.peer && h('button', { className: 'btn', onclick: vlc }, 'Apri in VLC'), h('button', { className: 'btn', onclick: () => step(1) }, 'Canale successivo'))));
  const some = channels.length > 0;
  const usa = h('button', { className: 'btn main', onclick: async () => {
    usa.disabled = true; usa.textContent = 'Scarico la lista…';
    try { setLists(await invoke('add_list', { url: USA, name: 'USA' })); } catch (e) { toast(e); usa.disabled = false; usa.textContent = 'Aggiungi la lista USA'; }
  } }, 'Aggiungi la lista USA');
  box.replaceChildren(h('div', { className: 'msg' }, h('img', { src: 'icona.svg', width: 92, height: 92, alt: '' }),
    h('h1', {}, some ? 'Scegli un canale' : 'Aggiungi la tua prima lista'),
    h('p', {}, some ? 'Apri una categoria nel menù o cerca un canale per nome.' : 'Puoi partire dai canali pubblici americani raccolti da iptv-org, oppure usare un tuo link o file M3U.'),
    !some && h('div', { className: 'row' }, !lists.all.length && usa, h('button', { className: 'btn', onclick: () => openSettings('Liste') }, lists.all.length ? 'Gestisci le liste' : 'Usa una mia lista'))));
}

player.onstate = (state, info) => {
  const ch = player.channel, { name } = label(ch);
  cover(state, info);
  $('now-name').textContent = name;
  $('now-info').textContent = state === 'loading' ? 'Collegamento…' : state === 'error' ? 'Non disponibile' : player.playing ? 'In riproduzione' : room.active ? 'In pausa per entrambi' : 'In pausa';
  const pic = player.playing && state !== 'error' ? 'pause' : 'play';
  if ($('play').dataset.pic !== pic) { $('play').dataset.pic = pic; $('play').replaceChildren(icon(pic, 'pop')); $('play').ariaLabel = pic === 'play' ? 'Riproduci' : 'Pausa'; }
  for (const el of menu.querySelectorAll('.ch')) {
    const on = el.dataset.url === ch.url;
    if (on !== el.classList.contains('on')) { el.classList.toggle('on', on); on ? el.append(eq()) : el.querySelector('.eq')?.remove(); }
  }
  star();
  navigator.mediaSession.metadata = new MediaMetadata({ title: name, artist: 'Opalcast' });
  navigator.mediaSession.playbackState = player.playing ? 'playing' : 'paused';
  if (state === 'on' && prefs.last?.url !== ch.url) {
    prefs.last = ch;
    prefs.recents = [ch, ...prefs.recents.filter(c => c.url !== ch.url)].slice(0, 30);
    save();
    if (tab === 'recents') draw();
  }
  wake();
};
// I tasti multimediali devono passare dalla stanza come gli altri comandi.
for (const [a, fn] of Object.entries({ play: () => player.playing || playPause(), pause: () => player.playing && playPause(), nexttrack: () => step(1), previoustrack: () => step(-1) })) navigator.mediaSession.setActionHandler(a, fn);

const star = () => { const on = prefs.favorites.some(c => c.url === player.channel?.url); $('star').classList.toggle('on', on); $('star').ariaPressed = on; };
function favorite() {
  const ch = player.channel;
  if (!ch) return;
  const had = prefs.favorites.some(c => c.url === ch.url);
  prefs.favorites = had ? prefs.favorites.filter(c => c.url !== ch.url) : [...prefs.favorites, ch];
  save(); star();
  toast(had ? 'Tolto dai preferiti' : 'Aggiunto ai preferiti');
  if (tab === 'favorites') draw();
}
function vlc() {
  if (!boot.vlc) return openSettings('Riproduzione');
  invoke('open_vlc', { channel: player.channel, peer: !!player.channel.peer }).then(() => { if (!room.active && player.playing && screen.dataset.state !== 'error') apply(false); }, toast);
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
$('star').onclick = favorite;
$('vlc').onclick = vlc;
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
    if (screen.dataset.state === 'on' && player.playing && !document.querySelector('#bar:is(:hover, :has(:focus-visible)), .fill header:is(:hover, :has(:focus-visible))')) document.body.classList.add('idle');
  }, 2600);
}
$('stage').onpointermove = $('stage').onpointerdown = wake;

// ---- Finestra e tastiera ----
$('w-min').onclick = () => win.minimize();
$('w-max').onclick = () => win.toggleMaximize();
$('w-close').onclick = () => win.close();
addEventListener('contextmenu', e => e.target.matches('input') || e.preventDefault());
addEventListener('keydown', e => {
  if (e.ctrlKey) {
    if (e.key === 'f') { e.preventDefault(); fillWindow(false); side(false); $('q').select(); $('q').focus(); }
    if (e.key === ',') openSettings();
    return;
  }
  if ($('settings').open || e.altKey) return;
  if (e.key === 'Escape') {
    if (document.body.classList.contains('full')) return full(false);
    if (document.body.classList.contains('fill')) return fillWindow(false);
    if ($('q').value) { $('q').value = ''; draw(); }
    return e.target.blur();
  }
  if (e.target.matches('input:not([type=range])')) return;
  if (e.key === ' ' && e.target.matches('button:focus-visible')) return;
  const run = { ' ': playPause, f: () => full(), t: () => fillWindow(), l: () => document.body.classList.contains('fill') || side(!prefs.narrow), m: () => $('mute').click(), s: favorite, g: () => toggle(), ArrowUp: () => { volume(prefs.volume + 0.05, false); save(); }, ArrowDown: () => { volume(prefs.volume - 0.05, false); save(); }, PageUp: () => step(-1), PageDown: () => step(1) }[e.key.length === 1 ? e.key.toLowerCase() : e.key];
  if (run) { e.preventDefault(); wake(); run(); }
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
