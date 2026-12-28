import { $, boot, invoke, prefs } from './core.js';

const video = $('video');
const BUFFER = { basso: [2, 12], normal: [3, 30], alto: [6, 60] };
let engine = null, kind = '', session = 0, watchdog, pausedAt = 0, started = false;

/** wait: millisecondi prima di dichiarare muto un canale. */
export const player = { channel: null, playing: false, wait: 30000, onstate() {} };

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
  video.playbackRate = 1;
  video.removeAttribute('src');
  video.load();
}

/** gone: il canale non è raggiungibile. Falso se ha già trasmesso o se manca solo il formato. */
function fail(text, gone = !started) {
  stop();
  set('error', text, gone);
}

const UNSUPPORTED = 'Il formato video di questo canale non è supportato qui.';
const REASONS = { 401: 'Il canale richiede un accesso.', 403: 'Il canale rifiuta il collegamento: può essere bloccato nel tuo paese.', 404: 'Il canale non esiste più a questo indirizzo.', 451: 'Il canale non è disponibile nel tuo paese.', 502: 'Il server del canale non è raggiungibile.' };

export async function open(channel, playing = true) {
  stop();
  const mine = session;
  started = false;
  Object.assign(player, { channel, playing });
  set('loading');
  watchdog = setTimeout(() => fail('Il canale non risponde.'), player.wait);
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

/** Applica play o pausa. Le azioni dell'utente passano da app.js, che le condivide con la stanza. */
export function apply(playing) {
  player.playing = playing;
  if (!playing) {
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
video.addEventListener('error', () => { if (!engine && video.getAttribute('src')) fail(UNSUPPORTED, false); });

/** Punto di riproduzione da confrontare con quello dell'altra persona. */
export function position() {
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
  const edge = liveEdge();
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
  if (!mine || mine.kind !== theirs.kind || !video.seekable.length) return;
  const ahead = mine.kind === 'lag' ? theirs.at - mine.at : mine.at - theirs.at;
  const gap = Math.abs(ahead);
  if (!Number.isFinite(gap)) return;
  if (gap < 0.35) { video.playbackRate = 1; return; }
  if (gap < 2.5 && player.playing) { video.playbackRate = ahead > 0 ? 0.94 : 1.06; return; }
  video.playbackRate = 1;
  if (Date.now() - lastJump < 6000) return;
  lastJump = Date.now();
  const end = video.seekable.end(video.seekable.length - 1);
  video.currentTime = Math.min(Math.max(video.currentTime - ahead, video.seekable.start(0)), Math.max(end - 1, 0));
}
export const release = () => { video.playbackRate = 1; };
