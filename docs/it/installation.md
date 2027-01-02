[English](../en/installation.md) · [Tutte le guide](README.md)

# Configurare e mantenere la wallbox

[Prima di installare](#prima-di-installare-nova) · [Prima configurazione](#prima-configurazione) · [Aggiornamenti](#aggiornare-il-firmware) · [Password persa](#hai-perso-la-password-installatore) · [Pulsante della scheda Wi-Fi](#il-pulsante-della-scheda-wi-fi)

> Un elettricista qualificato esegue l’installazione elettrica. La **corrente massima** impostata in Nova deve corrispondere al circuito: se è troppo alta, può surriscaldare i cavi.

## Prima di installare Nova

La tua wallbox ha ancora il firmware originale? Segui [Passa a Nova](switch-to-nova.md).

Una scheda nuova, o una wallbox che non risponde più? Segui [Installa Nova via USB](install-usb.md): una pagina del sito di Nova lo installa dal tuo browser, senza file da scaricare.

La tua wallbox contiene due programmi: Nova, e quello del **controller**, la scheda che gestisce la sicurezza elettrica. Nova ha bisogno di un controller di **versione 8.2.3 o successiva**. Se il tuo è più vecchio, fallo aggiornare prima: Nova non può farlo. Una volta che Nova è in funzione, la versione è indicata sotto **Versione del controller** in **Impostazioni** > **Stato della wallbox**, con un avviso se è troppo vecchia.

Con una versione più vecchia, la ricarica può restare bloccata. Oppure, dopo un’interruzione di corrente, può partire prima che Nova applichi le tue impostazioni: badge, programmazione, limite di corrente.

Se una wallbox più vecchia avvia la ricarica da sola con un timer impostato sul suo display, disattiva quel timer. Usa invece la [programmazione](scheduled-charging.md) di Nova.

## Prima configurazione

Ti servono la wallbox accesa, un telefono o un computer, e il nome e la password del Wi-Fi di casa.

Una wallbox nuova mostra la configurazione **in inglese**. I passaggi seguenti riportano le parole mostrate, con il loro significato tra parentesi. Una volta che la wallbox è sul Wi-Fi di casa, la prima pagina aperta al suo indirizzo propone [la tua lingua](user-guide.md#scegli-la-tua-lingua).

1. Nell’elenco dei Wi-Fi del telefono, scegli la rete chiamata `nova-` seguito da sei caratteri, per esempio `nova-a1b2c3`. La sua password è `openevse`. È il Wi-Fi proprio della wallbox, chiamato **access point** (punto di accesso).
2. Spesso una pagina si apre da sola. Premi **Open in browser** (apri nel browser) oppure **Continue here** (continua qui). Se non si apre nulla, scrivi `http://192.168.4.1` nel browser.
3. Premi **Start setup** (inizia la configurazione).
4. **Create the installer password** (crea la password installatore): da 6 a 32 caratteri, senza accenti. Annotala: [una password persa è difficile da recuperare](#hai-perso-la-password-installatore).
5. **Access-point password** (password del punto di accesso): per sostituire `openevse`, scrivi una tua password di almeno 8 caratteri e premi **Confirm password change** (conferma cambio password). Oppure premi **Skip this step** (salta questo passaggio).
6. **Installer maximum** (massimo installatore): imposta **Maximum current of the circuit** (corrente massima del circuito), per esempio 16 A. Scegli **Single-phase** (monofase) o **Three-phase** (trifase) sotto **Phase count** (numero di fasi). Chiedi all’elettricista se non sei sicuro. Spunta **I confirm commissioning.** (confermo la messa in servizio) e premi **Save** (salva).

   Se un’auto è collegata, la ricarica può partire circa 60 secondi dopo.

7. **Connect to Wi-Fi** (collega al Wi-Fi): premi **Scan** (cerca), scegli la rete di casa, scrivi la sua password e premi **Connect** (collega). Per usare la wallbox senza il Wi-Fi di casa, premi **Skip this step** (salta questo passaggio): la raggiungi allora solo tramite il suo Wi-Fi.
8. Annota i due indirizzi mostrati. Poi premi **Finish: switch off the setup network and open Nova on my network** (fine: spegni la rete di configurazione e apri Nova sulla mia rete).
9. Se la pagina non torna da sola, collega il telefono al Wi-Fi di casa e apri uno dei due indirizzi.

![Il passaggio in cui si imposta la corrente massima e si sceglie il numero di fasi](../images/en/setup.png)

## La password installatore

Protegge le impostazioni. Scrivila e premi **Sblocca**. Ricaricare la pagina mantiene lo sblocco; una nuova scheda la chiede di nuovo. Le pagine si bloccano da sole dopo 10 minuti senza uso, e in ogni caso dopo un’ora. Tocca il lucchetto in alto nella pagina (**Blocca**) quando hai finito, soprattutto su un dispositivo condiviso. Dopo 5 password sbagliate, devi attendere, sempre di più ogni volta.

## Scegliere quali pagine chiedono la password

All’inizio ogni pagina delle impostazioni chiede la password, tranne **Programmazione**. Per cambiarlo, apri **Impostazioni** > **Accesso**, togli la spunta alla pagina sotto **Pagine protette**, scrivi la password installatore e premi **Salva**. **Accesso**, **Impianto elettrico** e **Sicurezza** chiedono sempre la password.

Per esempio, lascia aperta **Solare** così che chiunque in casa possa attivare la funzione solare e cambiarne le impostazioni senza password. Scegliere la modalità **Solare** nella schermata **Ricarica** non la richiede mai.

**Chiunque può usare una pagina aperta**: ogni dispositivo sul tuo Wi-Fi di casa o sul Wi-Fi proprio della wallbox, e chiunque su Internet se hai reso Nova raggiungibile da lì. Prima di aprire una pagina:

- **Limite casa**, **Solare**, **Misure**, **MQTT**: valori sbagliati possono impedire al limite casa di proteggere il tuo interruttore generale.
- **Contatore di energia**: chiunque può azzerare il totale, in modo definitivo, oppure cambiare la [taratura della corrente](charger-settings.md#taratura-della-corrente), e valori sbagliati possono impedire al limite casa e al controllo della sovracorrente di proteggere.
- **Rete**: qualcuno può collegare la wallbox a un’altra rete. Se lì un dispositivo ha l’indirizzo del tuo broker MQTT, riceve la password del broker.
- **Firmware**: chiunque può [riavviare il controller](charger-settings.md#riavviare-il-controller), e si può installare qualunque firmware. Può cambiare tutto, compresi i limiti elettrici e i controlli di sicurezza, leggere le tue password Wi-Fi e MQTT, e restare anche se proteggi di nuovo la pagina.
- **Anche il Wi-Fi proprio della wallbox conta.** Si avvia da solo quando si perde il Wi-Fi di casa, e chiunque può trovare la sua password di fabbrica, `openevse`. Cambiala prima, in **Rete**.

Un ripristino di fabbrica dalla pagina chiede sempre la password.

Un contatore o una domotica che invia valori via HTTP non richiede password, ma un [token](home-meter.md#il-token), creato in **Impostazioni** > **Accesso**.

## Aggiornare il firmware

Il firmware è Nova. Il modo più semplice è lasciare che [la wallbox lo scarichi](user-guide.md#aggiorna-nova) (**Aggiornamento online**). Per inviarlo tu (**Aggiornamento manuale**), ti serve il **file di aggiornamento** per la scheda Wi-Fi della tua wallbox. Le versioni pubblicate sono nella [pagina delle release](https://github.com/KipK/openevse-nova/releases) del progetto: prendi `nova-esp32-vX.Y.Z.bin`, dove `vX.Y.Z` è la versione. È lo stesso file per ogni scheda. I file con `usb` nel nome non vanno usati in questa pagina. **Installa solo file di Nova, da una fonte di cui ti fidi.** Nova controlla il file ma non verifica la firma dell’editore. Un altro firmware potrebbe ignorare la tua corrente massima.

1. Se l’auto sta caricando, premi **Pausa**.
2. Apri **Impostazioni** > **Firmware**. Sblocca la pagina se è protetta.
3. Sotto **Aggiornamento manuale**, scegli il file in **Immagine del firmware**.
4. Premi **Controlla l’installazione**. Nella finestra che si apre, inserisci di nuovo la password installatore se la pagina è protetta, poi premi **Installa firmware**.
5. Attendi che Nova si riavvii. Non togliere l’alimentazione.

Le tue impostazioni restano. Se la nuova versione non parte bene, la wallbox torna alla precedente e dice **Aggiornamento non riuscito. Resta in uso la versione precedente.**

Per rimettere il firmware originale della wallbox, vedi [Tornare al firmware originale](switch-to-nova.md#torna-al-firmware-originale).

## Salvare e ripristinare le impostazioni

Sotto **Impostazioni** > **Firmware**, **File delle impostazioni**, puoi conservare le impostazioni in un file sul telefono o sul computer, per esempio prima di sostituire la scheda Wi-Fi.

**Nel file**: la programmazione, il limite casa, il solare, le misure, il veicolo, la luce, il testo dello schermo, le opzioni di risveglio e il tuo limite di corrente. **Non nel file**: le password, il token, la rete, il broker MQTT, i badge, le pagine aperte senza password, le impostazioni del controller, il totale di energia e lo storico. Tieni comunque il file per te: descrive la tua casa.

**Per salvare**, premi **Scarica le impostazioni**.

**Per ripristinare**:

1. Su una scheda nuova, fai prima [la prima configurazione](#prima-configurazione), con la stessa corrente massima, fasi e tensione. Se hai cambiato la tensione, riavvia Nova. Se usi MQTT, imposta anche il broker.
2. Scegli **Spento** nella schermata **Ricarica**.
3. In **Impostazioni** > **Firmware**, scegli il file. Ancora non cambia nulla: la pagina elenca ciò che cambierà, per esempio `power_limit_w: 9000 → 6000`. Se non c’è nessuna differenza, lo dice e non compare il pulsante **Ripristina**.
4. Leggi l’elenco, soprattutto il limite casa e le misure, poi premi **Ripristina**. Resta sulla pagina finché non dice che le impostazioni sono ripristinate.
5. Se il contatore invia i valori via HTTP, crea un token in **Impostazioni** > **Accesso** e consegnalo al mittente. Guarda **Impostazioni** > **Misure**: i valori devono arrivare ed essere giusti. Se usi un [limite di potenza ricevuto](home-meter.md#limite-di-potenza-ricevuto), invialo di nuovo: fino ad allora vale solo il tuo limite. **Limite di potenza applicato**, sotto **Limite casa**, lo mostra.
6. Scegli di nuovo la modalità nella schermata **Ricarica**.

**Se il ripristino si interrompe a metà**, la pagina dice a quale impostazione. Ciò che era stato inviato prima resta, e il resto è com’era. Controlla che la wallbox sia ancora in **Spento**, correggi ciò che dice il messaggio, poi scegli di nuovo il file: viene inviato solo ciò che manca.

## Ricominciare da capo

Se conosci la password, **Ripristino di fabbrica**, nella pagina **Firmware** sotto **Riavvio e ripristino**, cancella ogni impostazione, password, badge, totale di energia e lo [storico](user-guide.md#storico). Ti viene chiesto di inserire la password e di scrivere `factory-reset`. Le lingue aggiunte restano. Poi rifai [la prima configurazione](#prima-configurazione). Se la schermata **Ricarica** mostra poi una pausa, tocca **Riprendi**.

## Hai perso la password installatore

Non c’è modo di leggerla o cambiarla dalla pagina, e le pagine aperte non aiutano: **Accesso** chiede comunque la password. Devi cancellare la wallbox con [il pulsante della sua scheda Wi-Fi](#il-pulsante-della-scheda-wi-fi), poi rifare [la prima configurazione](#prima-configurazione). Tutte le impostazioni vanno perse.

Lo stesso pulsante aiuta se Nova dice che le credenziali installatore sono illeggibili. Ma se Nova mostra anche **Memoria in sola lettura**, non aprire la wallbox per questo: il pulsante non può cancellare nulla. In quel caso, o se il pulsante non funziona, la scheda Wi-Fi va collegata a un computer via USB, cancellata, e [Nova installato di nuovo](install-usb.md).

## Il pulsante della scheda Wi-Fi

La scheda Wi-Fi ha un suo piccolo pulsante, spesso segnato `BOOT` o `GPIO0`. Non è il pulsante sul frontale della wallbox.

> **Pericolo: tensione di rete.** Questo pulsante è dentro la wallbox, che va aperta: affida il lavoro a un elettricista qualificato. Funziona solo con la wallbox accesa, quindi le parti sotto tensione sono a portata di mano.

La spia colorata della scheda lampeggia per guidarti. Se [Nova scrive sullo schermo della wallbox](user-guide.md#lo-schermo-della-wallbox), dice anche cosa fare.

### Riaccendere il Wi-Fi proprio della wallbox

Per esempio, hai cambiato router e la wallbox non è più sulla tua rete.

1. Tieni premuto il pulsante per circa 3 secondi: la spia dà **un lampeggio** ogni 2 secondi.
2. Rilascialo. La rete `nova-` compare entro pochi secondi e resta per 5 minuti. Il Wi-Fi di casa può cadere per un momento.
3. Collegati, apri `http://192.168.4.1`, poi **Impostazioni** > **Rete**.

Non si cancella nulla, e le password restano le stesse. In questi 5 minuti, chiunque nelle vicinanze che conosce la password di questo Wi-Fi può usare le [pagine aperte](#scegliere-quali-pagine-chiedono-la-password).

### Cancellare tutto

Questo cancella ogni impostazione, password, badge, totale di energia e lo storico, in modo definitivo. La wallbox non chiede la sua password per questo. Funziona anche su una scheda tolta dalla wallbox, alimentata senza il suo controller.

1. Scollega l’auto.
2. Tieni premuto il pulsante per circa 12 secondi, finché la spia dà **due lampeggi** ogni 2 secondi, poi rilascialo. Ancora non si cancella nulla.
3. La spia dà **tre lampeggi**. Entro 10 secondi, tieni di nuovo premuto il pulsante per 3 secondi, poi rilascialo. Per annullare, non fare nulla.
4. Non toccare di nuovo il pulsante finché la wallbox non si è riavviata.
5. Fai [la prima configurazione](#prima-configurazione) **subito**: fino ad allora il Wi-Fi della wallbox ha la sua password di fabbrica, `openevse`, e chiunque nelle vicinanze può scegliere la password installatore.
6. Se la schermata **Ricarica** mostra poi una pausa, tocca **Riprendi** prima della prima ricarica.

Se la wallbox non si è riavviata dopo 2 minuti, spegnila e riaccendila dall’interruttore. Se poi chiede la prima configurazione, è stata cancellata. Se no, ha rifiutato: un’auto era collegata, era mostrata un’anomalia, era in corso un aggiornamento, la memoria era in sola lettura, oppure il controller non ha risposto. Potrebbe allora essere in **Spento**: scegli di nuovo la modalità, e ricomincia senza auto. Se rifiuta ancora, resta solo il metodo USB descritto sopra.

## Se qualcosa non va

| Cosa vedi | Causa probabile | Cosa fare |
|---|---|---|
| La rete Wi-Fi `nova-` è tornata | La wallbox non raggiunge il Wi-Fi di casa da più di un minuto | Controlla il router. Per cambiare rete, collegati a `nova-`, apri `http://192.168.4.1`, poi **Impostazioni** > **Rete** |
| La wallbox non è sulla tua rete e `nova-` non c’è | La wallbox è su un’altra rete, oppure non si trova | Accendi il suo Wi-Fi con [il pulsante della scheda Wi-Fi](#riaccendere-il-wi-fi-proprio-della-wallbox) |
| Solo un errore con `origin_rejected` | Usi un nome che Nova non conosce | Apri Nova con il suo indirizzo IP, poi aggiungi il nome in **Impostazioni** > **Rete** > **Nomi host extra** e riavvia |
| **Impostazioni installatore illeggibili** | Le impostazioni salvate sono danneggiate | Imposta di nuovo la corrente massima del circuito |

Per i problemi quotidiani, vedi la [guida alla risoluzione dei problemi](troubleshooting.md).

## Impostazioni

![La schermata Impostazioni](../images/en/settings.png)

| Nella schermata Impostazioni | Cosa trovi | Chiede la password |
|---|---|---|
| **Stato della wallbox** | energia totale, temperatura, [salute della wallbox](troubleshooting.md#salute-della-wallbox), rete, versioni, avvisi | no |
| **Preferenze** (sulla schermata stessa) | **Lingua** ([aggiungine o rimuovine una](user-guide.md#scegli-la-tua-lingua)) e **Tema**: **Automatico**, **Chiaro** o **Scuro** | no |
| **Ricarica** > **Programmazione** | [ricarica nelle ore che scegli](scheduled-charging.md) | no, all’inizio |
| **Ricarica** > **Solare** | [ricarica con il surplus solare](solar-charging.md) | sì, all’inizio |
| **Ricarica** > **Limite casa** | [proteggi il tuo interruttore generale](load-shedding.md) | sì, all’inizio |
| **Ricarica** > **Veicolo** | [la batteria e l’autonomia della tua auto](vehicle.md) | sì, all’inizio |
| **Connessioni** > **Rete** | Wi-Fi di casa, password del punto di accesso, nome della wallbox (**Nome host**), **Server dell’ora**; **Nomi host extra** | sì, all’inizio; sempre per i nomi extra |
| **Connessioni** > **MQTT** e **Misure** | [il contatore di casa](home-meter.md) | sì, all’inizio |
| **Wallbox** > **Impianto elettrico** | [le tre correnti massime, livello di tensione, rilevamento del cavo](charger-settings.md), **Numero di fasi**, **Tensione per fase** (230 V in Europa, 240 V negli Stati Uniti) | sempre |
| **Wallbox** > **Sicurezza** | [i controlli di sicurezza e i contatori delle anomalie della wallbox](charger-settings.md#sicurezza) | sempre |
| **Wallbox** > **Contatore di energia** | energia totale; **Importa il totale del controller** riprende ciò che la wallbox aveva conteggiato prima; **Azzera il contatore** lo riporta a zero, in modo definitivo; [taratura della corrente](charger-settings.md#taratura-della-corrente) | sì, all’inizio |
| **Wallbox** > **Spia e schermo** | [luminosità della spia della wallbox](user-guide.md#la-spia-della-wallbox) e il suo riposo, [testo dello schermo](user-guide.md#lo-schermo-della-wallbox) e [tipo](charger-settings.md#tipo-di-schermo) | sì, all’inizio |
| **Wallbox** > **Firmware** | versioni, [aggiornamento](#aggiornare-il-firmware), [riavvio del controller](charger-settings.md#riavviare-il-controller), **Riavvia Nova**, **Ripristino di fabbrica**, [file delle impostazioni](#salvare-e-ripristinare-le-impostazioni) (chiede sempre la password) | sì, all’inizio |
| **Wallbox** > **Accesso** | password installatore, [quali pagine la chiedono](#scegliere-quali-pagine-chiedono-la-password) | sempre |

La tensione, i nomi e il server dell’ora si applicano dopo un riavvio: **Riavvia Nova** è nella stessa pagina.

**Sviluppatore** non serve per usare la wallbox. La password è la [password installatore](#la-password-installatore).
