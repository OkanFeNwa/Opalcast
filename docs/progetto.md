# Opalcast: progetto

**Scopo.** Vedere la TV via internet da liste M3U proprie, da soli o in due, con un'app da condividere facilmente con altri.

## Cosa fa
- Più liste insieme, da link o file, attivabili una per una. Un solo menù per categorie, dove i canali con lo stesso nome compaiono una volta con le loro fonti, con ricerca, preferiti e recenti.
- Vetro come Opaline: acrilico di Windows, tinta `#101014`, fasce più scure, bordi bianchi sottili, accento lavanda `#CFC4FF`.
- Animazioni brevi, disattivabili, che rispettano la preferenza di Windows.
- Stanza a due con invito: pausa, play e cambio canale valgono per entrambi. Il pannello si può comprimere.
- Impostazioni: liste, riproduzione, aspetto, stanza, scorciatoie, dati, informazioni.
- Icona: televisore.

## Cosa non fa
Guida TV, registrazione, login Xtream. L'app non contiene canali. Android viene dopo il PC.

## Approcci considerati
| Approccio | Pro | Contro |
|---|---|---|
| **Tauri 2 + hls.js/mpegts.js (scelto)** | vetro e animazioni semplici, installer leggero, riusabile su Android | i formati vecchi (MPEG-2, AC-3) vanno aperti in VLC |
| libVLC nella finestra | legge tutto | comandi traslucidi sopra il video molto difficili |
| egui/Slint | niente HTML | resa inferiore, video da integrare a mano |

## Parti
- `src-tauri/src/m3u.rs`: lettura delle liste.
- `src-tauri/src/store.rs`: salvataggi (scrittura atomica).
- `src-tauri/src/proxy.rs`: server su `127.0.0.1` con porta casuale e token; aggira CORS, applica User-Agent e Referer, riscrive le playlist HLS.
- `src-tauri/src/room.rs`: stanza su iroh. Chi crea la stanza ordina i comandi; l'ospite si allinea alla sua posizione.
- `src-tauri/src/files.rs`: file del computer, letti dal disco o chiesti a pezzi sul collegamento della stanza. Chi ospita fa da tramite per i file degli ospiti.
- `src-tauri/src/update.rs`: aggiornamenti automatici (tauri-plugin-updater).
- `ui/`: interfaccia statica, senza framework né passaggi di build.

## Regole di sicurezza
- Liste e messaggi dell'altra persona sono dati non fidati: solo `http/https`, mai HTML.
- I canali ricevuti dalla stanza non possono raggiungere indirizzi locali o privati, nemmeno tramite redirect, DNS, playlist o loghi: passano da un percorso separato del proxy, e in VLC non si aprono.
- Un file del computer ha un indirizzo casuale; il percorso non esce mai dal programma, nemmeno verso l'interfaccia. Si può leggere solo se l'utente lo ha messo nella stanza e finché la stanza lo sta guardando.
- L'invito contiene l'identità della stanza e un segreto casuale di 128 bit; una terza persona viene rifiutata.

## Aggiornamenti
L'app legge `latest.json` dall'ultima release su GitHub, scarica il pacchetto NSIS e lo installa solo se la firma è valida. La chiave privata è in `%USERPROFILE%\.tauri\opalcast.key`, mai nella repo: senza, le copie installate non possono più aggiornarsi da sole.

Ogni release deve contenere tutti e tre i file di `dist` elencati qui, creati da `costruisci.ps1`: `Opalcast-Setup.exe`, `Opalcast-aggiornamento.exe`, `latest.json`.

## Installer
`installer/` è una finestra con la grafica dell'app che esegue in silenzio il pacchetto NSIS di Tauri, incluso al suo interno. Si compila con `costruisci.ps1`.

Crea la cartella con permessi solo per l'utente, gli amministratori e Windows, e rifiuta quelle che contengono già altri file.
