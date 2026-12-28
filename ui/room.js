import { $, h, icon, invoke, label, prefs, save, toast } from './core.js';
import { apply, follow, goLive, live, open, player, position, release } from './player.js';

const panel = $('room'), button = $('room-toggle');
export const room = { active: false, find: url => null, onend() {} };
let host = false, invite = '', seq = 0, busy = false, error = '';
/** Tutti i presenti e il mio numero. Chi ospita è lo 0. */
let people = [], me = 0, canChat = true, unread = 0;
const others = () => people.filter(p => p.id !== me);
const nameOf = id => people.find(p => p.id === id)?.name ?? 'Ospite';
const list = names => new Intl.ListFormat('it').format(names);

export function toggle(show = panel.inert) {
  panel.inert = !show;
  button.setAttribute('aria-expanded', show);
  button.classList.toggle('on', show || room.active);
  if (show && unread) { unread = 0; title(); }
  if (show) log.scrollTop = log.scrollHeight;
}
button.onclick = () => toggle();

/** Vero se l'azione è stata affidata alla stanza: arriverà a tutti come nuovo stato. */
export function share(action) {
  if (!room.active) return false;
  invoke('room_action', { action });
  return true;
}

// ---- Chat ----
const REACTIONS = ['👍', '❤️', '😂', '😮', '😢', '👏', '🔥'];
const log = h('div', { className: 'log', role: 'log', ariaLabel: 'Messaggi' });
const say = (text, reaction = false) => invoke('room_say', { text, reaction });
const text = h('input', { className: 'field', placeholder: 'Scrivi un messaggio', ariaLabel: 'Messaggio', maxLength: 500, autocomplete: 'off', onkeydown: e => { if (e.key === 'Escape') { e.stopPropagation(); text.blur(); } } });
/** Resta lo stesso elemento, così un messaggio a metà non si perde quando cambia la stanza. */
const chat = h('form', { className: 'chat', onsubmit: e => { e.preventDefault(); if (text.value.trim()) say(text.value); text.value = ''; } }, log,
  h('div', { className: 'react' }, REACTIONS.map(r => h('button', { type: 'button', ariaLabel: `Reazione ${r}`, onclick: () => say(r, true) }, r))),
  h('div', { className: 'write' }, text, h('button', { className: 'icon', ariaLabel: 'Invia', title: 'Invia' }, icon('send'))));

function line({ from, text, reaction }) {
  if (reaction) {
    // Solo quelle previste: un'altra copia potrebbe mandare qualsiasi testo.
    if (!REACTIONS.includes(text)) return;
    // Sopra i lettori dei siti non si può disegnare: Twitch si fermerebbe.
    if (document.body.classList.contains('embed')) return toast(`${from.name} ${text}`);
    const el = h('b', { style: `right:${8 + Math.random() * 18}%` }, text, h('small', {}, from.name));
    el.onanimationend = () => el.remove();
    $('reactions').append(el);
    // Senza animazioni la fine non arriva.
    setTimeout(() => el.remove(), 4000);
    while ($('reactions').children.length > 20) $('reactions').firstChild.remove();
    return;
  }
  const low = log.scrollHeight - log.scrollTop - log.clientHeight < 40;
  log.append(h('p', { className: from.id === me ? 'mine' : '' }, h('b', {}, from.id === me ? 'Tu' : from.name), ' ', text));
  while (log.children.length > 200) log.firstChild.remove();
  if (low || from.id === me) log.scrollTop = log.scrollHeight;
  if (panel.inert && from.id !== me) { unread++; title(); toast(`${from.name}: ${text.length > 90 ? `${text.slice(0, 90)}…` : text}`); }
}

function title() {
  const with_ = others();
  button.dataset.room = !room.active ? '' : with_.length ? 'on' : 'wait';
  button.querySelector('span').textContent = (!room.active ? 'Guarda insieme' : with_.length === 1 ? `Con ${with_[0].name}` : with_.length ? `In ${people.length}` : host ? 'In attesa' : 'Riconnessione') + (unread ? ` · ${unread} ${unread === 1 ? 'nuovo' : 'nuovi'}` : '');
}

