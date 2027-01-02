[English](../en/home-assistant.md) · [Tutte le guide](README.md)

# Nova in Home Assistant

Home Assistant può mostrare la tua wallbox e controllarla, se lo consenti. Non si aggiunge nulla finché non lo attivi.

Questa pagina riguarda la visualizzazione della wallbox in Home Assistant. Per inviare solo valori del contatore o dell’auto senza MQTT, vedi [Inviare i valori via HTTP](home-meter.md#inviare-i-valori-via-http).

## Attivarla

Ti serve Home Assistant con la sua integrazione **MQTT**, e Nova [collegato allo stesso broker](home-meter.md#collegare-il-broker).

1. In Nova, apri **Impostazioni** > **MQTT** con la password installatore.
2. Spunta **Home Assistant** e premi **Salva**.
3. Entro 30 secondi, Home Assistant mostra un nuovo dispositivo in **Impostazioni** > **Dispositivi e servizi** > **MQTT**. Ha il nome della tua wallbox.

Per controllare la wallbox da Home Assistant, spunta anche **Accetta i comandi**. **Chiunque possa pubblicare sul broker può poi controllare la ricarica.** Tieni il broker sulla rete di casa, con una password. Puoi anche [cifrare la connessione](home-meter.md#cifrare-la-connessione).

Con il limite casa o la ricarica solare attivi, leggi [questo](#prima-di-cambiare-unopzione) prima di salvare.

## La scheda per la tua dashboard

[**OpenEVSE Nova Card**](https://github.com/KipK/openevse-nova-card) mostra la tua wallbox e la controlla da una dashboard: stato, potenza, limite di corrente, modalità, Boost, limite di ricarica. Scegli la wallbox, la scheda trova il resto.

<img src="../images/home-assistant-card.png" alt="La scheda: ricarica solare a 2,5 kW, batteria al 64% con un limite dell’80%, cursore della corrente, modalità, pausa e Boost" width="320">

Ti serve Home Assistant 2026.11 o successivo, e un account amministratore per installarla.

1. In Home Assistant, apri **Impostazioni** > **Marketplace** > **Aggiungi dal collegamento**.
2. Incolla `https://github.com/KipK/openevse-nova-card`, aggiungila, poi installa **OpenEVSE Nova Card**.
3. Ricarica la pagina. Nella tua dashboard, aggiungi la scheda **OpenEVSE Nova** e scegli la tua wallbox.

Senza **Accetta i comandi**, la scheda mostra soltanto. Per leggerla, o se qualcosa va storto, vedi [la guida della scheda](https://github.com/KipK/openevse-nova-card/blob/main/docs/en/guide.md).

## Cosa compare

I nomi sono in inglese, qualunque sia la lingua di Home Assistant. Quando la wallbox non ha alimentazione o rete, risultano tutti non disponibili.

- **Ricarica**: Charge enabled, Status, Charging, Problem, Vehicle connected, Pause reason, Resumes in, Closed gates, Fault code, Controller link, Warnings, Current, Power, Voltage, Temperature, Session energy, Session charging time, Total energy, Wi-Fi signal.
- **Limiti e modalità**: Charging mode, Current limit, Temporary limit, Temporary limit left, Permitted current, Limited by, Installer maximum, Boost, Boost time, Session limit, Session energy limit, Session energy limit used, Session time limit, Session time limit used, Session limit reached.
- **Con la ricarica solare attiva**: Solar state, Solar reason, Solar hold left, Solar current, Solar power for the car, Battery power.
- **Con il limite casa attivo**: Load shedding state, Load shedding reason, Load shedding current, Load shedding power limit.
- **Con una delle due**: Grid power.
- **Con i [topic dell’auto](vehicle.md)**: Vehicle battery, Vehicle range, Vehicle charge time left, Vehicle charge limit, e le due impostazioni Session battery limit e Session range limit.
- **Quando è richiesto un [badge](badges.md)**: Badge access, Start without badge allowed. Mai il nome o il numero di un badge.
- **Con la programmazione attiva**: In a schedule slot, Schedule goal reached, Schedule goal, Next schedule change, Schedule slots. Le fasce si modificano in Nova, non in Home Assistant.

**Charge enabled** è disattivata quando la ricarica è ferma finché non intervieni: modalità Spento, una pausa, un arresto da parte di altro, un limite di questa ricarica già raggiunto, oppure un’auto che [attende Avvia](user-guide.md#avviare-ogni-ricarica-da-solo). Resta attiva mentre Nova attende soltanto, per esempio la programmazione o il sole.

**Current limit** è ciò che hai scelto. **Permitted current** è ciò che Nova consente ora, e **Limited by** dice il motivo. **Current** è ciò che l’auto prende davvero.

**Total energy** si può aggiungere alla dashboard Energia.

## Un esempio: avvisi quando la ricarica si ferma

Crea una nuova automazione, aprila in YAML e incolla questo. Sostituisci i due ID entità con i tuoi: nella pagina del dispositivo, clicca su **Charging**, poi sull’ingranaggio, e copia l’**ID entità**. Fai lo stesso per **Session energy**. Sostituisci `notify.mobile_app_my_phone` con il tuo telefono.

```yaml
alias: Car stopped charging
triggers:
  - trigger: state
    entity_id: binary_sensor.nova_a1b2c3_charging
    from: "on"
    to: "off"
actions:
  - action: notify.mobile_app_my_phone
    data:
      message: >
        Charging stopped: {{ states('sensor.nova_a1b2c3_session_energy') }} kWh added.
```

## Accetta i comandi

Con **Accetta i comandi** spuntato ottieni anche:

- **Charge enabled** diventa un interruttore: spento mette in pausa, acceso riprende. Se Nova rifiuta di riprendere, l’interruttore resta spento e **Command refused** dice il motivo. Non usare un’automazione che lo riaccende di continuo: cancellerebbe un limite di questa ricarica già raggiunto, e la ricarica ripartirebbe. Se la wallbox ha un’anomalia, fidati di **Status**, non di questo interruttore. Se la wallbox richiede un badge, avvia la ricarica solo se è consentito [avviare senza badge](badges.md#avvia-senza-badge).
- Pulsanti: **Boost until unplugged**, **Stop Boost**, **Clear session limit**.
- **Temporary limit command**: una corrente in mA, uno spazio, una durata in secondi (da 1 minuto a 24 ore). `8000 7200` significa 8 A per 2 ore. `0` lo rimuove. L’orologio della wallbox deve essere impostato. Questo campo può mostrare l’ultimo comando inviato, anche se è stato rifiutato: leggi il risultato in **Temporary limit** e **Temporary limit left**.
- **Command refused**: un evento che dice perché un comando non è stato applicato.

Cinque valori diventano impostazioni che puoi modificare: **Charging mode** (un elenco), **Current limit** (da 6 A al massimo installatore), **Boost time**, **Session energy limit** e **Session time limit**. Per gli ultimi tre, `0` significa nessuno. Altrimenti usa almeno 15 minuti per Boost, 1 kWh per l’energia e 5 minuti per il tempo. Se il massimo installatore è sotto 6 A, **Current limit** non può essere modificato.

Con i [topic dell’auto](vehicle.md), **Session battery limit** (%) e **Session range limit** (km o mi) fermano la ricarica a quel valore. `0` significa nessuno. Un limite viene rifiutato finché Nova non ha il valore dell’auto. Spuntare o deselezionare **Accetta i comandi** sostituisce anche questi due.

I limiti di Nova e dell’installatore restano validi. Nessuna impostazione dell’installatore può essere modificata.

**Quando spunti o deselezioni Accetta i comandi**, queste cinque e **Charge enabled** vengono sostituite da nuove entità. I nomi che hai dato loro e le automazioni che le usano si perdono: controllale dopo. Quindi decidi presto.

### Un limite temporaneo con due cursori

Crea uno script, aprilo in YAML e incolla questo. Sostituisci l’ID con quello della tua entità **Temporary limit command**, e `16` con il tuo massimo.

```yaml
alias: Nova temporary limit
fields:
  current:
    name: Current
    required: true
    default: 8
    selector:
      number: {min: 6, max: 16, step: 1, unit_of_measurement: A}
  duration:
    name: Duration
    required: true
    default: 60
    selector:
      number: {min: 5, max: 1440, step: 5, unit_of_measurement: min}
sequence:
  - action: text.set_value
    target:
      entity_id: text.nova_a1b2c3_temporary_limit_command
    data:
      value: "{{ (current | float * 1000) | int }} {{ (duration | float * 60) | int }}"
```

Quando lo avvii, Home Assistant chiede la corrente e la durata.

## Buone abitudini

- **Un comando può andare perso**, senza alcun messaggio, per esempio mentre le impostazioni **MQTT** vengono salvate. Controlla **Status** dopo un comando importante. Su una rete scadente, un comando può arrivare anche fino a 45 secondi dopo.
- **[Aggiungere una lingua](user-guide.md#scegli-la-tua-lingua) ferma MQTT** per 30 secondi al massimo. La wallbox risulta non disponibile, e un comando inviato in quel momento va perso.
- **Non inviare lo stesso limite per questa ricarica di continuo.** Ogni volta il conteggio riparte da zero, quindi il limite potrebbe non essere mai raggiunto.
- **Non cambiare la modalità o il limite di corrente di continuo** (ogni pochi secondi o minuti, tutto il giorno). Ogni modifica può essere scritta nella memoria della wallbox, che si logora.
- **Se un arresto viene rifiutato** (**Command refused** dice `busy` o `outcome_unknown`), controlla **Status**. Se l’auto continua a caricare, invialo di nuovo.
- Se pubblichi tu i comandi, non impostare mai `retain`. Nova ignora i comandi conservati, ma con MQTT 3.1.1 un comando vecchio può tornare come nuovo, per esempio quando due broker sono collegati tra loro.

## Prima di cambiare un’opzione

Salvare le impostazioni **MQTT**, comprese queste due caselle, fa dimenticare a Nova i valori del contatore e la fa riconnettere. Con il limite casa attivo, la ricarica va in pausa o scende a 6 A, come indicano le tue impostazioni, finché non arrivano nuovi valori. Può richiedere oltre un minuto. Lo stesso succede a una ricarica solare. Scegli un momento in cui non conta.

## Se il tuo broker ha regole di accesso

Salta questa parte con l’add-on Mosquitto e le sue impostazioni predefinite.

Sostituisci `nova/garage` con il **Topic di base per i valori pubblicati** della pagina **MQTT**. Nova deve:

- scrivere su `nova/garage/#` e `homeassistant/#`;
- leggere `nova/garage/set/+` (comandi) e `homeassistant/status`;
- leggere i tuoi [topic di misura](home-meter.md#scegliere-le-misure) e i [topic dell’auto](vehicle.md#quando-il-broker-rifiuta), se li usi.

Per un file di accesso Mosquitto:

```text
user nova
topic write nova/garage/#
topic read nova/garage/set/+
topic write homeassistant/#
topic read homeassistant/status
topic read nova/meter/#
```

Se i comandi non fanno nulla, controlla che la lettura di `set/+` sia consentita. Mosquitto non dà alcun messaggio per questo; alcuni altri broker fanno dire alla pagina Nova `Il broker non lascia passare i comandi`. Le misure funzionano comunque. Se invece la connessione continua a cadere, togli la spunta alle due caselle o correggi le regole.

Con MQTT 3.1.1, un messaggio di più di 512 byte su un topic di comando interrompe la connessione. Se era conservato, eliminalo dal broker.

I topic di comando, sotto `nova/garage/set/`, sono `mode`, `current_limit_ma`, `temporary_limit`, `boost_s`, `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct`, `session_limit_range`, `charge_enabled` (invia `ON` per riprendere, `OFF` per mettere in pausa), e `boost`, `stop_boost`, `clear_session_limit` (invia `PRESS`). `mode` accetta `normal`, `off`, `solar` o `scheduled`. Gli altri accettano un numero intero nell’unità con cui finisce il loro nome (mA, s, Wh, %), e `session_limit_range` nell’unità scelta per l’autonomia (km o miglia); `temporary_limit` accetta mA, uno spazio, secondi.

## Rimuovere tutto

1. Lascia MQTT attivo. In **Impostazioni** > **MQTT**, togli la spunta da **Home Assistant** (e da **Accetta i comandi**) e premi **Salva**.
2. Attendi 30 secondi: il dispositivo esce da Home Assistant.

Se resta (nel frattempo la wallbox si è riavviata), spunta **Home Assistant**, salva, poi togli la spunta e salva di nuovo.

Se hai prima disattivato MQTT, cambiato broker, sostituito o ripristinato la wallbox, elimina il dispositivo in Home Assistant: **Impostazioni** > **Dispositivi e servizi** > **MQTT**, apri il dispositivo, poi **Elimina** nel suo menu.
