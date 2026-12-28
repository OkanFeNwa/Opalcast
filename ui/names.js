/** Chiave per riconoscere lo stesso canale in liste diverse: ignora maiuscole, accenti, simboli e qualità ("Rai 1 HD", "RAI 1 Ⓖ"). */
export function sameKey(name) {
  // NFD e non NFKD, che trasformerebbe Ⓖ in una lettera. Il + distingue "Canale 5" da "Canale 5 +1".
  return name.toLowerCase().normalize('NFD').replace(/\p{M}/gu, '')
    .replace(/\[[^\]]*\]|\b(uhd|fhd|hd|sd|4k|8k|\d{3,4}[pi])\b/g, ' ')
    .replace(/[^\p{L}\p{N}+]+/gu, ' ').trim() || name;
}

/** Legge più liste da un testo incollato: "Nome | link" su una riga, oppure il nome sulla riga prima del link. */
export function parseLinks(text) {
  const found = [];
  let above = '';
  for (const line of text.split(/\r?\n/)) {
    const [url] = /https?:\/\/[^\s|`<>"]+/i.exec(line) ?? [];
    if (!url) { above = line.trim() || above; continue; }
    const before = line.slice(0, line.indexOf(url)).replace(/[\s|`*:;,\-–]+$/, '').replace(/^[\s|`*\-–]+/, '');
    found.push({ url, name: (before || above.replace(/\s*\(.*$/, '')).slice(0, 40).trim() });
    above = '';
  }
  return found;
}
