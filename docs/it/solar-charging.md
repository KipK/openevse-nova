[English](../en/solar-charging.md) · [Tutte le guide](README.md)

# Ricaricare con la potenza solare

Collega l’auto e scegli **Solare** nella schermata **Ricarica**. Nova regola la ricarica per usare la potenza che resta dopo i consumi di casa. Non vedi **Solare**? Controlla la [configurazione](#configurazione-rapida).

## Perché l’auto aspetta?

La ricarica parte dopo circa uno o due minuti di surplus costante. Con le impostazioni tipiche, il minimo di 6 A richiede circa **1.400 W su una fase** oppure **4.100 W su tre fasi**. Dare la priorità alla batteria di casa alza questa soglia.

Anche dopo aver toccato **Riprendi**, l’auto attende abbastanza sole.

## Userò energia dalla rete?

Potrebbe succedere. Quando passa una nuvola, Nova continua a caricare a 6 A per cinque minuti per impostazione predefinita. La rete può fornire la differenza. Se la nuvola resta, la ricarica va in pausa e riprende da sola quando c’è abbastanza potenza in eccesso.

Le tue impostazioni possono anche [consentire una potenza di rete extra](#potenza-di-rete-accettata), anche di notte.

## Parti presto?

- Per caricare subito, tocca [**Boost**](scheduled-charging.md#mi-serve-lauto-adesso).
- Per completare la carica di notte, [programma la ricarica fuori picco](scheduled-charging.md#sole-di-giorno-completamento-di-notte).
- Per tenere la ricarica spenta dopo un’interruzione di corrente, scegli **Spento**.

## Messaggi nella schermata Ricarica

![La schermata Ricarica in modalità Solare: 2,5 kW, che segue il sole fino a 11 A](../images/en/solar.png)

| Cosa vedi | Cosa significa |
|---|---|
| `Segue il sole: fino a …` | L’auto carica con il surplus |
| `Sole insufficiente: 6 A ancora per …, poi pausa.` | Una nuvola |
| `Nessuna ricarica. Parte da sola con abbastanza sole. Boost ricarica subito.` | In attesa. Per caricare subito, premi **Boost**, oppure scegli **Normale** |
| `A 6 A, pausa tra …` oppure `Ricarica in pausa:`, seguito da un motivo | Non arriva alcun valore utilizzabile. Controlla il contatore o la domotica, e **Impostazioni** > **Misure** |
| `La ricarica solare è disattivata: scegli Normale o Spento.` | L’impostazione **Solare** è disattivata |

---

## Configurazione solare per l’installatore

### Configurazione rapida

Le pagine delle impostazioni chiedono la password installatore, a meno che tu non le [abbia lasciate aperte](installation.md#scegliere-quali-pagine-chiedono-la-password).

1. [Collega il contatore elettrico a Nova](home-meter.md), via MQTT o [via HTTP](home-meter.md#inviare-i-valori-via-http). Per seguire il surplus, la lettura deve mostrare sia i prelievi sia le immissioni.
2. **Controlla i limiti della wallbox.** In **Impostazioni** > **Impianto elettrico**, controlla **Corrente massima del circuito** e **Numero di fasi**, poi **Salva**.
3. Apri **Impostazioni** > **Solare** e attiva **Attiva la ricarica solare**.
4. Scegli **Cosa segue Nova**: vedi [Quale scelta per la tua casa](#quale-scelta-per-la-tua-casa).
5. Con una batteria di casa, imposta **Batteria di casa**: vedi [Batteria di casa](#batteria-di-casa). Lascia le altre impostazioni come sono, e premi **Salva**.
6. **Controlla il verso.** La pagina mostra una riga come `In questo momento: 1.200 W vanno in rete`. Confrontala con il contatore.
7. **Controlla che il contatore veda l’auto.** Collega l’auto e caricala in modalità **Normale**. Con sole costante, attendi un nuovo valore nella pagina **Solare**: la rete deve ricevere meno, oppure fornire di più.
   - Se si muove nel verso opposto, il segno è sbagliato. Cambialo dove il valore viene inviato. Con l’[automazione solare per Linky](home-meter.md#linky-con-pannelli-solari), scambia `apparent_power` e `injected_v_a` nel `payload`.
   - Se la lettura resta uguale, controlla se la batteria di casa sta alimentando l’auto. Altrimenti il contatore potrebbe non vedere il consumo dell’auto. Risolvi questo problema prima di usare **Solare**.
8. Nella schermata **Ricarica**, scegli la modalità **Solare**.

Con **Potenza solare per l’auto**, non c’è un dato di rete. Controlla invece che il valore nella pagina **Solare** corrisponda alla sua fonte. Se è la tua domotica a calcolarlo, il valore non deve calare solo perché l’auto carica.

### Quale scelta per la tua casa

Alcune case immettono poca energia in rete, o nessuna: l’impianto fotovoltaico riduce allora la produzione dei pannelli. Chiedi al tuo installatore solare se non lo sai.

| La tua casa | **Cosa segue Nova** |
|---|---|
| Il tuo contatore mostra il surplus immesso in rete | **Potenza immessa in rete** (la scelta più comune) |
| Immetti in rete, ma il contatore che invii a Nova non lo mostra | **Potenza solare per l’auto**, con la potenza dei pannelli. Nova non sottrae ciò che consuma la casa |
| La tua immissione è limitata a meno di 1.380 W (4.140 W su tre fasi) | **Potenza immessa in rete**, con abbastanza [potenza di rete accettata](#potenza-di-rete-accettata) da colmare la differenza. Esempio su una fase: immissione limitata a 1.000 W, accetti 400 W. Non con **Prima la batteria** |
| Non si immette mai in rete (immissione zero), nessuna batteria | **Potenza solare per l’auto**, [calcolata dalla tua domotica](home-meter.md#immissione-zero) |
| Immissione zero con batteria di casa | Lo stesso. Sottrai prima ciò che la batteria deve ricevere |

Con **Prima la batteria**, il limite di immissione considerato troppo basso è 1.580 W (4.340 W su tre fasi).

Con immissione limitata o zero, non inviare a Nova la potenza prodotta dai pannelli: i pannelli sono ridotti, quindi questo dato non mostra ciò che potrebbero dare.

### Batteria di casa

Questa impostazione esiste solo con **Potenza immessa in rete**.

- **Nessuna**: non hai una batteria.
- **Prima la batteria**: la batteria si carica prima dell’auto. Nova lascia per questo circa 200 W alla rete. L’auto parte quando vanno in rete circa 1.580 W (4.340 W su tre fasi). Il valore della **Potenza della batteria** è facoltativo; con questo valore, Nova reagisce più in fretta quando la batteria alimenta la casa.
- **Prima l’auto**: la potenza che carica la batteria conta anche per l’auto. Nova ha bisogno del valore della **Potenza della batteria**. La batteria può anche fornire la [potenza di rete accettata](#potenza-di-rete-accettata).

Per inviare il valore della batteria, vedi [Potenza della batteria](home-meter.md#potenza-della-batteria).

**Uno scaldabagno che usa il tuo surplus** (un deviatore solare): con **Prima la batteria**, mantiene la sua priorità sull’auto finché l’acqua non è calda.

**Batteria di casa ancora bassa nelle giornate di sole?** Scegli **Spento** per dare alla batteria il tempo di caricarsi.

**Contatore in VA**, come un Linky: con **Prima la batteria**, Nova ha bisogno di un valore di rete in W, altrimenti la batteria può cedere la sua energia all’auto. Come **Potenza di rete**, invia la lettura di rete del sistema a batteria, se ne ha una (in W). Se no, vedi [la correzione per un Linky](home-meter.md#linky-con-pannelli-solari). Senza batteria, oppure con **Prima l’auto**, i VA funzionano così come sono.

### Potenza di rete accettata

**Potenza di rete accettata (W o VA)** è quanta potenza acconsenti a prelevare dalla rete perché l’auto raggiunga 6 A. È 0 finché non la cambi.

Sopra i 6 A, solo la potenza solare aggiuntiva aumenta la corrente di ricarica. Ecco come funziona una quota di 700 W su una fase.

| Surplus | L’auto riceve |
|---|---|
| 500 W | nulla: 500 + 700 W sono meno di quanto serve a 6 A |
| 900 W | 6 A con un completamento dalla rete |
| 2.300 W | 10 A, solo dal sole |

**Da 1.380 W accettati** (4.140 W su tre fasi), l’auto carica a 6 A senza alcun sole, **anche di notte**.

Per caricare a 16 A con sole e rete insieme, usa la modalità **Normale** con un [limite di ricarica](user-guide.md#impostare-un-limite-di-ricarica) di 16 A. La potenza solare disponibile viene comunque usata, e la rete fornisce il resto. Anche una batteria di casa può alimentare l’auto e scaricarsi.

Questa impostazione non viene usata con **Prima la batteria**.

### Nuvole, arresti e giorni senza sole

Se le letture del contatore si fermano, Nova mantiene 6 A per il tempo indicato qui sotto, poi mette in pausa. Il limite casa può mettere in pausa la ricarica subito.

**Continua quando il sole cala (secondi)** stabilisce per quanto tempo la ricarica prosegue a 6 A: 300 (5 minuti) per impostazione predefinita, 0 per nessuno. Con 300, la wallbox si accende al massimo 10 volte all’ora. **Con 0, può accendersi e spegnersi fino a 40 volte all’ora.** Con **Prima l’auto**, lascia 300: sotto 240, un piccolo surplus può fermare e riavviare la ricarica di continuo. Alcune auto smettono di caricare dopo diverse pause: aumenta il valore.

### Pausa, ripresa e arresto

Passare a **Solare** durante la ricarica può ridurre subito la corrente. Anche un timer della wallbox stessa può fermare la ricarica senza che Nova se ne accorga. [Pausa e ripresa](user-guide.md#pausa-e-ripresa)

Dopo aver disattivato la ricarica solare, controlla nella schermata **Ricarica** che l’auto stia ancora caricando, oppure premi **Riprendi**: una ricarica appena iniziata può restare in pausa.

### Da sapere

- **Trifase**: servono circa 4.100 W di surplus per partire, anche per un’auto che carica su una sola fase.
- **Alcune auto richiedono più di 6 A** per caricare. La Renault Zoe, per esempio, richiede da 8 a 10 A.
- Anche il **Limite casa** può essere attivo: vale il più basso dei due limiti.
- **Due wallbox su un solo contatore**: usa la modalità **Solare** su una alla volta, oppure lascia che la domotica divida il surplus, con **Potenza solare per l’auto**.
- **Valore del contatore troppo vecchio dopo (secondi)** è condiviso con il limite casa. Un valore più lungo fa reagire il limite casa più tardi quando il contatore si ferma.
- **Il tuo contatore** dovrebbe inviare i valori a intervalli fissi. Una media su un minuto va bene. Una media su due minuti o più no.
- **W o VA**: Nova conta 1 VA come 1 W. Se hai un contatore in W, preferiscilo.
