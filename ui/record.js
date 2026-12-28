import { $, invoke, label, prefs, toast } from './core.js';
import { videoLink } from './links.js';

/** Canale in registrazione e inizio, o niente. */
export const rec = { on: null, since: 0 };
let bytes = 0, starting = false;

function draw() {
  const time = Math.floor((Date.now() - rec.since) / 1000), two = n => String(n).padStart(2, '0');
  $('recording').hidden = !rec.on;
  $('rec').classList.toggle('active', !!rec.on);
  $('rec').ariaPressed = !!rec.on;
  $('rec').title = `${rec.on ? 'Ferma la registrazione' : 'Registra'} (R)`;
  if (!rec.on) return;
  $('recording').lastElementChild.textContent = `${time >= 3600 ? `${Math.floor(time / 3600)}:` : ''}${two(Math.floor(time / 60) % 60)}:${two(time % 60)}`;
  $('recording').title = `Registro ${label(rec.on).name} · ${Math.round(bytes / 1e6)} MB\nClic per fermare`;
}
setInterval(() => rec.on && draw(), 1000);

/** Avvia la registrazione del canale, o ferma quella in corso. */
export async function record(ch, title) {
  if (rec.on) return invoke('record_stop');
  if (!ch || starting) return;
  if (videoLink(ch.url)) return toast('Si registrano solo i canali delle liste');
  if (ch.peer) return toast("Questo canale è dell'altra persona: puoi registrare solo quelli delle tue liste");
  const d = new Date(), two = n => String(n).padStart(2, '0');
  const when = `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}.${two(d.getMinutes())}`;
  starting = true;
  try {
    await invoke('record_start', { source: { u: ch.url, a: ch.ua ?? '', r: ch.referer ?? '' }, name: [label(ch).name, title, when].filter(Boolean).join(' - '), quality: prefs.settings.quality });
    Object.assign(rec, { on: ch, since: Date.now() });
    bytes = 0;
    toast(`Registro ${label(ch).name}`);
  } catch (e) { toast(e); }
  starting = false;
  draw();
}
window.__TAURI__.event.listen('record', ({ payload: p }) => {
  if (!p.done) { bytes = p.bytes; return; }
  rec.on = null;
  draw();
  if (p.error) toast(p.file ? `Registrazione interrotta: ${p.error}. Il file c'è fino a quel punto` : `Registrazione non riuscita: ${p.error}`);
  else toast(p.file ? `Registrazione salvata: ${p.file}` : 'Registrazione vuota: fermata troppo presto');
});
$('recording').onclick = () => record();
