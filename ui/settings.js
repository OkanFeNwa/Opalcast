import { $, boot, defaults, h, icon, invoke, prefs, save, toast } from './core.js';
import { parseLinks } from './names.js';
import { limitQuality } from './player.js';
import { rec } from './record.js';

const win = window.__TAURI__.window.getCurrentWindow();
const box = $('settings');
const s = prefs.settings;
export const lists = { all: boot.lists, onchange() {}, /** Riscarica la guida e dice quanti canali ce l'hanno. */ async onguide() { return 0; } };
let tab = 'Liste';

export function applySettings() {
  const root = document.documentElement;
  root.style.setProperty('--glass', s.glass / 100);
  root.dataset.accent = s.accent;
  root.classList.toggle('still', !s.motion);
  win.setAlwaysOnTop(s.onTop);
}
const change = (key, value) => { s[key] = value; save(); applySettings(); if (key === 'quality') limitQuality(); };

export function setLists(all) {
  lists.all = all;
  lists.onchange();
  if (!box.open) return;
  // Nella pagina delle liste si rifà solo la tabella: il resto, anche un link a metà, resta com'è.
  if (tab === 'Liste') drawLists(); else draw();
}
const act = (cmd, args) => invoke(cmd, args).then(all => { if (all) setLists(all); return all; });

const opt = (title, hint, ...control) => h('div', { className: 'opt' }, h('div', {}, title, hint && h('small', {}, hint)), ...control);
const sw = (key, title, hint) => opt(title, hint, h('input', { type: 'checkbox', className: 'sw', role: 'switch', ariaLabel: title, checked: s[key], onchange: e => change(key, e.target.checked) }));
const seg = (key, title, hint, choices) => opt(title, hint, h('div', { className: 'seg', role: 'group', ariaLabel: title }, Object.entries(choices).map(([text, value]) => h('button', { className: 'chip' + (s[key] === value ? ' on' : ''), ariaPressed: s[key] === value, onclick: () => { change(key, value); draw(); } }, text))));
const button = (text, onclick, cls = '') => h('button', { className: 'btn ' + cls, onclick }, text);

/** Le azioni che cancellano dati chiedono un secondo clic. */
function sure(text, work, b = h('button', { className: 'btn bad' }, text)) {
  const kids = [...b.childNodes];
  b.onclick = () => {
    if (b.dataset.sure) return work();
    b.dataset.sure = 1; b.replaceChildren('Confermi?');
    setTimeout(() => { delete b.dataset.sure; b.replaceChildren(...kids); }, 3000);
  };
  return b;
}

let found = null, downloading = null;
const download = () => downloading ??= invoke('check_update', { download: true }).catch(e => { downloading = null; throw e; });
async function update() {
  if (rec.on) return toast('Ferma prima la registrazione');
  const b = $('update'), text = b.textContent;
  b.disabled = true; b.textContent = 'Scarico…';
  try { await download(); await invoke('install_update'); } catch (e) { toast(e); }
  b.disabled = false; b.textContent = text;
}
$('update').onclick = update;
/** Cerca un aggiornamento e lo segnala in alto. Se sono automatici lo scarica anche, in sottofondo. */
export async function checkUpdate() {
  const version = await invoke('check_update', { download: false });
  if (version && version !== found) {
    found = version;
    downloading = null;
    $('update').hidden = false;
    $('update').textContent = `Aggiorna alla ${version}`;
    $('update').title = 'Opalcast si riavvia e si aggiorna';
    toast(`È disponibile Opalcast ${version}`);
    if (box.open) draw();
  }
  // Se il download fallisce si riprova al prossimo controllo o con il pulsante.
  if (version && s.autoUpdate) download().catch(() => {});
  return version;
}

