[English](../en/troubleshooting.md) · [Tutte le guide](README.md)

# Risoluzione dei problemi

Nella schermata **Ricarica** tocca un avviso, oppure apri **Dettagli**, per vedere cosa blocca la ricarica.

- [La pagina non si apre o la wallbox mostra un guasto](#se-qualcosa-non-va)
- [La ricarica rallenta o si ferma](#perché-la-ricarica-è-limitata-o-in-pausa)
- [La wallbox è calda](#la-wallbox-è-calda) oppure [un controllo di sicurezza è disattivato](#salute-della-wallbox)
- [I valori inviati via HTTP sono rifiutati o mancano](#valori-inviati-via-http)
- [Un aggiornamento non funziona](#un-aggiornamento-non-funziona)
- [Una lingua non arriva](#una-lingua-non-arriva)
- [La mia auto aspetta il sole](solar-charging.md#messaggi-nella-schermata-ricarica) oppure [una fascia programmata](scheduled-charging.md#ora-e-fuso-orario)
- [La wallbox aspetta le letture del contatore](load-shedding.md#quando-qualcosa-non-va)
- [La prossima auto non carica](#limiti-di-sessione-e-interruzioni-di-corrente)
- [La batteria della mia auto manca o la ricarica non si ferma](vehicle.md#quando-un-limite-non-ferma-o-ferma-in-ritardo)
- [Ho dimenticato la password installatore](installation.md#hai-perso-la-password-installatore)

## Se qualcosa non va

| Cosa vedi | Causa probabile | Cosa fare |
|---|---|---|
| La pagina non si apre | Il telefono è su un’altra rete, oppure l’indirizzo IP della wallbox è cambiato | Collegati al Wi-Fi di casa. Cerca il suo indirizzo IP nell’elenco dei dispositivi del router. Controlla che la wallbox abbia corrente |
| **Nessun collegamento con la wallbox. Riconnessione…** | Il Wi-Fi è debole oppure la wallbox è spenta | Avvicinati al router e controlla l’alimentazione |
| **La wallbox ha rifiutato la connessione in tempo reale.** | Sono aperte troppe pagine o troppi dispositivi | Chiudi le altre pagine |
| **Ricarica spenta** | La modalità è **Spento** | Premi **Torna a Normale** |
| **In pausa. Premi Riprendi per ricaricare.** | Qualcuno ha messo in pausa la ricarica, oppure la wallbox era già ferma quando Nova si è riavviato | Premi **Riprendi** |
| **Premi Avvia per ricaricare.** | Hai scelto di [avviare ogni ricarica da solo](user-guide.md#avviare-ogni-ricarica-da-solo) | Premi **Avvia**. Nessun pulsante? Controlla che l’auto sia collegata |
| La ricarica non parte all’orario programmato | L’auto può essersi addormentata mentre aspettava | Controlla l’[orologio della wallbox e i giorni programmati](scheduled-charging.md). Se sono corretti, verifica se l’auto dorme |
| **Imposta prima l’orologio della wallbox.** | La wallbox non conosce l’ora | Controlla che il Wi-Fi raggiunga Internet |
| **Il controller di ricarica non risponde** | Le due parti della wallbox non comunicano più | Spegni l’interruttore della wallbox per un minuto, poi riaccendi. Questo annulla una pausa. Se persiste, chiama il tuo installatore |
| **Anomalia della wallbox** | La wallbox ha rilevato un problema elettrico | Vedi sotto |

**Anomalia della wallbox.** Apri **Dettagli** e annota il nome e il codice del guasto. Spegni l’interruttore della wallbox, poi scollega l’auto. Non toccare un cavo danneggiato. Se niente sembra bruciato, riaccendi una volta. Se il guasto torna, lasciala spenta e chiama un elettricista.

Per tutto il resto (un’altra rete Wi-Fi, una password persa, un aggiornamento), vedi la [guida alla configurazione](installation.md).

## Valori inviati via HTTP

La wallbox risponde a ogni messaggio. `{"accepted":true}` significa che ha ricevuto i valori. Altrimenti:

| Risposta | Cosa fare |
|---|---|
| `401` | Il token è sbagliato, sostituito o revocato. Controlla la riga `Bearer`, oppure [crea un nuovo token](home-meter.md#il-token) |
| `403` | Usa l’indirizzo IP della wallbox nell’indirizzo del mittente |
| `409` `inputs_changed` | Le impostazioni sono state salvate mentre il messaggio arrivava. Invialo di nuovo con un valore aggiornato |
| `400` | Il messaggio non è un semplice elenco di campi e numeri: niente unità, niente virgolette attorno a un numero, niente orario |
| `422` con un nome di campo | Quel valore non è impostato su **HTTP** nella pagina, è fuori dall’intervallo (mA invece di A, per esempio), oppure l’intervallo è nell’altra unità |
| `503` | La wallbox è occupata, per esempio durante un ripristino. Il messaggio successivo andrà bene |

**La riga dice «Il mittente non ha inviato alcun valore»:** il mittente ha inviato `null`. Controlla il suo sensore. **«Nessun dato ricevuto dal mittente per ora.»:** dall’ultimo avvio o salvataggio non è arrivato nulla. Prova con l’[esempio `curl`](home-meter.md#inviare-i-valori-via-http).

## Perché la ricarica è limitata o in pausa?

Vince sempre il limite più basso. Il messaggio nella schermata Ricarica lo indica.

| Messaggio | Cosa significa |
|---|---|
| **Fermata dopo …, come richiesto.** | [Il limite di questa ricarica](user-guide.md#fermare-questa-ricarica-dopo-un-tempo-o-unenergia) è raggiunto |
| **Fermata a …, come richiesto.** | [Il livello di batteria o l’autonomia che hai scelto](vehicle.md#fermati-a-un-livello-della-batteria-o-a-unautonomia) è raggiunto |
| **In attesa di un nuovo valore dall’auto.** | [Nova si ferma al prossimo nuovo valore dell’auto](vehicle.md#quando-un-limite-non-ferma-o-ferma-in-ritardo) |
| **Il tuo limite imposta il massimo.** | Hai scelto tu questo limite. Alzalo se vuoi |
| **Limite dell’installazione** | Il massimo impostato dall’installatore |
| **Il cavo limita la ricarica** | Il cavo di ricarica non può portare di più: [rilevamento del cavo](charger-settings.md#rilevamento-del-cavo) |
| **Wallbox calda: corrente ridotta a …** | [La wallbox si protegge dal calore](#la-wallbox-è-calda) |
| **Limite del controller** | Il [massimo del controller](charger-settings.md#le-tre-correnti-massime) |
| **Limite per la comunicazione con il controller** | Un limite di sicurezza quando Nova perde il contatto con il controller |
| **Avvicina il badge per ricaricare.** | La wallbox [chiede un badge](badges.md) |
| Un messaggio sul **sole** | Modalità **Solare**: vedi [Ricarica solare](solar-charging.md#messaggi-nella-schermata-ricarica) |
| Un messaggio sulla **programmazione**, una fascia o un **obiettivo** | Modalità **Programmata**: vedi [Ricarica programmata](scheduled-charging.md) |
| Un messaggio sulla tua **casa** o sul tuo **contatore** | [Il limite casa](load-shedding.md) protegge l’interruttore generale di casa |
| **Anomalia della wallbox** | La wallbox si è fermata per sicurezza. Vedi [la tabella sopra](#se-qualcosa-non-va) |

Un’etichetta **avvisi** in alto nella schermata Ricarica significa che qualcosa richiede la tua attenzione. Toccala per leggere di più.

## Un aggiornamento non funziona

Apri **Impostazioni** > **Firmware**. La versione in uso cambia solo se l’aggiornamento è riuscito.

| Cosa dice la pagina | Cosa fare |
|---|---|
| **Ricerca non riuscita** | Controlla che il telefono o il computer abbiano Internet. Oppure invia il file di aggiornamento |
| **La wallbox non raggiunge GitHub o la connessione è troppo lenta** | Controlla che il router abbia Internet e che il Wi-Fi raggiunga bene la wallbox. Oppure invia il file di aggiornamento |
| **Questa versione non è ancora pronta** | Aspetta dieci minuti e controlla di nuovo |
| **È in corso una ricarica** | Tocca **Pausa** nella schermata **Ricarica**, poi riprova |
| **Nessun aggiornamento in corso** | La richiesta non è arrivata alla wallbox. Riprova |
| **L’aggiornamento non è stato completato** oppure **Download non riuscito** | Riprova più tardi, oppure invia il file di aggiornamento |

[Come aggiornare](user-guide.md#aggiorna-nova) · [Invia un file](installation.md#aggiornare-il-firmware)

## Una lingua non arriva

[Come funzionano le lingue](user-guide.md#scegli-la-tua-lingua)

| Cosa vedi | Cosa fare |
|---|---|
| Nessun pulsante della lingua in alto | I pulsanti compaiono solo quando la wallbox è sul tuo Wi-Fi di casa e la sua rete `nova-` è spenta. Se una volta hai premuto **English**, scegli sotto **Impostazioni** > **Lingua** |
| **La wallbox non raggiunge Internet.** | Controlla che il router abbia Internet. Subito dopo l’avvio della wallbox, aspetta un minuto. Senza Internet resta in inglese |
| **Riprova dopo la ricarica.** | MQTT è attivo e l’auto sta caricando. Aspetta la fine, oppure tocca **Pausa**, poi scegli di nuovo la lingua |
| **Prima rimuovi una lingua.** | Una scheda Wi-Fi con 4 MB di memoria ne tiene tre. Rimuovine una sotto **Impostazioni** |
| **Troppi tentativi. Riprova più tardi.** | Aspetta fino a un’ora |
| **Wallbox occupata. Riprova.** oppure **Download non riuscito.** | Aspetta qualche minuto e, se è in corso un aggiornamento, aspetta che finisca. Poi riprova |
| Alcuni testi sono in inglese dopo un aggiornamento | Apri la pagina quando nessuna ricarica è in corso, con Internet attivo sulla wallbox |

## La wallbox è calda

Sopra circa 65 °C all’interno, la wallbox abbassa da sola la corrente, fino a 6 A se serve. La ricarica prosegue, più lenta. La corrente normale torna quando si è raffreddata a circa 60 °C. Se si scalda ancora di più, la ricarica si ferma con un guasto.

- Al sole pieno o in una scatola chiusa, dalle ombra e aria.
- Scegliere un [limite di corrente](user-guide.md#impostare-un-limite-di-ricarica) più basso riduce anche il calore.
- Se succede con clima fresco, o se senti odore di bruciato o vedi un segno sul cavo o sulla spina, spegni l’interruttore e chiama un elettricista. Un filo allentato si scalda.

## Salute della wallbox

Apri **Impostazioni** > **Stato della wallbox**. La sezione **Salute della wallbox** mostra quanti guasti la wallbox ha contato dalla fabbricazione e quali controlli di sicurezza sono attivi.

| Contatore | Cosa conta |
|---|---|
| **Dispersioni di corrente rilevate** | L’elettricità è sfuggita da qualche parte che non è l’auto, e la wallbox ha tolto l’alimentazione |
| **Anomalie di terra** | La wallbox non ha trovato il collegamento di terra della casa |
| **Anomalie di relè incollato** | L’interruttore interno alla wallbox non si è aperto quando avrebbe dovuto |

Questi contatori non scendono mai da soli, e si fermano a circa 250. Un numero vecchio non è di per sé un problema: su alcune wallbox, una semplice interruzione di corrente aggiunge una mancanza di terra. Guarda se un numero **sale**. Se sale, chiama un elettricista. Per un relè bloccato, spegni prima l’interruttore.

**Un controllo di sicurezza è disattivato.** Una delle protezioni della wallbox è stata spenta nelle sue impostazioni. Chiedi al tuo installatore perché, e falla riattivare ([cosa fa ogni controllo](charger-settings.md#sicurezza)). Il test del differenziale può essere disattivato senza che compaia un avviso: non serve quando il circuito ha già un proprio differenziale.

**Non comunicato** significa che la wallbox non ha questo controllo, oppure che Nova non può saperlo.

## Limiti di sessione e interruzioni di corrente

**Per continuare la ricarica**, aspetta 30 secondi, poi tocca **Riprendi senza limite** oppure premi brevemente il pulsante della wallbox. Puoi anche impostare un nuovo limite. La ricarica riprende poi, a meno che tu non l’abbia messa in pausa.

Scollegare l’auto, oppure scegliere **Limite di ricarica** > **Questa ricarica** > **Togli il limite**, cancella il limite. Togliere un limite già raggiunto può far ripartire la ricarica. **Riprendi**, **Boost** o uscire da **Spento** cancellano anch’essi un limite raggiunto.

Una pausa, un cambio di modalità o un guasto lasciano in vigore un limite attivo finché non viene raggiunto.

**Dopo un’interruzione di corrente o un riavvio**

- Il limite c’è ancora. Un limite già raggiunto viene salvato subito, e la ricarica resta ferma.
- Un limite non ancora raggiunto può contare di nuovo fino a 5 minuti di ricarica: l’auto riceve allora un po’ di più.
- Un limite impostato o tolto negli ultimi 30 secondi prima del taglio può andare perso, oppure tornare.
- Se hai cambiato auto durante il taglio, la wallbox non sempre può accorgersene.

**Quando la prossima auto non carica.** Di solito basta scollegare. Dopo un’interruzione di corrente o un riavvio, la wallbox può non aver visto l’auto andarsene, per esempio quando nella wallbox è impostato un timer di ritardo. Premi **Riprendi senza limite** o **Riprendi**.

## Programmazione dopo un’interruzione di corrente

La ricarica può superare l’obiettivo di fino a cinque minuti di ricarica. Se hai cambiato auto durante l’interruzione e la ricarica è rimasta sospesa, Nova può ancora contare l’energia dell’auto precedente. Controlla l’obiettivo prima di alzarlo o di avviare un **Boost**.
