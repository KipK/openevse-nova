[English](../en/load-shedding.md) · [Tutte le guide](README.md)

# Perché la ricarica rallenta in casa?

La ricarica rallenta quando accendi il forno? È il **Limite casa**. Quando è attivo, Nova regola la ricarica in base a quanta potenza usa la casa, per aiutarti a restare nel limite della tua fornitura.

Se resta troppo poca potenza, la ricarica va in pausa. **Non serve riavviarla.** Quando c’è di nuovo abbastanza potenza, l’auto può impiegare circa 30 secondi a riprendere la ricarica.

Il **Limite casa** impiega un po’ a reagire. **Non sostituisce il tuo interruttore generale.**

[Capire un messaggio del contatore](#quando-qualcosa-non-va) · [Configurare il limite casa](#configurazione-rapida)

## Un esempio

Una fase, un contratto da 6 kVA (limite 6000, 230 V, una wallbox da 32 A).

| La casa, senza l’auto | L’auto riceve |
|---|---|
| consuma 1.200 W | 20 A |
| più un forno (2.000 W) | 12 A |
| più un bollitore (2.000 W) | una pausa: resta meno di 6 A |
| il bollitore si spegne | 12 A |

---

## Configurazione del limite casa per l’installatore

### Configurazione rapida

Segui i passaggi in quest’ordine. Se salvi il limite casa prima che arrivino i valori del contatore, la ricarica va in pausa o scende a 6 A finché non arrivano. Queste pagine chiedono la password installatore, a meno che tu non le [abbia lasciate aperte](installation.md#scegliere-quali-pagine-chiedono-la-password).

1. [Collega il contatore](home-meter.md), via MQTT o [via HTTP](home-meter.md#inviare-i-valori-via-http). Accendi un bollitore da 2.000 W e controlla che la **Potenza di rete** salga di circa 2.000 W. Senza pannelli solari, non dovresti mai vedere `La casa immette`. Se uno dei due controlli fallisce, fai verificare la configurazione prima di continuare.
2. **Controlla i limiti della wallbox.** In **Impostazioni** > **Impianto elettrico**, controlla **Corrente massima del circuito** e **Numero di fasi**, poi **Salva**. Descrivono la wallbox, non la casa: devono corrispondere a quanto ha installato l’elettricista. Nova non può salvare il limite casa prima di questo passaggio. Se Nova dice che non riesce a leggere i limiti salvati, imposta di nuovo la corrente massima, controlla il numero di fasi e spunta **Confermo il numero di fasi.** e **Confermo la messa in servizio.**
3. Apri **Impostazioni** > **Limite casa** e attiva **Attiva il limite casa**.
4. Inserisci in **Limite di potenza (W o VA)** la potenza del tuo contratto di fornitura:

   | Il tuo contratto | Valore da inserire |
   |---|---|
   | 6 kVA | 6000 |
   | 9 kVA | 9000 |
   | 12 kVA | 12000 |

   Nova non aggiunge un margine proprio. Se ne vuoi uno, inserisci un numero più basso.

5. **Trifase?** Se il tuo contatore fornisce gli ampere di ogni fase, compila anche **Limite di corrente per fase (A)**: una fase può essere sovraccarica mentre il totale sembra a posto.
6. Premi **Salva**. Lascia le altre impostazioni come sono.

Con una fase e un contratto da 9 kVA, hai inserito un solo numero: 9000.

![La pagina del limite casa con un limite di potenza di 9000](../images/en/load-shedding.png)

### Se il contatore si ferma

Nova attende 90 secondi per impostazione predefinita, poi fa ciò che hai scelto in **Quando i valori del contatore smettono di arrivare**:

- **Metti in pausa la ricarica**: la scelta sicura, e quella abituale.
- **Ricarica a 6 A**: circa 1.400 W su una fase, oppure 4.100 W su tre fasi. Nova non vede più la tua casa. Sceglila solo se la casa e l’auto insieme non possono mai superare il limite a quella potenza. Se gli ultimi valori non lasciavano spazio all’auto, la ricarica resta in pausa. Ma dopo un riavvio, Nova li ha dimenticati: l’auto può caricare a 6 A anche se la casa consuma troppo.

Quando il contatore torna a funzionare, la ricarica torna normale da sola.

### Le altre impostazioni

**Limite di corrente per fase (A).** Con una fase e un contatore che fornisce la potenza, lascialo vuoto. Compilalo quando:

- hai una fase e il contatore fornisce ampere ma non potenza. Esempio: un interruttore generale da 45 A, inserisci `45`;
- hai tre fasi. Esempio: un interruttore generale 3 × 25 A, inserisci `25`.

Usa l’**interruttore generale** della casa, non quello della wallbox. Una scritta come 15/45 indica un intervallo: guarda a quanto è impostato l’interruttore. Se il tuo contratto è più basso dell’interruttore, inserisci gli ampere del contratto (9 kVA su una fase: 45. 12 kVA su tre fasi: 20).

Conta tutto ciò che è sulla fase, auto compresa. Richiede la corrente di ogni fase usata dalla wallbox, in **Misure**. Con entrambi i limiti impostati, vince il più restrittivo. Se il contatore invia gli ampere in ritardo, usa solo il limite di potenza ([come controllare](home-meter.md#valori-in-ritardo)).

**Valore del contatore troppo vecchio dopo (secondi).** Circa tre volte il tempo tra due valori del contatore: `90` per uno ogni 30 secondi. Un valore più lungo fa notare a Nova un contatore fermo più tardi.

**Attendi prima di aumentare la corrente (secondi).** Lascia `60`. Nova accelera solo dopo che la potenza è stata libera per tutto quel tempo. Un’attesa più breve può far superare il limite alla casa. Non ritarda mai la riduzione.

**Un limite che cambia durante la giornata.** La tua domotica può abbassare il limite di potenza, per esempio nelle ore di punta: vedi [Limite di potenza ricevuto](home-meter.md#limite-di-potenza-ricevuto). Via MQTT invialo conservato; via HTTP, una volta per ogni cambiamento. Dopo un riavvio o un salvataggio delle impostazioni, si applica il tuo limite configurato finché non arriva di nuovo.

**W o VA.** Alcuni contatori forniscono VA invece di W. Nova conta 1 VA come 1 W. Non convertire nulla.

### Il segnale di superamento del limite

Facoltativo. Alcuni contatori inviano la potenza in ritardo, ma possono dire subito che la potenza impegnata è superata. Con questo segnale acceso/spento, Nova rallenta prima. Per configurarlo, vedi [Inviare il segnale di superamento del limite](home-meter.md#inviare-il-segnale-di-superamento-del-limite).

Il segnale può solo abbassare la corrente. **Non sostituisce il contatore**: servono ancora il limite di potenza e i valori del contatore. **E non garantisce nemmeno che la corrente non salti.**

Mentre il segnale è attivo:

- Un valore del contatore sopra il limite abbassa la corrente della quantità giusta, come di consueto.
- Se entro **Ritardo prima di 6 A** (15 secondi) non ne arriva nessuno, la ricarica scende a 6 A.
- Se ne arriva uno, il ritardo riparte, una volta sola. Se il segnale è ancora attivo alla sua fine, la ricarica scende a 6 A.
- A 6 A, la ricarica prosegue finché il contatore invia valori recenti entro il limite. Se il segnale è ancora attivo dopo un altro ritardo uguale e non c’è alcun valore recente, la ricarica va in pausa finché il segnale non si spegne, anche se il contatore torna subito.
- La corrente non aumenta mai.

Quando il segnale è spento, valgono le regole consuete. Una ricarica che il segnale aveva messo in pausa attende prima **Attendi prima di aumentare la corrente** (60 secondi). Poi riparte a 6 A, vi resta almeno altrettanto a lungo, e accelera.

Un `ON` vale al massimo 15 minuti, a meno che non venga inviato di nuovo.

**Quale ritardo?** Lascia 15 secondi. Esempio con un’auto da 7,4 kW:

| Auto a 6 A al più tardi, con un ritardo di | 15 secondi | 10 secondi |
|---|---|---|
| nessun valore del contatore sopra il limite | dopo 23 secondi | dopo 18 secondi |
| uno arriva in ritardo, appena sopra il limite | dopo 38 secondi | dopo 28 secondi |

Con un contratto da 6 kVA già pienamente usato, il contatore può staccare la fornitura dopo circa 24 secondi (calcolato). Lì, 10 secondi danno più margine, al prezzo di qualche calo a 6 A non necessario.

**Stesso limite per entrambi.** Dai a Nova lo stesso **Limite di potenza** di cui il segnale avvisa, di solito il tuo contratto. Se quello di Nova è più alto, il superamento può continuare mentre l’auto carica a 6 A.

### Se Nova si riavvia

Se Nova aveva messo in pausa la ricarica, se lo ricorda, e la ricarica riprende da sola quando c’è spazio. Vale anche dopo un’interruzione di corrente.

Ma un’interruzione di corrente annulla una pausa che hai messo con **Pausa**. Per tenere la wallbox ferma, scegli la modalità **Spento**.

A volte Nova non è sicuro di aver messo in pausa la ricarica da sé. Allora mostra `In pausa. Premi Riprendi per ricaricare.`, e attende **Riprendi**. Può succedere se avevi premuto **Pausa** prima del riavvio, dopo due riavvii ravvicinati, oppure dopo un aggiornamento non riuscito.

### Quanto velocemente reagisce Nova

- **Rallentamento**: subito, al valore successivo del contatore. Con un apparecchio acceso, entro circa 15–45 secondi, a seconda della frequenza con cui invia il contatore. Più cambiamenti ravvicinati possono richiedere fino a circa 2 minuti.
- **Accelerazione**: circa 60–90 secondi dopo che la potenza si libera, a volte di più.
- **Ripartenza dopo una pausa**: circa 30 secondi dopo che c’è di nuovo spazio.

Perché il contatore funzioni bene, deve inviare un valore a intervalli fissi, anche quando nulla cambia, e ogni valore deve arrivare a Nova entro 10 secondi. Non deve inviare una media su diversi minuti.

### Quando qualcosa non va

Questi messaggi compaiono nella schermata **Ricarica**. Per gli altri, come `In pausa. Premi Riprendi per ricaricare.`, vedi la [guida utente](user-guide.md#if-something-is-wrong). Se hai scelto **Ricarica a 6 A**, possono iniziare con `Ricarica a 6 A:` o `Limitata a 6 A:`.

| Cosa vedi | Perché | Cosa fare |
|---|---|---|
| `In pausa: il contatore non invia un valore recente. Riprende da sola.` | Il contatore è spento, oppure invia troppo di rado | In **Cosa vede Nova**, controlla quanto è vecchio ogni valore. Nessun valore nuovo: controlla il contatore. I valori arrivano lentamente: aumenta **Valore del contatore troppo vecchio dopo (secondi)** |
| `In pausa: in attesa della seconda misura del contatore. Riprende da sola.` | Nova si è appena riavviato, oppure sono state salvate le impostazioni del contatore | Attendi fino a un minuto e mezzo |
| `In pausa: la casa consuma troppo. Riprende da sola.` | Un’auto non può caricare sotto 6 A | Spegni qualcosa, oppure attendi |
| `In pausa: il segnale di superamento del limite. Riprende da sola.`, oppure `Ricarica a 6 A: il segnale di superamento del limite.` | Il tuo contatore o la tua domotica dice che il limite della fornitura è superato | Spegni qualcosa, oppure attendi. Se persiste, controlla il valore di **Segnale di superamento del limite** in **Misure** |
| La ricarica si ferma e riparte spesso | Quello che resta è vicino a 6 A | Usa meno apparecchi mentre l’auto carica |
| `In pausa: un valore del contatore non è configurato.` oppure `nessun valore del contatore configurato` | Un limite è impostato, ma gli manca il valore | La pagina **Limite casa** dice quale. Aggiungi il suo topic in **Misure**, oppure svuota quel limite |
| `In pausa: il contatore invia un valore illeggibile. Riprende da sola.` | Il contatore ha inviato una parola come «unavailable», oppure un numero impossibile | Controlla il contatore nella tua domotica |
| La casa supera il limite per un po’ | I valori arrivano in ritardo, oppure la tensione è sbagliata | Vedi [Valori in ritardo](home-meter.md#valori-in-ritardo) e [Tensione](home-meter.md#tensione) |
| **Impostazioni MQTT illeggibili** | Le impostazioni del contatore salvate sono danneggiate | [Inseriscile di nuovo](home-meter.md#se-le-impostazioni-sono-andate-perse) |
| `In pausa: le impostazioni del limite casa sono andate perse.` | Le impostazioni salvate sono danneggiate | Controlla e salva **Corrente massima del circuito**, poi compila di nuovo il **Limite casa** e salva |
