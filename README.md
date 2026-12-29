<img src="docs/icona.svg" width="96" alt="">

# Opalcast

Lettore IPTV per Windows, scritto in Rust con Tauri. Più liste in un solo menù, interfaccia traslucida e una stanza per guardare insieme ad altre persone.

![Opalcast](docs/schermata.png)

## Installazione
1. Scarica `Opalcast-Setup.exe` dalla pagina [Releases](https://github.com/OkanFeNwa/Opalcast/releases/latest).
2. Aprilo, scegli la cartella se vuoi cambiarla e premi **Installa**. Non ha una firma digitale, quindi Windows può mostrare un avviso di SmartScreen: scegli **Ulteriori informazioni → Esegui comunque** solo se lo hai scaricato da qui.

Serve Windows 11, oppure Windows 10 aggiornato (dove il vetro può apparire diverso).

## Cosa fa
- **Liste:** aggiungi quante liste M3U vuoi, da link o da file. I canali finiscono in un solo menù, diviso per categorie, paesi o lingue, con i più popolari in cima. Se un canale è in più liste compare una volta sola e puoi scegliere la fonte.
- **Menù:** ricerca, preferiti e recenti. Con il tasto destro su un canale hai preferiti, fonti e VLC. Si può nascondere.
- **Video:** a schermo intero, oppure a tutta finestra.
- **Link:** incolla un video di YouTube o TikTok, oppure un canale o un video di Twitch, e guardalo anche in stanza.
- **File del computer:** apri un video dal PC, o trascinalo nella finestra. In stanza basta che lo abbia uno solo: gli altri lo ricevono mentre lo guardano. Vanno bene di solito MP4, WebM e molti MKV; non AVI, TS e audio AC3 o DTS.
- **Sfoglia e coda:** apri YouTube, Twitch o TikTok in una finestra di Opalcast e scegli un video da lì. Quelli in coda partono uno dopo l'altro. TikTok e i consigli di YouTube possono chiedere l'accesso al tuo account.
- **Guida TV:** sotto ogni canale vedi cosa c'è in onda, e nella barra anche cosa viene dopo. Arriva dalle liste che la indicano, oppure da un link XMLTV.
- **Registrazione:** salva un canale nella cartella Video, senza perdita di qualità e anche mentre ne guardi un altro. I canali protetti non si registrano.
- **Mini player:** una finestra piccola sempre in primo piano, da mettere dove vuoi.
- **Fonti di riserva:** se un canale non parte Opalcast prova le altre fonti; quelli che non si raggiungono finiscono in una categoria a parte.
- **Diretta:** vedi di quanti secondi sei indietro e torni in diretta con un clic.
- **Guarda insieme:** crea una stanza, manda il codice di 8 caratteri e guardate lo stesso canale, fino a 12 persone. Pausa, ripresa e cambio canale valgono per tutti. Ci sono la chat e le reazioni, con tutte le emoji.
- **Impostazioni:** qualità, memoria di riserva, sottotitoli, colore, intensità del vetro, animazioni e altro.
- **Esporta e importa:** porta liste e preferiti su un altro PC con un solo file.
- **Aggiornamenti:** Opalcast li cerca da solo, avvisa e li installa quando lo chiudi. Si possono disattivare.
- **Canali con formati vecchi:** si aprono in VLC con un clic, se è installato.

## Privacy
- Liste e preferenze restano sul tuo PC.
- All'avvio e ogni 6 ore Opalcast chiede a GitHub se c'è una versione nuova. Si disattiva in Impostazioni, Informazioni.
- Nella stanza il collegamento è diretto e cifrato: chi ospita e gli ospiti possono vedere l'uno l'indirizzo IP dell'altro, e tutti ricevono l'indirizzo del canale, che nelle liste personali può contenere le credenziali. Se le due reti non riescono a parlarsi, i comandi cifrati passano dai server pubblici di [iroh](https://www.iroh.computer/). I canali e i video dei siti non passano mai dalla stanza. Un file del computer sì: va cifrato dal PC di chi lo ha a chi ospita, e da lì agli altri; se le reti non si parlano passa anche lui dai server di iroh, probabilmente troppo lenti per un film. Gli altri vedono il nome del file, mai la cartella, e lo possono leggere solo finché è il video della stanza. Chi ha il codice può entrare e potrebbe anche fingersi chi ospita: mandalo solo a persone fidate.

## Contenuti
Opalcast non contiene né distribuisce canali: riproduce le liste che aggiungi tu. Usa solo trasmissioni autorizzate.

## Compilare
Servono Rust, i Build Tools di Visual Studio e Node.js.

```powershell
.\costruisci.ps1
```

Il risultato è `dist\Opalcast-Setup.exe`.

I test si avviano da `src-tauri` con `cargo test`. `cargo test -- --ignored` prova anche la stanza via internet. `node test/names.mjs` prova il riconoscimento dei canali doppi, `node test/links.mjs` quello dei link, `node test/places.mjs` quello di paesi e lingue.

Per la struttura del codice vedi [docs/progetto.md](docs/progetto.md).

## Licenza
[MIT](LICENSE). hls.js e mpegts.js, in `ui/vendor`, sono sotto licenza Apache 2.0. I nomi delle emoji vengono da Unicode ([licenza](ui/emoji-licenza.txt)).
