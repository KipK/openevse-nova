[English](../en/charger-settings.md) · [Tutte le guide](README.md)

# Le impostazioni del controller

Il **controller** è la parte della wallbox che gestisce la ricarica e i controlli di sicurezza; Nova lo comanda. Questa guida spiega le sue impostazioni. È per l’installatore, o per chi conosce la password installatore.

[Correnti massime](#le-tre-correnti-massime) · [Tensione](#livello-di-tensione) · [Cavo](#rilevamento-del-cavo) · [Sicurezza](#sicurezza) · [Taratura](#taratura-della-corrente) · [Riavvio](#riavviare-il-controller)

Ogni impostazione si salva da sola, e la pagina poi mostra il valore letto di ritorno dalla wallbox. Scollega l’auto prima di cambiare un’impostazione del controller: con l’auto collegata sono in grigio. **Non disponibile su questa wallbox** oppure **Questa wallbox non permette di cambiare questa impostazione.**: la tua wallbox non la offre.

## Le tre correnti massime

Si trovano in **Impostazioni** > **Impianto elettrico**: la prima sotto **Impostazioni di Nova**, le altre due sotto **Impostazioni del controller (modulo EVSE)**. Esempio: un circuito da 20 A e una wallbox da 32 A.

| Impostazione | Cosa protegge | Nell’esempio |
|---|---|---|
| **Corrente massima del circuito** | i cavi e l’interruttore del circuito: Nova non chiede mai di più. È quella da cambiare se cambia il circuito | 20 |
| **Massimo del controller** | il circuito in ogni momento, anche quando Nova non comanda la wallbox, per esempio subito dopo un riavvio | 20 o meno |
| **Massimo dell’hardware** | la wallbox stessa | 32 |

- Il cursore del circuito si ferma al massimo dell’hardware: la wallbox non può dare di più. Quello del controller si ferma al più basso dei due. Per alzarlo, alza prima quello del circuito, se i cavi e l’interruttore del circuito lo consentono.
- Tieni il massimo del controller non più alto di quello del circuito. Se è più basso, limita anche lui la ricarica. Se è più alto, la pagina ti avvisa.
- Il massimo dell’hardware è la portata stampata sulla wallbox, **non quella del circuito**. Può essere impostato **una sola volta**, e solo se non lo è mai stato: altrimenti la pagina lo mostra senza permetterti di cambiarlo. **Salva** funziona solo dopo aver spostato il cursore, anche tornando allo stesso valore. Un valore troppo basso non si può più correggere.

## Livello di tensione

**120 V** oppure **da 208 a 240 V** (il caso in Europa). Per cambiarla, scegli prima la modalità **Spento** nella schermata **Ricarica**. Poi controlla il massimo del controller prima di uscire da **Spento**.

## Rilevamento del cavo

Con il rilevamento attivo, la wallbox legge quanta corrente può portare il cavo di ricarica.

- **Attivalo** per una presa che accetta un cavo staccabile.
- **Lascialo disattivato** se il cavo è fisso alla wallbox: potrebbe rifiutare la ricarica, con l’anomalia **Portata del cavo non trovata**. Allora scollega l’auto e disattivalo.

Quando il cavo regge meno degli altri limiti, la schermata Ricarica mostra **Il cavo limita la ricarica a …**. Vince sempre il limite più basso ([i messaggi](troubleshooting.md#perché-la-ricarica-è-limitata-o-in-pausa)).

## Sicurezza

**Impostazioni** > **Sicurezza** chiede sempre la password. Lascia attivi tutti i controlli. **Un controllo che continua a fallire è un motivo per chiamare un elettricista, non per disattivarlo.**

| Controllo | Cosa fa | Senza di lui |
|---|---|---|
| **Test del differenziale** | controlla che la protezione della wallbox contro le dispersioni di corrente funzioni | quella protezione non viene più controllata |
| **Controllo del diodo** | verifica che all’estremità del cavo ci sia un vero veicolo | la wallbox non lo verifica più |
| **Controllo della ventilazione** | rifiuta di caricare un veicolo che richiede un locale ventilato | lo carica comunque |
| **Controllo della terra** | controlla il collegamento a terra | la wallbox può caricare senza terra |
| **Controllo del relè incollato** | controlla che l’interruttore interno della wallbox si apra | la spina può restare sotto tensione senza veicolo, e nulla ti avvisa |
| **Controllo della temperatura** | riduce o ferma la ricarica quando la wallbox è troppo calda | non lo fa più |
| **Controllo della sovracorrente** | ferma un veicolo che assorbe più del consentito | non viene più fermato |
| **Blocco all’avvio** | dopo un riavvio, la wallbox attende Nova prima di caricare | la wallbox può avviare una ricarica da sola, anche in **Spento** o in pausa, alla sua massima corrente, finché Nova non prende il controllo |

Per disattivare un controllo, leggi la frase mostrata, poi premi **Disattiva**. La wallbox mostra allora l’avviso **Una protezione è disattivata**, tranne per il test del differenziale. Per disattivare il **Blocco all’avvio**, la pagina può chiederti prima di scegliere la modalità **Spento**.

- **Test del differenziale**: disattivalo solo se il circuito ha un proprio differenziale. Poi [riavvia il controller](#riavviare-il-controller) prima della ricarica successiva.
- **Relè incollato**: se il relè è incollato, la spina può essere sotto tensione adesso. Stacca il circuito dall’interruttore e fai controllare il relè.
- **Temperatura e sovracorrente**: su alcuni controller questi due controlli sono un’unica impostazione. Disattivarne uno, o attivarlo, fa lo stesso con l’altro, e la pagina mostra entrambi. Se il controllo della sovracorrente non si riattiva, attiva prima il controllo della temperatura.
- Se la wallbox segnala ancora un’anomalia dopo aver disattivato un controllo, la pagina ti chiede di riavviare il controller.

**Contatori delle anomalie**: un numero che sale indica un problema, chiama un elettricista ([cosa contano](troubleshooting.md#salute-della-wallbox)). **Azzera** cancella anche il totale di energia del controller; quello di Nova viene mantenuto.

## Taratura della corrente

In **Impostazioni** > **Contatore di energia**. L’energia conteggiata, il limite casa e il controllo della sovracorrente si basano su questa misura: cambiala solo se una pinza amperometrica mostra una differenza.

- **Fattore di scala**: più è alto, più è grande la corrente misurata.
- **Offset (mA)**: una correzione fissa in milliampere, sottratta alla corrente misurata. Nella maggior parte dei casi, lascia il valore mostrato.

Una pinza amperometrica misura un solo filo, in un quadro o in una scatola: lascia il lavoro a un elettricista.

1. **Annota entrambi i valori mostrati**, per esempio 220 e 0.
2. Avvia una ricarica. Confronta la **Corrente misurata** (schermata Ricarica, **Dettagli**) con la pinza: per esempio Nova 15 A, pinza 16 A.
3. Scollega l’auto. Nell’esempio Nova legge troppo poco: alza un po’ il fattore, per esempio a 230. Se Nova leggeva troppo, abbassalo. Premi **Salva**.
4. Ricollega l’auto, confronta di nuovo e regola finché i due valori sono vicini.

**Per tornare indietro**, inserisci i valori che hai annotato e salva. Alcuni controller più vecchi memorizzano male un offset negativo: il valore mostrato dopo il salvataggio non è allora quello che hai inserito. Inserisci 0 come offset e salva.

## Tipo di schermo

In **Impostazioni** > **Spia e schermo**, **Tipo di schermo**: scegli **Colore** o **Monocromatico**, per corrispondere allo schermo della tua wallbox.

## Riavviare il controller

In **Impostazioni** > **Firmware**, premi **Riavvia il controller**, poi **Conferma il riavvio**. Attendi fino a 25 secondi.

È utile dopo un test del differenziale fallito, o dopo aver disattivato un controllo. Non riavvia Nova, non cambia alcuna impostazione e non ripara nulla: se la causa è ancora lì, l’anomalia torna. Una ricarica in pausa resta in pausa.

| Messaggio | Cosa fare |
|---|---|
| **Metti prima in pausa la ricarica.** | Premi **Pausa** nella schermata Ricarica |
| **Scollega prima il veicolo.** | Scollegalo. Con un’anomalia di relè incollato, stacca il circuito dall’interruttore prima di toccare la spina |
| **Attendi un minuto, poi riprova.** | Attendi |
| **Stacca il circuito dall’interruttore e fai controllare il relè.** | Fallo, senza riprovare |
| **Spegni e riaccendi la wallbox dall’interruttore.** | Fallo. Questo annulla una pausa |
| **La risposta è andata persa.** | Il riavvio potrebbe essere avvenuto. Guarda la schermata Ricarica prima di riprovare |
| **Segnala un’anomalia: …** | Il controller si è riavviato ma resta un’anomalia: vedi [risoluzione dei problemi](troubleshooting.md#se-qualcosa-non-va) |
