import { h, prefs, save } from './core.js';
import { EMOJI } from './emoji.js';

/** Una sola emoji, senza altro testo. */
export const isEmoji = text => /^\p{RGI_Emoji}$/v.test(text);
export const onlyEmoji = text => /^(?:\p{RGI_Emoji}\s*){1,6}$/v.test(text);
/** Mette il tono della pelle (da 1 a 5, 0 nessuno) dopo il primo segno. */
export function toned(emoji, tone) {
  if (!tone) return emoji;
  const [first, ...rest] = [...emoji];
  return first + String.fromCodePoint(0x1F3FA + tone) + rest.join('').replace(/^\uFE0F/, '');
}
const plain = text => text.toLowerCase().normalize('NFD').replace(/\p{M}/gu, '');

/** Pannello con tutte le emoji. Si costruisce alla prima apertura. */
export function picker(onpick, onclose) {
  const box = h('div', { className: 'picker', hidden: true, role: 'group', ariaLabel: 'Tutte le emoji' });
  let fixed = [], recent;

  function pick(b) {
    const emoji = b.textContent;
    prefs.emoji = [emoji, ...prefs.emoji.filter(e => e !== emoji)].slice(0, 16);
    save();
    onpick(emoji);
  }
  const make = (emoji, name) => h('button', { type: 'button', tabIndex: -1, title: name, ariaLabel: name }, emoji);
  const drawRecent = () => {
    recent.hidden = !prefs.emoji.length;
    recent.lastChild.replaceChildren(...prefs.emoji.map(e => make(e, fixed.find(f => f.emoji === e)?.name ?? 'Emoji')));
  };

  function build() {
    const section = (title, kids) => h('section', { ariaLabel: title }, h('h3', {}, title), h('div', {}, kids));
    recent = section('Usate di recente', []);
    const groups = EMOJI.map(([, title, text]) => section(title, text.split('\n').map(line => {
      const [sign, name, words] = line.split('|'), skin = sign.endsWith('*'), emoji = skin ? sign.slice(0, -1) : sign;
      const el = make(skin ? toned(emoji, prefs.tone) : emoji, name);
      fixed.push({ el, emoji, name, skin, words: plain(`${name} ${words}`) });
      return el;
    })));
    const none = h('p', { hidden: true }, 'Nessuna emoji con questo nome.');
    const all = h('div', { className: 'all', onclick: e => { const b = e.target.closest('button'); if (b) pick(b); } }, recent, groups, none);
    const search = h('input', { className: 'field', type: 'search', placeholder: 'Cerca: cuore, pizza, festa…', ariaLabel: 'Cerca una emoji', spellcheck: false, autocomplete: 'off', oninput: () => {
      const want = plain(search.value).split(/\s+/).filter(Boolean);
      for (const f of fixed) f.el.hidden = !want.every(w => f.words.includes(w));
      for (const g of groups) g.hidden = !g.querySelector('button:not([hidden])');
      recent.hidden = want.length > 0 || !prefs.emoji.length;
      none.hidden = groups.some(g => !g.hidden);
      all.scrollTop = 0;
    } });
    const tone = h('button', { type: 'button', className: 'icon', title: 'Tono della pelle', ariaLabel: 'Tono della pelle', onclick: () => {
      prefs.tone = (prefs.tone + 1) % 6;
      save();
      tone.textContent = toned('✋', prefs.tone);
      for (const f of fixed) if (f.skin) f.el.textContent = toned(f.emoji, prefs.tone);
    } }, toned('✋', prefs.tone));
    const tabs = h('div', { className: 'cats' }, EMOJI.map(([sign, title], i) => h('button', { type: 'button', title, ariaLabel: title, onclick: () => {
      if (search.value) { search.value = ''; search.oninput(); }
      all.scrollTop = groups[i].offsetTop;
    } }, sign)));
    box.append(h('div', { className: 'find' }, search, tone), tabs, all);
    box.onkeydown = e => {
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); return onclose(); }
      const here = [...all.querySelectorAll('button')].filter(b => b.offsetParent), at = here.indexOf(document.activeElement);
      if (e.key === 'Enter' && e.target === search) {
        // Invio qui sceglie la prima trovata: non deve spedire il messaggio.
        e.preventDefault();
        if (search.value.trim() && here[0]) pick(here[0]);
        return;
      }
      const by = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: 8, ArrowUp: -8 }[e.key];
      if (!by || (at < 0 && e.key !== 'ArrowDown') || (at < 0 && e.target !== search)) return;
      e.preventDefault(); e.stopPropagation();
      if (at < 0) here[0]?.focus();
      else if (at + by < 0) search.focus();
      else here[Math.min(at + by, here.length - 1)].focus();
    };
    box.open = () => { drawRecent(); search.value = ''; search.oninput(); search.focus(); };
  }

  return { box, show(on) {
    if (on && !fixed.length) build();
    box.hidden = !on;
    if (on) box.open();
  } };
}