function draw() {
  title();
  button.classList.toggle('on', !panel.inert || room.active);
  const top = title => h('div', { className: 'top' }, h('h2', {}, title), h('button', { className: 'icon', ariaLabel: 'Comprimi', title: 'Comprimi', onclick: () => toggle(false) }, icon('up', 'chev')));
  if (room.active) {
    const typing = chat.contains(document.activeElement) && document.activeElement, alone = !others().length, at = log.scrollTop;
    panel.replaceChildren(...[
      top(!alone ? 'Guardate insieme' : host ? 'Stanza aperta' : 'Riconnessione…'),
      host && h('p', {}, h('small', {}, 'Manda questo invito a chi vuoi, fino a 12 persone. Tieni Opalcast aperto.')),
      host && h('div', { className: 'code' }, h('code', { title: invite }, invite), h('button', { className: 'chip', onclick: copy }, 'Copia')),
      h('div', { className: 'people' }, (people.length ? people : [{ id: me, name: myName() }]).map(p => h('div', { className: 'who' }, h('i', {}, [...p.name][0].toUpperCase()), h('span', {}, p.name), h('small', {}, [p.id === me && 'tu', p.id === 0 && 'ospita'].filter(Boolean).join(', '))))),
      !alone && (canChat ? chat : h('p', {}, h('small', {}, 'Per la chat, chi ospita deve aggiornare Opalcast.'))),
      h('p', {}, h('small', {}, "Pausa, cambio canale e link valgono per tutti. La posizione la decide chi ospita. L'indirizzo del canale va a tutti i presenti: se la tua lista è personale, può contenere le tue credenziali. Opalcast non salva né l'indirizzo né i messaggi: li dimentica quando la stanza si chiude.")),
      h('button', { className: 'btn bad', onclick: leave }, host ? 'Chiudi la stanza' : 'Esci dalla stanza'),
    ].filter(Boolean));
    log.scrollTop = at;
    if (typing) typing.focus();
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
    h('p', {}, h('small', {}, "Il collegamento è diretto: chi ospita e gli ospiti possono vedere l'uno l'indirizzo IP dell'altro. Condividi l'invito solo con chi conosci.")),
  ].filter(Boolean));
}

export const myName = () => prefs.settings.name || 'Ospite';

async function start(work, asHost) {
  if (busy) return;
  busy = true; error = ''; host = asHost; seq = 0; people = []; me = 0; unread = 0; canChat = true;
  log.replaceChildren();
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
  room.active = false; people = []; unread = 0;
  log.replaceChildren(); text.value = '';
  release();
  draw();
  room.onend();
}

const early = [];
window.__TAURI__.event.listen('room', ({ payload }) => room.active ? handle(payload) : busy && early.push(payload));

function handle({ type, data }) {
  if (type === 'people') {
    const before = others(), known = people.length > 0;
    me = data.me; people = data.people; canChat = data.chat;
    const now = others(), came = now.filter(p => !before.some(b => b.id === p.id)), gone = before.filter(p => !now.some(n => n.id === p.id));
    if (!people.length) { if (known) toast('Collegamento perso, riprovo…'); }
    else if (!known && !host) toast(`Sei con ${list(now.map(p => p.name))}`);
    else {
      if (came.length) toast(`${list(came.map(p => p.name))} ${came.length > 1 ? 'sono entrati' : 'è entrato'} nella stanza`);
      if (gone.length) toast(`${list(gone.map(p => p.name))} ${gone.length > 1 ? 'sono usciti' : 'è uscito'}`);
    }
    draw();
  } else if (type === 'line') {
    line(data);
  } else if (type === 'closed') {
    toast(data);
    end();
  } else if (type === 'state') {
    const theirs = data.by !== me && data.seq > seq && data.seq > 1, who = nameOf(data.by);
    const fresh = data.seq > seq && data.seq > 1;
    seq = data.seq;
    if (!data.channel) return;
    if (data.channel.url !== player.channel?.url) {
      const known = room.find(data.channel.url);
      // Se non è nelle mie liste può venire dall'altro, anche da una stanza precedente: solo indirizzi pubblici.
      open(known ?? { ...data.channel, peer: true }, data.playing);
      if (theirs) toast(`${who} ha scelto ${label(data.channel).name}`);
    } else if (data.playing !== player.playing) {
      apply(data.playing);
      if (theirs) toast(`${who} ha ${data.playing ? 'ripreso la visione' : 'messo in pausa'}`);
    } else if (fresh && data.playing && live()) {
      // Un "riproduci" quando si sta già guardando significa "torna in diretta": le versioni vecchie lo ignorano.
      goLive();
      if (theirs) toast(`${who} è tornato in diretta`);
    }
  } else if (type === 'report' && data.seq === seq) follow(data);
}

setInterval(() => {
  const at = room.active && host && others().length && position();
  if (at) invoke('room_report', { report: { ...at, seq } });
}, 1500);

draw();
