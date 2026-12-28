import { invoke, prefs } from './core.js';
import { sameKey } from './names.js';

let shows = new Map();
/** Carica i programmi. load: scarica la guida se manca o è vecchia. */
export async function loadGuide(load = true, force = false) {
  const found = new Map();
  for (const e of await invoke('guide', { extra: prefs.settings.epg, load, force })) {
    // Il codice è sicuro; il nome serve per i canali che non ce l'hanno e non deve coprirne un altro.
    found.set(`#${e.id}`, e.shows);
    for (const name of e.names) if (!found.has(sameKey(name))) found.set(sameKey(name), e.shows);
  }
  shows = found;
}

/** Programmi non ancora finiti di un canale; `all` sono le sue fonti. */
export function programs(all) {
  const found = all.map(c => c.tvg && shows.get(`#${c.tvg.toLowerCase()}`)).find(Boolean) ?? all.map(c => shows.get(sameKey(c.name))).find(Boolean) ?? [];
  return found.filter(s => s.stop > Date.now());
}
/** Cosa c'è in onda e cosa viene dopo. */
export function onAir(all) {
  const list = programs(all), now = list[0]?.start <= Date.now() ? list[0] : null;
  return { now, next: list[now ? 1 : 0] ?? null };
}
export const hour = ms => new Date(ms).toLocaleTimeString('it', { hour: '2-digit', minute: '2-digit' });
