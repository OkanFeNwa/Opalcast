const { invoke } = window.__TAURI__.core;
const $ = id => document.getElementById(id);
const step = (name, title, text, button) => {
  document.body.dataset.step = name;
  $('title').textContent = title; $('text').textContent = text; $('go').textContent = button;
};

$('close').onclick = () => window.__TAURI__.window.getCurrentWindow().close();
$('go').onclick = async () => {
  if (document.body.dataset.step === 'done') return invoke('launch').catch(e => step('error', 'Qualcosa non va', String(e), 'Riprova'));
  step('work', 'Installazione…', 'Ci vogliono pochi secondi.', '');
  try {
    await invoke('install', { desktop: $('desktop').checked });
    step('done', 'Tutto pronto', 'Opalcast è installato. Lo trovi anche nel menù Start.', 'Apri Opalcast');
  } catch (e) { step('error', 'Installazione non riuscita', String(e), 'Riprova'); }
  $('go').focus();
};

const place = where => { $('where').textContent = $('where').title = where; };
$('change').onclick = async () => {
  try { place(await invoke('choose')); } catch (e) { step('error', 'Qualcosa non va', String(e), 'Riprova'); }
};

const [where, already] = await invoke('info');
place(where);
if (already) step('start', 'Aggiorna Opalcast', 'Liste, preferiti e impostazioni restano. Se Opalcast è aperto verrà chiuso.', 'Aggiorna');
