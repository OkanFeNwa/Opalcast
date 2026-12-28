import { $, h, icon, invoke, label, prefs, save, toast } from './core.js';
import { apply, follow, goLive, live, open, player, position, release } from './player.js';

const panel = $('room'), button = $('room-toggle');
export const room = { active: false, find: url => null, onend() {} };
let host = false, invite = '', peer = null, seq = 0, busy = false, error = '';

export function toggle(show = panel.inert) {
  panel.inert = !show;
  button.setAttribute('aria-expanded', show);
  button.classList.toggle('on', show || room.active);
}
button.onclick = () => toggle();

/** Vero se l'azione è stata affidata alla stanza: arriverà a entrambi come nuovo stato. */
export function share(action) {
  if (!room.active) return false;
  invoke('room_action', { action });
  return true;
}

function draw() {
  button.dataset.room = !room.active ? '' : peer ? 'on' : 'wait';
  button.querySelector('span').textContent = !room.active ? 'Guarda insieme' : peer ? `Con ${peer}` : host ? 'In attesa' : 'Riconnessione';
  button.classList.toggle('on', !panel.inert || room.active);
  const top = title => h('div', { className: 'top' }, h('h2', {}, title), h('button', { className: 'icon', ariaLabel: 'Comprimi', title: 'Comprimi', onclick: () => toggle(false) }, icon('up', 'chev')));
  if (room.active) {
    panel.replaceChildren(...[
      top(peer ? 'Guardate insieme' : host ? 'Stanza aperta' : 'Riconnessione…'),
      host && !peer && h('p', {}, h('small', {}, "Manda questo invito all'altra persona. Tieni Opalcast aperto.")),
      host && h('div', { className: 'code' }, h('code', { title: invite }, invite), h('button', { className: 'chip', onclick: copy }, 'Copia')),
      h('div', { className: 'who' }, h('i', {}, myName()[0].toUpperCase()), myName(), h('small', {}, 'tu')),
      peer && h('div', { className: 'who' }, h('i', {}, peer[0].toUpperCase()), peer, h('small', {}, 'in collegamento')),
      h('p', {}, h('small', {}, "Pausa, cambio canale e link valgono per entrambi. La posizione la decide chi ospita. L'indirizzo del canale viene inviato all'altra persona: se la tua lista è personale, può contenere le tue credenziali. Opalcast non lo salva e lo dimentica quando la stanza si chiude.")),
      h('button', { className: 'btn bad', onclick: leave }, host ? 'Chiudi la stanza' : 'Esci dalla stanza'),
    ].filter(Boolean));
    return;
  }
  const code = h('input', { className: 'field', placeholder: 'Incolla invito', ariaLabel: 'Invito', autocomplete: 'off', spellcheck: false });
  const name = h('input', { className: 'field', value: prefs.settings.name, placeholder: 'Il tuo nome', ariaLabel: 'Il tuo nome', maxLength: 24, onchange: () => { prefs.settings.name = name.value.trim(); save(); } });
  const enter = () => code.value.trim() && start(() => invoke('room_join', { name: myName(), invite: code.value }), false);
  // Con le graffe: un gestore che restituisce false blocca il tasto.
  code.onkeydown = e => { if (e.key === 'Enter') enter(); };
  panel.replaceChildren(...[
    top('Guarda insieme'), name,
    h('button', { className: 'btn main', disabled: busy, onclick: () => start(() => invoke('room_create', { name: myName(), channel: player.channel, playing: player.playing }), true) }, busy ? 'Collegamento…' : 'Crea stanza'),
    h('div', { className: 'or' }, 'oppure'), code,
    h('button', { className: 'btn', disabled: busy, onclick: enter }, 'Entra'),
    error && h('p', { className: 'err' }, error),
    h('p', {}, h('small', {}, "Il collegamento è diretto: l'altra persona può vedere il tuo indirizzo IP. Condividi l'invito solo con chi conosci.")),
  ].filter(Boolean));
}

export const myName = () => prefs.settings.name || 'Ospite';

async function start(work, asHost) {
  if (busy) return;
  busy = true; error = ''; host = asHost; seq = 0; peer = null;
  draw();
  try {
    invite = await work() ?? '';
    room.active = true;
  } catch (e) { error = String(e); }
  busy = false;
  draw();
  if (room.active && asHost) copy();
  // Gli eventi arrivati mentre la stanza si apriva.
  for (const e of early.splice(0)) if (room.active) handle(e);
}

function copy() {
  navigator.clipboard.writeText(invite).then(() => toast('Invito copiato'), () => toast("Copia non riuscita: seleziona l'invito a mano"));
}

function leave() {
  invoke('room_leave');
  end();
}
function end() {
  room.active = false; peer = null;
  release();
  draw();
  room.onend();
}

const early = [];
window.__TAURI__.event.listen('room', ({ payload }) => room.active ? handle(payload) : busy && early.push(payload));

function handle({ type, data }) {
  if (type === 'peer') {
    if (data && data !== peer) toast(host ? `${data} è entrato nella stanza` : `Sei con ${data}`);
    if (!data && peer) toast(host ? `${peer} è uscito` : 'Collegamento perso, riprovo…');
    peer = data;
    draw();
  } else if (type === 'closed') {
    toast(data);
    end();
  } else if (type === 'state') {
    const theirs = data.by_host !== host && data.seq > seq && data.seq > 1;
    const fresh = data.seq > seq && data.seq > 1;
    seq = data.seq;
    if (!data.channel) return;
    if (data.channel.url !== player.channel?.url) {
      const known = room.find(data.channel.url);
      // Se non è nelle mie liste può venire dall'altro, anche da una stanza precedente: solo indirizzi pubblici.
      open(known ?? { ...data.channel, peer: true }, data.playing);
      if (theirs) toast(`${peer ?? 'Ospite'} ha scelto ${label(data.channel).name}`);
    } else if (data.playing !== player.playing) {
      apply(data.playing);
      if (theirs) toast(`${peer ?? 'Ospite'} ha ${data.playing ? 'ripreso la visione' : 'messo in pausa'}`);
    } else if (fresh && data.playing && live()) {
      // Un "riproduci" quando si sta già guardando significa "torna in diretta": le versioni vecchie lo ignorano.
      goLive();
      if (theirs) toast(`${peer ?? 'Ospite'} è tornato in diretta`);
    }
  } else if (type === 'report' && data.seq === seq) follow(data);
}

setInterval(() => {
  const at = room.active && host && peer && position();
  if (at) invoke('room_report', { report: { ...at, seq } });
}, 1500);

draw();
