[English](../en/user-guide.md) · [Tutte le guide](README.md)

# Ricarica la tua auto

## Ritrova la wallbox

1. Collega il telefono o il computer al Wi-Fi di casa.
2. Nel browser apri l’indirizzo mostrato durante la [prima configurazione](installation.md), per esempio `http://nova-a1b2c3.local`.
3. Salva la pagina nei preferiti oppure [installa Nova sul telefono](https-access.md).

Se il nome `.local` non funziona, trova l’indirizzo IP della wallbox nell’elenco dei dispositivi del router. Apri quell’indirizzo, per esempio `http://192.168.1.50`.

## Ricarica la tua auto

Collega l’auto e seleziona **Normale** nella schermata **Ricarica**. La ricarica parte da sola quando le condizioni lo permettono, a meno che tu non abbia scelto di [avviare ogni ricarica da solo](#avviare-ogni-ricarica-da-solo). Se avevi messo in pausa la ricarica, tocca **Riprendi**.

Controlla che compaia **Ricarica in corso**. Se la schermata chiede un badge, vedi [Ricaricare con un badge](badges.md). Se l’auto aspetta o carica lentamente, apri **Dettagli** oppure consulta la [risoluzione dei problemi](troubleshooting.md).

## Modalità di ricarica

| Voglio… | Modalità |
|---|---|
| Caricare il prima possibile | **Normale** |
| Usare l’energia solare in eccesso | [**Solare**](solar-charging.md) |
| Caricare a orari precisi | [**Programmata**](scheduled-charging.md) |
| Tenere la ricarica spenta anche dopo un’interruzione di corrente | **Spento** |

**Solare** e **Programmata** compaiono dopo che le hai attivate. Devi partire prima? Usa [**Boost**](scheduled-charging.md#mi-serve-lauto-adesso) in una delle due modalità. Per uscire da **Spento**, scegli **Normale**.

## Pausa e ripresa

Tocca **Pausa**, poi **Riprendi** quando sei pronto. Una pressione breve sul pulsante della wallbox fa lo stesso, a meno che la modalità non sia **Spento**. Passare a **Solare** o **Programmata** termina anche la pausa.

La wallbox attende almeno 30 secondi dopo una pausa. Durante il conto alla rovescia **Riprende tra** tocca **Resta in pausa** per annullare la ripartenza.

**Un riavvio o un’interruzione di corrente annulla una pausa.** L’auto può ricominciare a caricare da sola oppure aspettare **Riprendi**. Scegli **Spento** per tenerla ferma.

## Avviare ogni ricarica da solo

Preferisci che l’auto aspetti il tuo via libera? Apri **Impostazioni** > **Veicolo** (con la password installatore), spunta **Avvio manuale**, poi tocca **Salva** appena sotto. All’inizio è disattivato.

Esempio: colleghi l’auto alle 18. La schermata dice **Premi Avvia per ricaricare.** Tocchi **Avvia** e l’auto carica finché non la scolleghi. La volta successiva aspetta di nuovo.

- Puoi anche attivare **Charge enabled** in [Home Assistant](home-assistant.md#accetta-i-comandi), oppure premere brevemente il pulsante della wallbox, sulle wallbox dove questo mette in pausa la ricarica. Se la ricarica si ferma di nuovo subito, usa la pagina.
- Vale solo in modalità **Normale**. **Solare**, **Programmata** e **Boost** non aspettano **Avvia**. Un’auto che sta solo aspettando il sole o una fascia oraria aspetta **Avvia** se poi scegli **Normale**.
- Un solo **Avvia** basta fino a quando scolleghi l’auto. **Dopo un’interruzione di corrente, una ricarica già avviata continua da sola.** Un’auto la cui ricarica non è ancora stata avviata continua ad aspettare.
- Se il [limite casa](load-shedding.md) trattiene la ricarica, puoi comunque premere **Avvia**: la ricarica inizia quando c’è spazio.
- Se la wallbox non vede l’auto, per esempio subito dopo un’interruzione di corrente, **Avvia** dura un minuto. Se la schermata lo chiede di nuovo, premi di nuovo **Avvia**.
- Attivare l’opzione non interrompe una ricarica in corso.
- Dove [è richiesto un badge](badges.md), è il badge che avvia la ricarica.
- **Non impedisce ad altri di caricare**: chiunque sia sul tuo Wi-Fi può premere **Avvia**.

## Impostare un limite di ricarica

Per rallentare la ricarica, apri **Limite di ricarica** (a destra, su un computer).

1. Scegli **Permanente** o **Temporaneo**.
2. Imposta la corrente tra 6 A e il massimo dell’installatore.
3. Per un limite temporaneo, scegli una durata da 5 minuti a 24 ore.
4. Tocca **Applica limite**.

Un limite temporaneo richiede l’[orologio della wallbox](scheduled-charging.md#ora-e-fuso-orario). Quando il tempo scade o tocchi **Togli il limite**, torna in vigore il limite permanente.

## Fermare questa ricarica dopo un tempo o un’energia

Per aggiungere 10 kWh o caricare per due ore solo questa volta, segui questi passaggi.

1. Apri **Limite di ricarica** > **Questa ricarica**.
2. Scegli **Energia** (da 1 a 200 kWh) o **Durata** (da 5 minuti a 24 ore).
3. Imposta la quantità e tocca **Applica limite**.

Il conteggio parte subito, oppure alla prossima connessione se l’auto è scollegata. Le pause non contano. L’auto può fermarsi prima.

Una volta raggiunto il limite, aspetta 30 secondi prima di toccare **Riprendi senza limite**. Scollegare l’auto di solito cancella il limite. [Cosa succede dopo un’interruzione di corrente?](troubleshooting.md#limiti-di-sessione-e-interruzioni-di-corrente)

Se Nova riceve i valori della tua auto, puoi anche scegliere **Batteria** o **Autonomia**, per esempio per fermarti all’80%: vedi [La batteria della mia auto](vehicle.md).

Chiunque sia sul tuo Wi-Fi può avviare la ricarica (a meno che per avviarla non [serva un badge](badges.md)), fermarla e cambiare questo limite. Non contarci mai per la sicurezza elettrica.

## La schermata Ricarica

![La schermata Ricarica: potenza su un blocco verde riempito con la batteria dell’auto, massimo consentito, batteria, energia, tempo, modalità e il pulsante Pausa](../images/en/charging.png)

In alto la schermata dice cosa sta succedendo, per esempio **Nessun veicolo collegato**, **Veicolo collegato**, **Ricarica in corso** o **Ricarica in pausa**. Un’etichetta, **Collegato** oppure **Scollegato**, indica lo stato dell’auto negli altri casi.

Durante una ricarica questo blocco si riempie come un indicatore: con la batteria dell’auto, oppure con quanto ha usato un limite di ricarica. La linea tratteggiata segna il livello di batteria a cui la ricarica si ferma. Senza nessuno dei due, il blocco ha un solo colore.

| Sullo schermo | Cosa significa |
|---|---|
| **kW** e **A** | la velocità con cui l’auto carica, e la corrente che assorbe |
| **Massimo consentito** | la corrente massima che l’auto può assorbire in questo momento |
| **Limite scelto** | il limite che hai scelto |
| **Batteria** o **Autonomia** | il valore della tua auto, se [Nova lo riceve](vehicle.md) |
| **Energia fornita** | energia data da quando l’auto è collegata |
| **Durata ricarica** | tempo passato a caricare da quando l’auto è collegata |

**Dettagli** mostra ogni limite e ciò che blocca la ricarica. Un valore in grigio è vecchio. Il controller indica la portata di un cavo staccabile solo quando è inferiore al proprio massimo; altrimenti Nova mostra per esempio **32 A o più**.

## La spia della wallbox

Alcune wallbox hanno una spia colorata sulla scheda Wi-Fi; altre non ne hanno. Il colore indica cosa sta facendo la wallbox.

| Colore | Significato |
|---|---|
| **Verde** | nessuna auto collegata |
| **Giallo** | auto collegata, non in ricarica |
| **Verde acqua** (blu-verde) | in ricarica |
| **Viola** | in pausa, **Spento**, oppure in attesa del tuo via libera: badge, **Avvia**, programma. Con o senza auto |
| **Rosso** | guasto: vedi [risoluzione dei problemi](troubleshooting.md#se-qualcosa-non-va) |
| **Bianco** | stato non ancora noto, per esempio subito dopo l’accensione, oppure contatto perso all’interno della wallbox |

- **Fissa**: la wallbox è connessa al tuo Wi-Fi di casa.
- **Lampeggio lento**: il Wi-Fi proprio della wallbox è acceso, per esempio durante la configurazione.
- **Lampeggio veloce**: la wallbox si sta connettendo al tuo Wi-Fi di casa.
- **Uno, due o tre lampi** ogni 2 secondi: qualcuno sta usando [il pulsante della scheda Wi-Fi](installation.md#il-pulsante-della-scheda-wi-fi).
- Un guasto è sempre segnalato con il rosso fisso.

All’accensione la spia mostra rosso, verde e blu a turno: è un test.

Quando non succede nulla, la spia si riposa: dopo 1 minuto si attenua, a meno che tu non abbia scelto diversamente. Un cambiamento, un avviso, un guasto, oppure un’auto collegata o scollegata la riaccendono; il rosso resta acceso durante un guasto. Una pressione breve sul pulsante della wallbox può anche svegliarla, ma **mette in pausa o riprende anche la ricarica** (tranne in **Spento**).

Per cambiare la luminosità e il ritardo prima del riposo, apri **Impostazioni** > **Spia e schermo**. Chiede la [password installatore](installation.md#la-password-installatore), a meno che la pagina sia stata lasciata aperta, senza password.

**La spia non è un segnale di sicurezza.** Il suo colore non ti dice mai che un cavo o una spina sono sicuri da toccare.

## Lo schermo della wallbox

Se la tua wallbox ha uno schermo a due righe, Nova può scrivere su di esso, in inglese, francese, spagnolo, tedesco, ceco, olandese, italiano, portoghese o ungherese, senza accenti. Non si scarica niente. Lo schermo non può mostrare cinese, giapponese o coreano. Serve un controller di versione 8.2.3 o successiva: vedi **Versione del controller** in **Impostazioni** > **Stato della wallbox**.

Apri **Impostazioni** > **Spia e schermo**, scegli una lingua sotto **Testo dello schermo**, per esempio **Inglese**, poi tocca **Salva** appena sotto. La lingua della tua pagina viene per prima nell’elenco, quando lo schermo può mostrarla. Questa scelta vale solo per lo schermo. Con **La wallbox stessa**, lo schermo torna sotto il controllo della wallbox.

La prima riga dice cosa sta facendo la wallbox e la corrente. La seconda mostra a turno l’energia di questa ricarica, il prossimo inizio o fine programmato, e l’indirizzo della pagina Nova. Per esempio, durante una ricarica:

    Charging  15.8 A
    Session 12.4 kWh

- Lo schermo prende il colore della spia, senza lampeggiare. Si spegne dopo il ritardo prima del riposo, ma resta acceso durante una ricarica. Per tenerlo sempre acceso, togli la spunta da **Spegni lo schermo a riposo**.
- **Un guasto è sempre mostrato dalla wallbox stessa**, qualunque sia la tua scelta.
- Se Nova si ferma o perde il contatto con la wallbox, l’ultimo testo e il colore possono restare sullo schermo. In quel caso non fidarti; spegnere e riaccendere la wallbox dall’interruttore li cancella.

Con il testo della wallbox, una pausa con l’auto collegata appare in bianco sullo schermo, mentre la spia è viola.

## Energia

La schermata Ricarica mostra l’energia e la durata di ricarica da quando l’auto è collegata. I valori restano dopo che scolleghi, fino alla prossima auto collegata.

Il totale da quando il contatore ha iniziato a contare si trova in **Impostazioni** > **Stato della wallbox**, sotto **Energia totale**.

L’energia è una stima. L’auto può mostrarne un po’ meno a causa delle perdite di ricarica.

Per cambiare il tema, apri [Impostazioni](installation.md#impostazioni).

## Storico

La scheda **Storico** elenca le tue ultime 50 ricariche, dalla più recente: quando hai collegato l’auto, l’energia fornita e la durata di ricarica, senza le pause. Una ricarica compare quando scolleghi. Per esempio:

    5/4/27, 1:30 AM    12.4 kWh    2:05:10

Il 4 maggio 2027 alle 1:30 di notte hai collegato l’auto; l’auto ha preso 12,4 kWh in 2 ore e 5 minuti di ricarica.

![La scheda Storico: una riga per ricarica, con data, energia e tempo](../images/en/history.png)

- **Le ricariche sotto 0,1 kWh non vengono conservate**, così una spina difettosa che si collega e si scollega di continuo non riempie l’elenco.
- **Data sconosciuta**: Nova non ha mai saputo l’ora prima che la ricarica finisse, per esempio perché il router è rimasto spento dopo un’interruzione di corrente. Anche la ricarica in corso durante l’aggiornamento che ha introdotto lo Storico non ha data.
- **Dopo un’interruzione di corrente** si perdono al massimo gli ultimi 5 minuti di conteggio. Una ricarica finita poco prima del taglio può mancare dall’elenco, oppure mostrare un po’ meno energia.
- **Chiunque sulla tua rete domestica può leggere l’elenco**, senza password.
- **Solo un ripristino di fabbrica lo cancella**. Azzerare il contatore dell’energia non lo cancella.

## Scegli la tua lingua

La pagina è in inglese. Puoi aggiungere francese, spagnolo, tedesco, ceco, olandese, italiano, portoghese, ungherese, cinese semplificato, giapponese o coreano.

**Dalla parte alta della pagina.** Se il telefono è in una di queste lingue e la wallbox non ce l’ha ancora, in alto compaiono due pulsanti, per esempio **Italiano** e **English**. Premi **Italiano**: la wallbox scarica l’italiano, poi la pagina cambia. Premi **English** per restare in inglese: i pulsanti non ricompaiono su questo browser.

**Dalle Impostazioni.** Apri **Impostazioni** e scegli sotto **Lingua**. Per togliere una lingua, premi, appena sotto, il pulsante **Rimuovi** seguito dal suo nome, per esempio **Rimuovi Deutsch**.

- Un solo download basta per tutta la casa. Ogni telefono o computer conserva la propria scelta.
- Se la scheda Wi-Fi ha 4 MB di memoria, la wallbox tiene **tre** lingue aggiunte. Per una quarta, rimuovine prima una. Con 16 MB le tiene **tutte**.
- Non serve nessuna password: chiunque sul tuo Wi-Fi può aggiungere o rimuovere una lingua.
- La wallbox ha bisogno di Internet e dell’ora, che prende da Internet. Senza Internet, per ora resta in inglese.
- **Con MQTT attivo**, aggiungi una lingua tra una ricarica e l’altra, non durante una. MQTT si ferma per 30 secondi al massimo e torna da solo.
- Le tue lingue restano dopo un aggiornamento. La prima pagina aperta in una lingua aggiorna quella lingua, quando nessuna ricarica è in corso. Fino ad allora i nuovi testi sono in inglese.

**La tua pagina era in francese e ora è in inglese?** Una versione di sviluppo precedente aveva il francese integrato. Premi **Français** in alto, una volta.

Le finestre di aiuto «?» e queste guide esistono in tutte queste lingue. Le immagini mostrano la pagina in inglese. Problemi? Vedi [Una lingua non arriva](troubleshooting.md#una-lingua-non-arriva).

## Aggiorna Nova

La wallbox può scaricare da sola una versione pubblicata di Nova: è l’**Aggiornamento online**. La wallbox e il tuo telefono o computer hanno entrambi bisogno di Internet. (**Aggiornamento manuale**, appena sotto sulla pagina, serve a [inviare tu stesso un file](installation.md#aggiornare-il-firmware).)

1. Apri **Impostazioni** > **Firmware** e sblocca la pagina se richiesto.
2. Sotto **Aggiornamento online**, in **Versioni**, lascia il canale mostrato, oppure [scegline un altro](#quale-canale).
3. Tocca **Cerca aggiornamenti**. La pagina mostra **Versione** con un link **Novità**, oppure dice **Nessun’altra versione in questo canale.**
4. Tocca **Installa** (il pulsante mostra la versione). Una finestra chiede conferma, con di nuovo la password installatore, a meno che la pagina sia stata lasciata aperta, senza password.

Il download richiede alcuni minuti. **La ricarica aspetta durante l’aggiornamento**, quindi programmalo quando l’auto può aspettare. Se l’auto sta caricando, tocca prima **Pausa**.

Puoi chiudere la pagina: la wallbox va avanti da sola. Riaprila per vedere l’avanzamento. Alla fine la wallbox si riavvia e mostra la nuova versione sotto **Versione in uso**. Le tue impostazioni restano e, se la nuova versione non parte come si deve, torna quella precedente.

### Quale canale?

| Canale | Cosa ricevi | Per chi |
|---|---|---|
| **Stabile** | Le versioni finite, per esempio `v1.2.0` | Tutti. **In caso di dubbio, scegli questo** |
| **Beta** | La prossima versione prima che sia finita, per esempio `v1.3.0-beta.2` | Vuoi provarla presto e segnalare i problemi |
| **Di sviluppo** | Le ultime modifiche, indicate con 7 caratteri, per esempio `1a2b3c4`. Possono cambiare ogni giorno | Aiuti a provare una correzione, per esempio |

Beta e Di sviluppo sono **versioni di prova**, provate poco o mai su una wallbox reale: la pagina lo dice. Una versione di sviluppo potrebbe non aver nemmeno superato tutti i test automatici. Un canale può essere ancora vuoto: la pagina dice allora **Nessun’altra versione in questo canale.**

La pagina non ricorda la tua scelta: parte dal canale della versione in uso. Dopo aver installato una versione stabile torna su **Stabile**, quindi scegli di nuovo **Beta** per la prossima beta.

### Prima di installare una versione più vecchia

La pagina dice **Questa versione può essere più vecchia** quando non riesce a capire che la versione è più recente. Succede sempre con una versione di sviluppo.

1. **Scarica prima le impostazioni**: **Impostazioni** > **Firmware**, **File delle impostazioni**, [Scarica le impostazioni](installation.md#salvare-e-ripristinare-le-impostazioni). Una versione più vecchia potrebbe rifiutare questo file: potrai usarlo con certezza solo quando sarai di nuovo sulla versione più recente.
2. Dopo l’installazione, **controlla i tuoi limiti e le protezioni**. Una versione più vecchia ignora, senza dirlo, le impostazioni che non conosce.
3. **Se Nova resta su Spento o rifiuta la tua password**, spegni e riaccendi la wallbox dal suo interruttore: torna la versione più recente. Torna con la sua modalità, per esempio **Normale**, e potrebbe iniziare a caricare. Perché la ricarica resti ferma, premi di nuovo **Spento** prima di spegnere la wallbox, oppure scollega l’auto. Se la versione più recente non torna, reinstallala da questa pagina. Non usare mai per questo il [pulsante di ripristino della scheda Wi-Fi](installation.md#il-pulsante-della-scheda-wi-fi): cancella le tue impostazioni.

**Nessuna connessione Internet, o connessione lenta?** Usa l’**Aggiornamento manuale**: puoi comunque [inviare il file di aggiornamento](installation.md#aggiornare-il-firmware) dal telefono o dal computer. Le versioni pubblicate si trovano nella [pagina delle release](https://github.com/KipK/openevse-nova/releases) del progetto. Per esempio, scarica il file a casa, poi invialo sul Wi-Fi proprio della wallbox.

## Se qualcosa non va

[Trova il tuo messaggio e cosa fare dopo](troubleshooting.md).
