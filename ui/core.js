const { invoke } = window.__TAURI__.core;
export { invoke };
export const $ = id => document.getElementById(id);

/** Crea un elemento. Il testo passa sempre da nodi di testo: i dati delle liste non sono fidati. */
export function h(tag, props = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k in el && k !== 'list') el[k] = v;
    else if (v != null && v !== false) el.setAttribute(k, v);
  }
  el.append(...kids.flat().filter(k => k != null && k !== false));
  return el;
}

export function icon(name, cls) {
  const ns = 'http://www.w3.org/2000/svg', svg = document.createElementNS(ns, 'svg'), use = document.createElementNS(ns, 'use');
  use.setAttribute('href', '#i-' + name);
  if (cls) svg.setAttribute('class', cls);
  svg.append(use);
  return svg;
}

export function toast(text) {
  const el = h('div', { className: 'toast glass' }, text);
  $('toasts').append(el);
  while ($('toasts').children.length > 3) $('toasts').firstChild.remove();
  setTimeout(() => { el.classList.add('out'); setTimeout(() => el.remove(), 320); }, 3200);
}

export const boot = await invoke('boot');
export const defaults = { resume: true, autoRefresh: true, autoUpdate: true, buffer: 'normal', quality: 0, subs: false, glass: 55, accent: 'lavanda', motion: true, onTop: false, name: '', epg: '' };
export const prefs = { volume: 0.8, muted: false, favorites: [], recents: [], last: null, narrow: false, sources: {}, dead: {}, listSort: null, by: 'category', mini: null, queue: [], emoji: [], tone: 0, reactions: ['👍', '❤️', '😂', '😮', '😢', '🔥'], ...boot.prefs };
prefs.settings = { ...defaults, ...prefs.settings };

let timer;
export function save() {
  clearTimeout(timer);
  timer = setTimeout(() => invoke('save_prefs', { prefs }).catch(toast), 250);
}

/** "Canale (720p) [Geo-blocked]" -> nome pulito ed etichetta breve. */
export function label(ch) {
  const tags = [];
  const name = ch.name.replace(/\s*[([](\d{3,4}p|Geo-blocked|Not 24\/7)[)\]]/gi, (_, t) => (tags.push(t), '')).trim();
  const geo = tags.some(t => /geo/i.test(t)), part = tags.some(t => /24/.test(t));
  return { name: name || ch.name, tag: geo ? 'geo' : part ? 'a orari' : tags[0] ?? '', hint: geo ? 'Bloccato in alcuni paesi' : part ? 'Non trasmette sempre' : '' };
}

export function logo(ch) {
  const initials = label(ch).name.split(/\s+/).slice(0, 2).map(w => w[0]).join('').toUpperCase();
  const box = h('i', { className: 'logo', style: 'font-style:normal' });
  if (!ch.logo) { box.textContent = initials; return box; }
  box.append(h('img', { src: /^http:/i.test(ch.logo) ? `${boot.proxy}?${new URLSearchParams({ u: ch.logo })}` : ch.logo, alt: '', loading: 'lazy', referrerPolicy: 'no-referrer', onerror: () => box.replaceChildren(initials) }));
  return box;
}
