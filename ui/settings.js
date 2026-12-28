import { $, boot, defaults, h, icon, invoke, prefs, save, toast } from './core.js';
import { limitQuality } from './player.js';

const win = window.__TAURI__.window.getCurrentWindow();
const box = $('settings');
const s = prefs.settings;
export const lists = { all: boot.lists, onchange() {} };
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
  if (box.open) draw();
}
const act = (cmd, args) => invoke(cmd, args).then(all => { if (all) setLists(all); return all; });

const opt = (title, hint, ...control) => h('div', { className: 'opt' }, h('div', {}, title, hint && h('small', {}, hint)), ...control);
const sw = (key, title, hint) => opt(title, hint, h('input', { type: 'checkbox', className: 'sw', role: 'switch', ariaLabel: title, checked: s[key], onchange: e => change(key, e.target.checked) }));
const seg = (key, title, hint, choices) => opt(title, hint, h('div', { className: 'seg', role: 'group', ariaLabel: title }, Object.entries(choices).map(([text, value]) => h('button', { className: 'chip' + (s[key] === value ? ' on' : ''), ariaPressed: s[key] === value, onclick: () => { change(key, value); draw(); } }, text))));
const button = (text, onclick, cls = '') => h('button', { className: 'btn ' + cls, onclick }, text);

/** Le azioni che cancellano dati chiedono un secondo clic. */
function sure(text, work) {
  const b = button(text, () => {
    if (b.dataset.sure) return work();
    b.dataset.sure = 1; b.textContent = 'Confermi?';
    setTimeout(() => { delete b.dataset.sure; b.textContent = text; }, 3000);
  }, 'bad');
  return b;
}

let ready = null;
const restart = () => invoke('install_update').catch(toast);
/** Cerca un aggiornamento. Quando è pronto lo dice anche il pulsante in alto. */
export async function checkUpdate() {
  const version = await invoke('check_update');
  if (version && version !== ready) {
    ready = version;
    $('update').hidden = false;
    $('update').textContent = 'Riavvia e aggiorna';
    $('update').title = `Opalcast ${version} è pronto`;
    $('update').onclick = restart;
    toast(`Opalcast ${version} è pronto${s.autoUpdate ? ': si installa quando chiudi' : ''}`);
    if (box.open) draw();
  }
  return version;
}

