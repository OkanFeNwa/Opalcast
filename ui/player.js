import { $, boot, invoke, prefs } from './core.js';
import { isFile, videoLink } from './links.js';

const video = $('video');
const BUFFER = { basso: [2, 12], normal: [3, 30], alto: [6, 60] };
let engine = null, kind = '', session = 0, watchdog, pausedAt = 0, started = false;
/** Dove si era arrivati nel file aperto, per riprendere da lì dopo un errore. */
let reached = 0;

/** wait: millisecondi prima di dichiarare muto un canale. */
export const player = { channel: null, playing: false, wait: 30000, onstate() {}, /** Pausa o ripresa fatta dentro il lettore di un sito. */ onuser() {}, /** Il video di un sito è finito. */ onended() {} };

const source = ch => ({ u: ch.url, a: ch.ua ?? '', r: ch.referer ?? '' });
const isLive = () => kind === 'hls' && !!engine?.levels?.[engine.currentLevel]?.details?.live;

function set(state, info, gone) {
  document.body.toggleAttribute('data-playing', state === 'on' && player.playing);
  player.onstate(state, info, gone);
}

function stop() {
  session++;
  clearTimeout(watchdog);
  engine?.destroy();
  engine = null;
  frame?.remove();
  frame = clock = null;
  document.body.classList.remove('embed');
  video.playbackRate = 1;
  video.removeAttribute('src');
  video.load();
}

/** gone: il canale non è raggiungibile. Falso se ha già trasmesso o se manca solo il formato. */
function fail(text, gone = !started) {
  stop();
  set('error', text, gone);
}

const UNSUPPORTED = 'Il formato video di questo canale non è supportato qui.', BAD_FILE = 'Questo formato non si può vedere qui: di solito vanno bene MP4 e WebM.';
const REASONS = { 401: 'Il canale richiede un accesso.', 403: 'Il canale rifiuta il collegamento: può essere bloccato nel tuo paese.', 404: 'Il canale non esiste più a questo indirizzo.', 451: 'Il canale non è disponibile nel tuo paese.', 502: 'Il server del canale non è raggiungibile.' };

