import { sameKey } from './names.js';

const show = type => new Intl.DisplayNames('it', { type, fallback: 'none' });
const REGIONS = show('region'), LANGUAGES = show('language');
const upper = text => text[0].toUpperCase() + text.slice(1);
const quiet = (names, code) => { try { return names.of(code); } catch { return undefined; } };

/** Sigla di un paese vero. Quella di Tuvalu negli elenchi vuol dire "televisione". */
function region(code) {
  const c = code.trim().toUpperCase();
  return /^[A-Z]{2}$/.test(c) && !['TV', 'EU', 'UN', 'XX', 'ZZ'].includes(c) && quiet(REGIONS, c) ? c === 'UK' ? 'GB' : c : '';
}
export const countryName = code => quiet(REGIONS, code) ?? code;
export const languageName = code => upper(quiet(LANGUAGES, code) ?? code);

const words = text => ` ${text.toLowerCase().normalize('NFD').replace(/\p{M}/gu, '').replace(/[^a-z]+/g, ' ')} `;
/** Nomi dei paesi e delle lingue, in italiano e in inglese, per riconoscerli in un testo. */
const WORDS = [], TONGUES = new Map();
const english = { region: new Intl.DisplayNames('en', { type: 'region', fallback: 'none' }), language: new Intl.DisplayNames('en', { type: 'language', fallback: 'none' }) };
const AZ = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ';
for (const a of AZ) for (const b of AZ) {
  const code = region(a + b), low = (a + b).toLowerCase();
  if (code === a + b) for (const name of [REGIONS.of(code), english.region.of(code)]) WORDS.push([words(name), code]);
  for (const names of [LANGUAGES, english.language]) { const name = quiet(names, low); if (name) TONGUES.set(words(name).trim(), low); }
}
for (const [name, code] of [['usa', 'US'], ['america', 'US'], ['uk', 'GB'], ['inghilterra', 'GB'], ['corea', 'KR'], ['korea', 'KR'], ['hong kong', 'HK'], ['taiwan', 'TW'], ['china', 'CN']]) WORDS.push([` ${name} `, code]);

function language(text) {
  const t = text.trim();
  if (/^[a-z]{2,3}$/i.test(t)) { const [code] = Intl.getCanonicalLocales(t); if (quiet(LANGUAGES, code)) return code; }
  return TONGUES.get(words(t).trim()) ?? '';
}
/** La lingua più parlata in un paese. */
const spoken = code => new Intl.Locale(`und-${code}`).maximize().language;

/** Paese e lingua di una lista, dal nome che le ha dato l'utente o dal suo indirizzo. */
export function listPlace({ name, source }) {
  const find = text => WORDS.find(([w]) => words(text).includes(w))?.[1] ?? '';
  const web = /^https?:/i.test(source), path = web ? source.replace(/^https?:\/\/[^/]+/i, '').replace(/[?#].*$/, '') : '';
  const code = /\/countries\/([a-z]{2})\b/i.exec(path)?.[1] ?? /[/_-]([a-z]{2})\.m3u8?$/i.exec(path)?.[1] ?? '';
  const tongue = /\/languages\/([a-z]{3})\b/i.exec(path)?.[1] ?? '';
  return { country: tongue ? '' : region(code) || find(name) || find(path), language: tongue && language(tongue) };
}

/** Paesi e lingue di un canale: prima quello che dichiara, poi quello che si sa delle sue liste. */
export function placesOf(ch, places) {
  const from = (ch.lists ?? []).map(id => places.get(id)).filter(Boolean);
  let countries = (ch.country ?? '').split(/[;,\s]+/).map(region).filter(Boolean);
  if (!countries.length) countries = [region(/\.([a-z]{2})(?:@.*)?$/i.exec(ch.tvg ?? '')?.[1] ?? '') || from.find(p => p.country)?.country].filter(Boolean);
  let languages = (ch.language ?? '').split(/[;,]/).map(language).filter(Boolean);
  if (!languages.length) languages = from.map(p => p.language).filter(Boolean);
  if (!languages.length) languages = countries.map(spoken);
  return { countries, languages: [...new Set(languages)] };
}

/** Canali più conosciuti, in ordine. Le liste non dicono quanto sono visti: è una scelta fatta a mano. */
const POPULAR = new Map(`Rai 1,Rai 2,Rai 3,Rete 4,Canale 5,Italia 1,La7,TV8,Nove,20 Mediaset,Rai 4,Rai 5,Rai Movie,Rai Premium,Rai News 24,Sky TG24,TGCOM24,Iris,Cielo,Real Time,DMAX,Focus,Giallo,Italia 2,La5,Cine34,Top Crime,Mediaset Extra,La7 Cinema,Food Network,TV2000,Rai Sport,Rai Storia,Rai Gulp,Rai Yoyo,Boing,Cartoonito,Super!,Sportitalia,Radio Italia TV,Deejay TV,RTL 102.5,ABC,CBS,NBC,FOX,PBS,The CW,CNN,CNN International,FOX News,FOX News Channel,MSNBC,ABC News,ABC News Live,CBS News,CBS News 24/7,NBC News,NBC News NOW,LiveNOW from FOX,Bloomberg TV,Bloomberg Television,CNBC,ESPN,CBS Sports HQ,FOX Sports 1,TNT,TBS,USA Network,AMC,HBO,Comedy Central,Discovery Channel,History,National Geographic,MTV,Nickelodeon,Cartoon Network,Disney Channel,Hallmark Channel,The Weather Channel,WeatherNation,Court TV,Pluto TV Movies,Red Bull TV,NASA TV,BBC One,BBC Two,ITV,ITV1,Channel 4,Channel 5,Film4,E4,BBC News,BBC World News,Sky News,GB News,CBBC,CBeebies,CBC,CBC News,CTV,CTV News,Global,CityNews Toronto,ABC TV,Seven,Nine,Channel 9,Network 10,SBS,RTE One,TVNZ 1,Three,Al Jazeera,Al Jazeera English,France 24,France 24 English,DW,DW English,Euronews,Euronews Italian,Euronews Italiano,Euronews English,NHK World-Japan,NHK総合 (東京),日テレ,テレビ朝日,TBS,テレビ東京,TV Tokyo,フジテレビ,Fuji TV,Animax,KBS World,KBS 1TV,MBC,SBS TV,YTN,Arirang,Arirang TV,CGTN,CCTV-1,TVBS News,CNA,NDTV 24x7,Aaj Tak,India Today,Republic TV,WION,DD National,Zee TV,Star Plus,Thai PBS,VTV1,VTV3,TVRI,RCTI,Trans TV,Trans7`.split(',').map((name, i) => [sameKey(name), i]));
export const fame = ch => POPULAR.get(sameKey(ch.name)) ?? -1;