const ago = ms => ms ? new Date(ms).toLocaleString('it', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' }) : 'mai';

const panes = {
  Liste() {
    const url = h('input', { className: 'field', placeholder: 'Link della lista (https://…)', ariaLabel: 'Link della lista', spellcheck: false });
    const name = h('input', { className: 'field', placeholder: 'Nome (facoltativo)', ariaLabel: 'Nome della lista', maxLength: 40 });
    const run = async (btn, cmd, args) => {
      btn.disabled = true;
      try { if (await act(cmd, args)) toast('Lista aggiunta'); } catch (e) { toast(e); }
      btn.disabled = false;
    };
    const go = button('Aggiungi', () => run(go, 'add_list', { url: url.value, name: name.value }), 'main');
    const file = button('Da file…', () => run(file, 'add_file', { name: name.value }));
    url.onkeydown = name.onkeydown = e => e.key === 'Enter' && go.click();
    return [
      h('div', { className: 'add' }, url, name, go, file),
      ...lists.all.map(l => {
        const again = button('Aggiorna', async () => {
          again.disabled = true;
          try { await act('refresh_list', { id: l.id }); toast(`${l.name}: aggiornata`); } catch (e) { toast(`${l.name}: ${e}`); again.disabled = false; }
        });
        return opt(l.name, `${l.count.toLocaleString('it')} canali · aggiornata ${ago(l.updated)}`, again,
          sure('Rimuovi', () => act('remove_list', { id: l.id }).catch(toast)),
          h('input', { type: 'checkbox', className: 'sw', role: 'switch', ariaLabel: `Mostra ${l.name}`, checked: l.enabled, onchange: e => act('enable_list', { id: l.id, enabled: e.target.checked }).catch(toast) }));
      }),
      !lists.all.length && h('p', { className: 'note' }, 'Nessuna lista. Aggiungi un link o un file .m3u.'),
      sw('autoRefresh', "Aggiorna le liste all'avvio", 'Gli indirizzi dei canali cambiano spesso.'),
    ];
  },
  Riproduzione: () => [
    sw('resume', "Riprendi l'ultimo canale all'avvio"),
    seg('buffer', 'Memoria di riserva', 'Più alta riduce i blocchi ma aumenta il ritardo. Vale dal prossimo canale.', { Bassa: 'basso', Normale: 'normal', Alta: 'alto' }),
    seg('quality', 'Qualità massima', 'Limitala se la connessione è lenta.', { Auto: 0, '1080p': 1080, '720p': 720, '480p': 480 }),
    sw('subs', 'Sottotitoli', 'Quando il canale li trasmette. Vale dal prossimo canale.'),
    opt('VLC', boot.vlc ? 'Trovato: puoi aprirci i canali che qui non funzionano.' : 'Non trovato: serve per i canali con formati più vecchi.', !boot.vlc && button('Scarica', () => invoke('open_link', { what: 'vlc' }))),
  ],
  Aspetto() {
    const range = h('input', { type: 'range', min: 20, max: 100, value: s.glass, ariaLabel: 'Intensità del vetro', style: `--v:${(s.glass - 20) / .8}%`, oninput: e => { change('glass', +e.target.value); e.target.style.setProperty('--v', `${(s.glass - 20) / .8}%`); } });
    return [
      opt('Intensità del vetro', 'A sinistra più trasparente, a destra più leggibile.', range),
      opt('Colore', '', h('div', { className: 'seg', role: 'group', ariaLabel: 'Colore' }, Object.entries({ lavanda: '#CFC4FF', rosa: '#F7B9D2', azzurro: '#B5DAFF', menta: '#B4EBCF' }).map(([name, c]) => h('button', { className: 'sample' + (s.accent === name ? ' on' : ''), style: `background:${c}`, ariaLabel: name, title: name, ariaPressed: s.accent === name, onclick: () => { change('accent', name); draw(); } })))),
      sw('motion', 'Animazioni', 'Seguono comunque la preferenza di Windows.'),
      sw('onTop', 'Sempre in primo piano', 'Tiene Opalcast sopra le altre finestre.'),
    ];
  },
  Stanza: () => [
    opt('Il tuo nome', "Lo vede l'altra persona nella stanza.", h('input', { className: 'field', value: s.name, placeholder: 'Ospite', ariaLabel: 'Il tuo nome', maxLength: 24, onchange: e => change('name', e.target.value.trim()) })),
    h('p', { style: 'margin-top:12px' }, h('small', {}, "Il collegamento è diretto e cifrato. Passano solo comandi, posizione e indirizzo del canale: ognuno riceve il video dalla propria connessione.")),
  ],
  Scorciatoie: () => Object.entries({ 'Pausa o riprendi': 'Spazio', 'Schermo intero': 'F', 'Riempi la finestra': 'T', 'Esci da schermo intero o finestra piena': 'Esc', 'Mostra o nascondi il menù': 'L', Muto: 'M', 'Torna in diretta': 'D', Volume: '↑ ↓', 'Canale precedente o successivo': 'Pag↑ Pag↓', 'Aggiungi ai preferiti': 'S', 'Guarda insieme': 'G', Cerca: 'Ctrl+F', Impostazioni: 'Ctrl+,' }).map(([what, key]) => opt(what, '', h('kbd', {}, key))),
  Dati: () => [
    opt('Recenti', `${prefs.recents.length} canali`, sure('Svuota', () => { prefs.recents = []; save(); lists.onchange(); draw(); })),
    opt('Preferiti', `${prefs.favorites.length} canali`, sure('Svuota', () => { prefs.favorites = []; save(); lists.onchange(); draw(); })),
    opt('Impostazioni', 'Liste e preferiti restano.', sure('Ripristina', () => { Object.assign(s, defaults, { name: s.name }); save(); applySettings(); limitQuality(); draw(); })),
    opt('Cartella dei dati', 'Liste e preferenze restano solo su questo PC.', button('Apri', () => invoke('open_link', { what: 'data' }).catch(toast))),
  ],
  Informazioni() {
    const check = button('Controlla ora', async () => {
      check.disabled = true;
      try { if (!await checkUpdate()) toast('Hai già la versione più recente'); } catch (e) { toast(e); }
      check.disabled = false;
    });
    return [
      opt('Opalcast', `Versione ${boot.version}`, button('Pagina del progetto', () => invoke('open_link', { what: 'repo' }).catch(toast))),
      sw('autoUpdate', 'Aggiornamenti automatici', 'Opalcast li cerca su GitHub, li scarica e li installa quando lo chiudi.'),
      opt('Aggiornamento', ready ? `La versione ${ready} è pronta.` : '', ready ? button('Riavvia e aggiorna', restart, 'main') : check),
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
box.onclick = e => e.target === box && box.close();
$('open-settings').onclick = () => openSettings();