export async function open(channel, playing = true) {
  stop();
  const mine = session;
  started = false;
  if (channel.url !== player.channel?.url) reached = 0;
  Object.assign(player, { channel, playing });
  set('loading');
  watchdog = setTimeout(() => fail(isFile(channel.url) ? 'Il file non arriva.' : 'Il canale non risponde.'), player.wait);
  const link = videoLink(channel.url);
  if (link) return openEmbed(link);
  if (isFile(channel.url)) {
    try {
      if (await invoke('file_kind', { url: channel.url }) !== 'file') throw BAD_FILE;
    } catch (e) {
      if (mine === session) fail(String(e), false);
      return;
    }
    if (mine !== session) return;
    kind = 'file';
    video.src = `${boot.files}?${new URLSearchParams({ u: channel.url })}`;
    if (reached) video.currentTime = reached;
    if (player.playing) video.play().catch(() => {});
    return;
  }
  const src = source(channel);
  const url = `${channel.peer ? boot.peerProxy : boot.proxy}?${new URLSearchParams(src)}`;
  try {
    kind = /\.m3u8($|[?#])/i.test(channel.url) ? 'hls' : await invoke('probe', { source: src, peer: !!channel.peer });
  } catch (e) {
    if (mine === session) fail(REASONS[/\d{3}$/.exec(e)?.[0]] ?? `${e}.`);
    return;
  }
  if (mine !== session) return;
  if (kind === 'hls') openHls(url);
  else if (kind === 'ts' || kind === 'flv') openStream(url);
  else video.src = url;
  if (player.playing) video.play().catch(() => {});
}

// ---- YouTube, Twitch e TikTok ----
let frame = null, clock = null, ordered = 0, told = '', clicked = 0;
let embedOrigin = '';
const order = (cmd, value) => { ordered = Date.now(); frame?.contentWindow.postMessage({ cmd, value }, embedOrigin); };

function openEmbed({ site, id, video: recorded, start }) {
  kind = 'embed';
  told = '';
  // TikTok limita le richieste per nome del sito, e "localhost" è condiviso con tutti.
  const page = site === 'tiktok' ? boot.embed.replace('localhost', 'opalcast.localhost') : boot.embed;
  embedOrigin = new URL(page).origin;
  const options = { site, id, video: recorded, start, playing: player.playing, volume: video.volume, muted: video.muted, app: location.origin };
  frame = Object.assign(document.createElement('iframe'), { allow: 'autoplay; encrypted-media', title: 'Video', src: `${page}#${encodeURIComponent(JSON.stringify(options))}` });
  $('embed').replaceChildren(frame);
  document.body.classList.add('embed');
}
/** Vero se il video di un sito è arrivato in fondo ed è ancora lì. */
export const ended = () => !!frame && told === 'ended';
/** Se il lettore resta diverso da quanto chiesto, riprova una volta a farlo ripartire e poi mostra lo stato vero. */
function settle(from, again) {
  setTimeout(() => {
    if (frame !== from || told === 'ended' || (told === 'playing') === player.playing) return;
    if (again && player.playing) { order('play'); return settle(from, false); }
    player.playing = told === 'playing';
    set('on', '');
  }, 2000);
}

addEventListener('message', e => {
  if (!frame || e.source !== frame.contentWindow || e.origin !== embedOrigin) return;
  const { type, value } = e.data;
  if (type === 'error') return fail(value, false);
  if (type === 'time') { clock = { ...value, seen: Date.now() }; return; }
  if (type === 'ready') { clearTimeout(watchdog); started = true; order(player.playing ? 'play' : 'pause'); return set('on', ''); }
  if (type !== 'state' || !value) return;
  told = value;
  if (value === 'ended') { player.playing = false; set('on', ''); return player.onended(); }
  if ((value === 'playing') === player.playing) return;
  // Si condivide solo ciò che ha fatto l'utente con un clic: il sito può fermarsi anche da solo.
  if (Date.now() - clicked < 2500 && Date.now() - ordered > 1200) return player.onuser(value === 'playing');
  // Subito dopo un nostro comando arrivano ancora gli stati di prima: se resta diverso, il lettore non ha obbedito.
  settle(frame, Date.now() - clicked > 5000);
});
video.addEventListener('volumechange', () => frame?.contentWindow.postMessage({ cmd: 'volume', value: [video.volume, video.muted] }, embedOrigin));
// Un clic nel lettore gli darebbe la tastiera: la riprende l'app, così le scorciatoie funzionano sempre.
addEventListener('blur', () => setTimeout(() => { if (frame && document.activeElement === frame) { clicked = Date.now(); frame.blur(); } }));

function openHls(url) {
  const [sync, length] = BUFFER[prefs.settings.buffer] ?? BUFFER.normal;
  const hls = engine = new Hls({ liveSyncDurationCount: sync, maxBufferLength: length, backBufferLength: 60, enableCEA708Captions: prefs.settings.subs, enableWebVTT: prefs.settings.subs, enableIMSC1: prefs.settings.subs,
    // Una playlist può nascondere indirizzi che il proxy non riconosce: da qui si esce solo verso il proxy.
    xhrSetup: (_, target) => { if (!target.startsWith(`${url.split('?')[0]}?`)) throw new Error('Indirizzo non consentito'); } });
  let recovered = false;
  hls.on(Hls.Events.MANIFEST_PARSED, limitQuality);
  hls.on(Hls.Events.ERROR, (_, e) => {
    if (!e.fatal || hls !== engine) return;
    if (e.type === Hls.ErrorTypes.MEDIA_ERROR && !recovered && !/codec/i.test(e.details)) {
      recovered = true;
      return hls.recoverMediaError();
    }
    if (e.type === Hls.ErrorTypes.NETWORK_ERROR) fail(REASONS[e.response?.code] ?? 'Il canale non risponde.');
    else fail(UNSUPPORTED, false);
  });
  hls.loadSource(url);
  hls.attachMedia(video);
}

export function limitQuality() {
  if (kind !== 'hls' || !engine) return;
  const max = prefs.settings.quality;
  const fits = engine.levels.map((l, i) => [l.height, i]).filter(([height]) => height && height <= max).sort((a, b) => a[0] - b[0]);
  engine.autoLevelCapping = max && fits.length ? fits.at(-1)[1] : -1;
}

function openStream(url) {
  const p = engine = mpegts.createPlayer({ type: kind === 'ts' ? 'mpegts' : 'flv', isLive: true, url, cors: true }, { autoCleanupSourceBuffer: true });
  p.on(mpegts.Events.ERROR, (type, detail, info) => {
    if (p !== engine) return;
    if (type === mpegts.ErrorTypes.NETWORK_ERROR) fail(REASONS[info?.code] ?? 'La trasmissione si è interrotta.');
    else fail(UNSUPPORTED, false);
  });
  p.attachMediaElement(video);
  p.load();
}

export function close() {
  stop();
  Object.assign(player, { channel: null, playing: false });
  document.body.removeAttribute('data-playing');
}

/** Applica play o pausa. Le azioni dell'utente passano da app.js, che le condivide con la stanza. */
export function apply(playing) {
  player.playing = playing;
  if (kind === 'embed') {
    if (!frame) return open(player.channel, playing);
    order(playing ? 'play' : 'pause');
  } else if (!playing) {
    pausedAt = Date.now();
    video.pause();
  } else {
    // Un flusso continuo non si può riprendere dopo una pausa lunga: si torna in diretta.
    if (!engine && !video.src || (engine && kind !== 'hls' && Date.now() - pausedAt > 15000)) return open(player.channel);
    if (isLive() && video.seekable.length && video.currentTime < video.seekable.start(0)) video.currentTime = engine.liveSyncPosition ?? video.seekable.end(0);
    video.play().catch(() => {});
  }
  set($('screen').dataset.state === 'on' ? 'on' : 'loading');
}

video.addEventListener('playing', () => { started = true; clearTimeout(watchdog); set('on', video.videoWidth ? '' : 'audio'); });
video.addEventListener('resize', () => { if ($('screen').dataset.state === 'on') set('on', video.videoWidth ? '' : 'audio'); });
// Se l'utente ha messo in pausa durante il caricamento, il canale è comunque pronto.
video.addEventListener('loadeddata', () => { if (!player.playing) { clearTimeout(watchdog); video.pause(); set('on', video.videoWidth ? '' : 'audio'); } });
video.addEventListener('error', () => { if (!engine && video.getAttribute('src')) fail(!isFile(player.channel.url) ? UNSUPPORTED : started || video.error.code === MediaError.MEDIA_ERR_NETWORK ? 'Il file si è interrotto: chi lo ha deve restare nella stanza.' : BAD_FILE, false); });
video.addEventListener('timeupdate', () => { if (kind === 'file' && video.currentTime) reached = video.currentTime; });

/** Durata di un video che non è in diretta e che Opalcast riproduce da sé, altrimenti 0. */
export const length = () => (kind === 'file' || kind === 'hls' && !isLive()) && video.readyState && Number.isFinite(video.duration) ? video.duration : 0;
export function seek(at) {
  if (length()) video.currentTime = Math.min(Math.max(at, 0), length() - 0.1);
}

/** Punto di riproduzione da confrontare con quello dell'altra persona. */
export function position() {
  if (kind === 'embed') return clock && !clock.live && clock.duration ? { kind: 'vod', at: clock.time + (player.playing ? (Date.now() - clock.seen) / 1000 : 0) } : null;
  if (video.readyState < 2) return null;
  if (kind === 'file') return Number.isFinite(video.duration) ? { kind: 'vod', at: video.currentTime } : null;
  if (kind !== 'hls' || !engine) return null;
  if (!isLive()) return { kind: 'vod', at: video.currentTime };
  const date = engine.playingDate?.getTime();
  return date ? { kind: 'pdt', at: date / 1000 } : { kind: 'lag', at: engine.latency };
}

/** Fine della parte di diretta già disponibile, in secondi del video. */
function liveEdge() {
  if (isLive()) {
    const { edge, age } = engine.levels[engine.currentLevel].details;
    return edge + age;
  }
  return engine && kind !== 'hls' && video.buffered.length ? video.buffered.end(video.buffered.length - 1) : null;
}

/** Ritardo dalla diretta in secondi; null se il canale non è in diretta. La riserva normale non conta come ritardo da recuperare. */
export function live() {
  const edge = kind === 'embed' ? null : liveEdge();
  if (edge === null || video.readyState < 2) return null;
  const lag = Math.max(0, edge - video.currentTime);
  return { lag, behind: !player.playing || lag > (kind === 'hls' ? engine.targetLatency ?? 0 : 2) + 5 };
}

export function goLive() {
  if (!live()) return;
  if (kind === 'hls') video.currentTime = engine.liveSyncPosition ?? video.seekable.end(0);
  else video.currentTime = Math.max(0, liveEdge() - 1);
  if (!player.playing) apply(true);
}

let lastJump = 0;
/** Si avvicina alla posizione dell'altro: piccole differenze con la velocità, grandi con un salto. */
export function follow(theirs) {
  const mine = position();
  if (!mine || mine.kind !== theirs.kind) return;
  if (kind === 'embed') {
    // Questi lettori non cambiano velocità di poco: sotto il secondo si lascia stare.
    if (Math.abs(mine.at - theirs.at) < 1 || Date.now() - lastJump < 5000) return;
    lastJump = Date.now();
    return order('seek', Math.max(0, theirs.at + 0.3));
  }
  const file = isFile(player.channel.url);
  // Mentre un file sta arrivando, un altro salto lo farebbe solo ricominciare.
  if (!video.seekable.length || file && (video.seeking || video.readyState < 3)) return;
  const ahead = mine.kind === 'lag' ? theirs.at - mine.at : mine.at - theirs.at;
  const gap = Math.abs(ahead);
  if (!Number.isFinite(gap)) return;
  // Un video arrivato in fondo resta fermo anche se chi ospita torna indietro.
  if (player.playing && video.ended && gap > 1) { video.currentTime = theirs.at; video.play().catch(() => {}); return; }
  if (gap < 0.35) { video.playbackRate = 1; return; }
  if (gap < (file ? 6 : 2.5) && player.playing) { video.playbackRate = ahead > 0 ? 0.94 : 1.06; return; }
  video.playbackRate = 1;
  if (Date.now() - lastJump < 6000) return;
  lastJump = Date.now();
  const end = video.seekable.end(video.seekable.length - 1);
  video.currentTime = Math.min(Math.max(video.currentTime - ahead, video.seekable.start(0)), Math.max(end - 1, 0));
}
export const release = () => { video.playbackRate = 1; };