const ago = ms => ms ? new Date(ms).toLocaleString('it', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' }) : 'mai';

const day = ms => ms ? new Date(ms).toLocaleDateString('it', { day: 'numeric', month: 'short', year: 'numeric' }) : '—';
const COLUMNS = { name: 'Nome', count: 'Canali', updated: 'Aggiornata', added: 'Aggiunta' };
/** Resta lo stesso elemento, così aggiornarlo non ripete l'animazione della pagina. */
const table = h('div');
const drawLists = () => table.replaceChildren(lists.all.length ? listTable() : h('p', { className: 'note' }, 'Nessuna lista. Aggiungi un link o un file .m3u.'));

/** Toglie solo la riga della lista: lei esce di lato, quelle sotto salgono. */
async function removeList(id, row) {
  await invoke('remove_list', { id });
  row.inert = true;
  row.classList.add('gone');
  // Con le animazioni spente non ce n'è nessuna da aspettare.
  await Promise.allSettled(row.getAnimations().map(a => a.finished));
  lists.all = lists.all.filter(l => l.id !== id);
  const below = [...row.parentNode?.children ?? []].slice(row.rowIndex), height = row.offsetHeight;
  row.remove();
  for (const r of below) {
    r.classList.remove('up');
    r.style.setProperty('--h', `${height}px`);
    r.offsetWidth;
    r.classList.add('up');
  }
  lists.onchange();
  if (!lists.all.length) drawLists();
}

function listTable() {
  const sort = prefs.listSort, rows = [...lists.all];
  if (sort) rows.sort((a, b) => sort.dir * (sort.by === 'name' ? a.name.localeCompare(b.name, 'it') : a[sort.by] - b[sort.by]));
  const head = Object.entries(COLUMNS).map(([by, text]) => h('th', { scope: 'col', 'aria-sort': sort?.by === by ? sort.dir > 0 ? 'ascending' : 'descending' : null }, h('button', { title: `Ordina per ${text.toLowerCase()}`, onclick: () => {
    // I nomi partono dalla A, numeri e date dal più alto.
    prefs.listSort = { by, dir: sort?.by === by ? -sort.dir : by === 'name' ? 1 : -1 };
    save(); drawLists();
  } }, text, icon('up'))));
  return h('table', {}, h('colgroup', {}, h('col'), ...['72px', '118px', '104px', '156px'].map(width => h('col', { style: `width:${width}` }))),
    h('thead', {}, h('tr', {}, head, h('th', { scope: 'col', ariaLabel: 'Azioni' }))),
    h('tbody', {}, rows.map(l => {
      const again = h('button', { className: 'icon', ariaLabel: `Aggiorna ${l.name}`, title: 'Aggiorna', onclick: async () => {
        again.disabled = true;
        try { await act('refresh_list', { id: l.id }); toast(`${l.name}: aggiornata`); } catch (e) { toast(`${l.name}: ${e}`); again.disabled = false; }
      } }, icon('again'));
      const name = h('input', { className: 'name', value: l.name, ariaLabel: `Nome della lista ${l.name}`, maxLength: 40, spellcheck: false,
        onchange: () => name.value.trim() ? act('rename_list', { id: l.id, name: name.value }).catch(toast) : name.value = l.name,
        onkeydown: e => {
          if (e.key === 'Enter') name.blur();
          // Esc annulla la modifica senza chiudere le impostazioni.
          if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); name.value = l.name; name.blur(); }
        } });
      const line = h('tr', { className: l.enabled ? '' : 'off' }, h('td', { title: `${l.name}\n${l.source}` }, name), h('td', {}, l.count.toLocaleString('it')), h('td', {}, ago(l.updated)), h('td', {}, day(l.added)),
        h('td', {}, h('div', { className: 'acts' }, h('button', { className: 'icon', ariaLabel: `Rinomina ${l.name}`, title: 'Rinomina', onclick: () => name.select() }, icon('pen')), again,
          sure('', () => removeList(l.id, line).catch(toast), h('button', { className: 'icon', ariaLabel: `Rimuovi ${l.name}`, title: 'Rimuovi' }, icon('x'))),
          h('input', { type: 'checkbox', className: 'sw', role: 'switch', ariaLabel: `Mostra ${l.name}`, checked: l.enabled, onchange: e => act('enable_list', { id: l.id, enabled: e.target.checked }).catch(toast) }))));
      return line;
    })));
}

/** Più link incollati insieme diventano più liste. */
async function addAll(found) {
  toast(`Aggiungo ${found.length} liste…`);
  const bad = [], before = lists.all.length;
  // Una alla volta: l'ordine decide quale fonte viene prima.
  for (const l of found) await invoke('add_list', l).catch(e => bad.push(`${l.name || l.url}: ${e}`));
  setLists((await invoke('boot')).lists);
  const added = lists.all.length - before, known = found.length - bad.length - added;
  toast(`${added} liste aggiunte su ${found.length}${known ? `, ${known} c'erano già: ora hanno il nome incollato` : ''}`);
  if (bad.length) toast(bad.length > 2 ? `${bad.slice(0, 2).join(' · ')} e altre ${bad.length - 2}` : bad.join(' · '));
}

async function importData() {
  const got = await invoke('import_data');
  if (!got) return;
  const have = new Set(prefs.favorites.map(c => c.url)), fresh = got.favorites.filter(c => !have.has(c.url));
  prefs.favorites.push(...fresh);
  save();
  setLists(got.lists);
  toast(`Importati: ${got.added} liste e ${fresh.length} preferiti`);
  if (got.failed.length) toast(got.failed.slice(0, 2).join(' · ') + (got.failed.length > 2 ? ` e altre ${got.failed.length - 2}` : ''));
}

const panes = {
  Liste() {
    const url = h('input', { className: 'field', placeholder: 'Link della lista (https://…), anche più di uno', ariaLabel: 'Link della lista', spellcheck: false, onpaste: e => {
      const found = parseLinks(e.clipboardData.getData('text'));
      if (found.length < 2 && !found[0]?.name) return;
      e.preventDefault();
      if (found.length > 1) return void addAll(found);
      url.value = found[0].url; name.value = found[0].name;
    } });
    const name = h('input', { className: 'field', placeholder: 'Nome (facoltativo)', ariaLabel: 'Nome della lista', maxLength: 40 });
    const run = async (btn, cmd, args) => {
      btn.disabled = true;
      const before = lists.all.length;
      try { if (await act(cmd, args)) url.value = name.value = '', toast(lists.all.length > before ? 'Lista aggiunta' : "Questa lista c'era già: ora ha il nome che hai scritto"); } catch (e) { toast(e); }
      btn.disabled = false;
    };
    const go = button('Aggiungi', () => run(go, 'add_list', { url: url.value, name: name.value }), 'main');
    const file = button('Da file…', () => run(file, 'add_file', { name: name.value }));
    const again = button('Aggiorna', async () => {
      again.disabled = true; again.textContent = 'Scarico…';
      try { toast(`Guida TV: programma in onda per ${(await lists.onguide()).toLocaleString('it')} canali`); } catch (e) { toast(e); }
      again.disabled = false; again.textContent = 'Aggiorna';
    });
    drawLists();
    // Con le graffe: un gestore che restituisce false blocca il tasto.
    url.onkeydown = name.onkeydown = e => { if (e.key === 'Enter') go.click(); };
    return [
      sw('autoRefresh', "Aggiorna le liste all'avvio", 'Gli indirizzi dei canali cambiano spesso.'),
      h('div', { className: 'add' }, url, name, go, file),
      table,
      opt('Guida TV', 'Quasi tutte le liste indicano la propria. Qui puoi aggiungerne una (XMLTV).', h('input', { className: 'field', value: s.epg, placeholder: 'https://… (facoltativo)', ariaLabel: 'Link della guida TV', spellcheck: false, onchange: e => change('epg', e.target.value.trim()) }), again),
    ];
  },
  Riproduzione: () => [
    sw('resume', "Riprendi l'ultimo canale all'avvio"),
    seg('buffer', 'Memoria di riserva', 'Più alta riduce i blocchi ma aumenta il ritardo. Vale dal prossimo canale.', { Bassa: 'basso', Normale: 'normal', Alta: 'alto' }),
    seg('quality', 'Qualità massima', 'Limitala se la connessione è lenta.', { Auto: 0, '1080p': 1080, '720p': 720, '480p': 480 }),
    sw('subs', 'Sottotitoli', 'Quando il canale li trasmette. Vale dal prossimo canale.'),
    opt('Registrazioni', 'Si salvano nella cartella Video, una alla volta. Usano un secondo collegamento: alcuni abbonamenti ne permettono uno solo.', button('Apri', () => invoke('open_link', { what: 'records' }).catch(toast))),
    opt('VLC', boot.vlc ? 'Trovato: puoi aprirci i canali che qui non funzionano.' : 'Non trovato: serve per i canali con formati più vecchi.', !boot.vlc && button('Scarica', () => invoke('open_link', { what: 'vlc' }))),
  ],
  Aspetto() {
    const range = h('input', { type: 'range', min: 20, max: 100, value: s.glass, ariaLabel: 'Intensità del vetro', style: `--v:${(s.glass - 20) / .8}%`, oninput: e => { change('glass', +e.target.value); percent.value = `${s.glass}%`; e.target.style.setProperty('--v', `${(s.glass - 20) / .8}%`); } });
    const percent = h('output', {}, `${s.glass}%`);
    return [
      opt('Intensità del vetro', 'A sinistra più trasparente, a destra più leggibile.', range, percent),
      opt('Colore', '', h('div', { className: 'seg', role: 'group', ariaLabel: 'Colore' }, Object.entries({ lavanda: '#CFC4FF', rosa: '#F7B9D2', azzurro: '#B5DAFF', menta: '#B4EBCF' }).map(([name, c]) => h('button', { className: 'sample' + (s.accent === name ? ' on' : ''), style: `background:${c}`, ariaLabel: name, title: name, ariaPressed: s.accent === name, onclick: () => { change('accent', name); draw(); } })))),
      sw('motion', 'Animazioni', 'Seguono comunque la preferenza di Windows.'),
      sw('onTop', 'Sempre in primo piano', 'Tiene Opalcast sopra le altre finestre.'),
    ];
  },
  Stanza: () => [
    opt('Il tuo nome', "Lo vedono gli altri nella stanza.", h('input', { className: 'field', value: s.name, placeholder: 'Ospite', ariaLabel: 'Il tuo nome', maxLength: 24, onchange: e => change('name', e.target.value.trim()) })),
    h('p', { style: 'margin-top:12px' }, h('small', {}, "Il collegamento è diretto e cifrato. Passano solo comandi, messaggi, posizione e indirizzo del canale: ognuno riceve il video dalla propria connessione.")),
  ],
  Scorciatoie: () => Object.entries({ 'Pausa o riprendi': 'Spazio', 'Schermo intero': 'F', 'Mini player': 'P', 'Riempi la finestra': 'T', 'Esci da schermo intero o finestra piena': 'Esc', 'Mostra o nascondi il menù': 'L', Muto: 'M', 'Torna in diretta': 'D', 'Avanti o indietro nel video': '← →', Volume: '↑ ↓', 'Canale precedente o successivo': 'Pag↑ Pag↓', 'Aggiungi ai preferiti': 'S', Registra: 'R', 'Guarda insieme': 'G', Cerca: 'Ctrl+F', Impostazioni: 'Ctrl+,' }).map(([what, key]) => opt(what, '', h('kbd', {}, key))),
  Dati() {
    const load = button('Importa…', async () => {
      load.disabled = true;
      try { await importData(); } catch (e) { toast(e); }
      load.disabled = false;
    });
    return [
    opt('Recenti', `${prefs.recents.length} canali`, sure('Svuota', () => { prefs.recents = []; save(); lists.onchange(); draw(); })),
    opt('Preferiti', `${prefs.favorites.length} canali`, sure('Svuota', () => { prefs.favorites = []; save(); lists.onchange(); draw(); })),
    opt('Impostazioni', 'Liste e preferiti restano.', sure('Ripristina', () => { Object.assign(s, defaults, { name: s.name }); save(); applySettings(); limitQuality(); draw(); })),
    opt('Esporta liste e preferiti', 'Per portarli su un altro PC. Il file contiene i link delle liste: se hanno le tue credenziali, non condividerlo.', button('Esporta…', () => invoke('export_data', { favorites: prefs.favorites }).then(done => done && toast('Esportazione salvata'), toast))),
    opt('Importa', 'Aggiunge quello che manca, senza togliere niente.', load),
    opt('Cartella dei dati', 'Liste e preferenze restano solo su questo PC.', button('Apri', () => invoke('open_link', { what: 'data' }).catch(toast))),
    ];
  },
  Informazioni() {
    const check = button('Controlla ora', async () => {
      check.disabled = true;
      try { if (!await checkUpdate()) toast('Hai già la versione più recente'); } catch (e) { toast(e); }
      check.disabled = false;
    });
    return [
      opt('Opalcast', `Versione ${boot.version}`, button('Pagina del progetto', () => invoke('open_link', { what: 'repo' }).catch(toast))),
      sw('autoUpdate', 'Aggiornamenti automatici', 'Opalcast li scarica da GitHub e li installa quando lo chiudi. Se li spegni ti avvisa soltanto.'),
      opt('Aggiornamento', found ? `È disponibile la versione ${found}.` : '', found ? button('Aggiorna ora', update, 'main') : check),
      h('p', { style: 'margin-top:12px' }, h('small', {}, 'Opalcast riproduce le liste che aggiungi e non contiene canali. Usa solo trasmissioni autorizzate. Video: hls.js e mpegts.js (Apache 2.0). Stanza: iroh (MIT/Apache 2.0).')),
    ];
  },
};

function draw() {
  box.replaceChildren(
    h('div', { className: 'tabs' }, h('h2', {}, 'Impostazioni'), Object.keys(panes).map(name => h('button', { className: name === tab ? 'on' : '', ariaCurrent: name === tab ? 'page' : null, onclick: () => { tab = name; draw(); } }, name))),
    h('div', { className: 'pane' }, h('div', { className: 'head' }, h('h2', {}, tab), h('button', { className: 'icon', ariaLabel: 'Chiudi', onclick: () => box.close() }, icon('x'))), panes[tab]().filter(Boolean)));
}

export function openSettings(name = tab) {
  tab = name;
  draw();
  if (!box.open) box.showModal();
}
// Con le graffe: restituire false annullerebbe i clic sugli interruttori.
box.onclick = e => { if (e.target === box) box.close(); };
$('open-settings').onclick = () => openSettings();
