[English](../en/home-meter.md) · [Tutte le guide](README.md)

# Collega il tuo contatore elettrico a Nova

Questa guida è per chi configura la domotica. Per capire la ricarica senza cambiare impostazioni, vedi [Limite casa](load-shedding.md) oppure [Ricarica solare](solar-charging.md).

> Controlla le letture prima di attivare il limite casa o la ricarica solare.

La tua domotica può inviare le letture in due modi: via **MQTT**, oppure via **HTTP** (senza broker). In **Impostazioni**, usa la password installatore per [collegare MQTT](#collegare-il-broker) o [creare un token per HTTP](#inviare-i-valori-via-http), poi [scegli le misure](#scegliere-le-misure). Controlla che le letture arrivino regolarmente prima di passare a **Limite casa** o **Solare**.

## Quale esempio si adatta alla tua installazione?

- [Contatori che già pubblicano numeri via MQTT](#contatori-che-inviano-da-soli)
- [Linky con Home Assistant](#automazione-per-home-assistant) e [modifiche per i pannelli solari](#linky-con-pannelli-solari)
- [Batteria di casa o pannelli solari con Home Assistant](#inviare-i-valori-della-batteria-e-dei-pannelli-da-home-assistant)
- [Solare con immissione zero](#immissione-zero)
- [Invio via HTTP, senza MQTT](#inviare-i-valori-via-http)
- [Un contatore che segnala «superamento del limite»](#inviare-il-segnale-di-superamento-del-limite)

**MQTT** permette ai dispositivi di scambiarsi messaggi. Il **broker** li inoltra. Ogni lettura ha un nome, il suo **topic**, come `nova/meter/grid_power`. Il broker memorizza i messaggi **conservati** e li invia di nuovo alla connessione.

## Collegare il broker

1. Apri **Impostazioni** > **MQTT** e spunta **Attiva MQTT**.
2. Scrivi l’**Host del broker (indirizzo IP o nome DNS, non .local)**, per esempio `192.168.1.10`, e la **Porta del broker** (`1883` nella maggior parte delle case). Con l’add-on Mosquitto, l’host è l’indirizzo di Home Assistant.
3. Compila **Utente** e **Password** se il broker le chiede.
4. Lascia invariati gli altri campi e premi **Salva**. In seguito, se cambi l’indirizzo o la porta del broker, scrivi di nuovo la password (o cancellala): Nova non la invia da sola a un nuovo indirizzo.

**Connessione** dovrebbe mostrare `Connesso`. Se **Ultimo errore** dice `La risposta del broker non è leggibile.`, scegli **MQTT 3.1.1** sotto **Protocollo**.

## Cifrare la connessione

Senza cifratura, qualcuno sulla tua rete può leggere la password del broker e le tue letture. Attiva la cifratura se altre persone usano la tua rete, o se il broker non è in casa tua. In una rete domestica di cui ti fidi, puoi farne a meno. Il broker deve offrire **TLS 1.3**. L’add-on Mosquitto di Home Assistant lo fa, una volta che ha un certificato.

Nova controlla il certificato del broker prima di collegarsi. Ciò che dai a Nova dipende da dove arriva quel certificato:

| Il certificato del broker | File da scegliere in Nova |
|---|---|
| Let’s Encrypt | nessuno |
| Un’altra autorità pubblica (ZeroSSL, Sectigo, DigiCert…) | il certificato **radice** di quell’autorità |
| Creato da te | il certificato della tua autorità, `ca.crt` qui sotto |

Una volta dato un certificato, Nova non accetta altro: i certificati Let’s Encrypt vengono allora rifiutati, finché non lo rimuovi.

**Se il tuo broker ha già un certificato Let’s Encrypt** (per esempio quello dell’indirizzo di Home Assistant): in Nova, scrivi quel nome come host del broker, spunta **Connessione cifrata (TLS)**, scrivi di nuovo la password MQTT se ce l’hai (la porta cambia), e premi **Salva**. Non c’è alcun file da scegliere. Quel nome deve anche portare al tuo broker dalla rete di casa.

**Se il suo certificato arriva da un’altra autorità pubblica**: scarica il certificato radice dal sito di quell’autorità. A volte viene fornito insieme al tuo certificato, con un nome come `root` o `CA`. In Nova, fai come per Let’s Encrypt, e scegli anche questo file prima di premere **Salva**. Deve contenere un solo certificato: `fullchain.pem`, per esempio, ne contiene più d’uno e viene rifiutato. Quando rinnovi il certificato del broker, in Nova non cambia nulla finché la radice resta la stessa.

**Altrimenti, crea un certificato tuo.** Ti serve un computer con OpenSSL 3, per esempio un computer Linux. Su Windows, usa Git Bash, installato con Git per Windows, e scrivi prima `export MSYS_NO_PATHCONV=1`. Su macOS, installa `openssl@3` con Homebrew e scrivi `$(brew --prefix openssl@3)/bin/openssl` al posto di `openssl`. In questo esempio il broker è su `192.168.1.10`: metti il tuo indirizzo. Per un nome, scrivi `DNS:` e il nome al posto di `IP:` e dell’indirizzo.

1. In una cartella vuota, esegui questi due comandi. Il primo crea la tua **autorità**, il secondo il certificato del broker, firmato da essa. Entrambi valgono dieci anni.

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My home authority" -keyout ca.key -out ca.crt
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My broker" -addext "subjectAltName=IP:192.168.1.10" -addext "basicConstraints=critical,CA:FALSE" -CA ca.crt -CAkey ca.key -keyout mqtt-key.pem -out mqtt-cert.pem
```

2. Copia `mqtt-cert.pem` e `mqtt-key.pem` nella cartella `ssl` di Home Assistant.
3. Nelle impostazioni dell’add-on Mosquitto, imposta **certfile** su `mqtt-cert.pem` e **keyfile** su `mqtt-key.pem`, poi riavvia l’add-on. Non sostituire altri file della cartella `ssl`: Home Assistant potrebbe usarli.
4. In Nova, apri **Impostazioni** > **MQTT**. L’host del broker deve essere esattamente l’indirizzo o il nome del passaggio 1. Spunta **Connessione cifrata (TLS)**: la porta cambia in `8883`. Per questo, scrivi di nuovo la password MQTT se ce l’hai. Scegli il file `ca.crt`, poi premi **Salva**.

Conserva `ca.key` in un posto sicuro, e non copiarlo da nessuna parte: chi lo possiede può imitare il tuo broker. I file il cui nome contiene `key` restano segreti, e Nova non li chiede mai.

**Dai a Nova l’autorità (`ca.crt`), non il certificato del broker.** Così puoi rinnovare il certificato del broker senza toccare Nova. Se hai solo un certificato del broker autofirmato, Nova accetta anche quel file, finché non viene rinnovato.

Da sapere:

- Nova accetta chiavi **ECDSA P-256 o P-384** e chiavi **RSA** da 2048 a 4096 bit. Accetta un certificato per file, in PEM o DER.
- Il broker deve inviare una catena corta: il suo certificato e una o due autorità, circa 4.000 byte in tutto. Nova rifiuta una catena più lunga.
- Per controllare le date, Nova ha bisogno dell’ora. Senza Internet, vedi il server dell’ora nella pagina **Rete**.
- Cambiare o rimuovere il certificato richiede la password installatore, anche se la pagina MQTT è aperta. Per disattivare la cifratura, scrivi di nuovo la password MQTT.
- Se lasci che tutti aprano la pagina MQTT (**Accesso**), chiunque sulla tua rete può cambiare le impostazioni del broker.
- Se Nova si riavvia di continuo dopo che hai attivato la cifratura, ferma il broker, poi disattiva la cifratura in Nova.

## Cosa inviare

**Un solo numero semplice per topic** (tranne il [segnale di superamento del limite](#inviare-il-segnale-di-superamento-del-limite)): `1240` o `230.5`. Niente unità, niente testo, niente JSON, niente virgola decimale. Tutto il resto viene mostrato come errore.

| Riga in **Misure** | Valore |
|---|---|
| **Potenza di rete** | potenza di tutta la casa, auto compresa, in W o VA. Positiva quando prelevi dalla rete, negativa quando immetti |
| **Corrente di rete L1** (con una fase: **Corrente della fase a cui è collegata la wallbox**) | ampere su quella fase, auto compresa |
| **Corrente di rete L2**, **Corrente di rete L3** | solo con tre fasi |
| **Potenza della batteria** (ricarica solare con batteria di casa) | vedi [Potenza della batteria](#potenza-della-batteria) |
| **Potenza solare per l’auto** (ricarica solare) | vedi [Potenza solare per l’auto](#potenza-solare-per-lauto) |
| **Tensione** (facoltativa) | volt, vedi [Tensione](#tensione) |
| **Limite di potenza ricevuto** (facoltativo) | vedi [Limite di potenza ricevuto](#limite-di-potenza-ricevuto) |
| **Segnale di superamento del limite** (facoltativo) | `ON` o `OFF`, non un numero: vedi [Inviare il segnale di superamento del limite](#inviare-il-segnale-di-superamento-del-limite) |

Un limite di potenza richiede la **Potenza di rete**. Un limite di corrente richiede la corrente di ogni fase usata dalla wallbox. Lascia vuote le altre righe.

**Watt, non kilowatt.** Per 1,24 kW, invia `1240`. Se invii `1.24`, il limite casa non rallenta mai la ricarica.

**W o VA.** Alcuni contatori, come il Linky francese, forniscono VA. Invialo così com’è: Nova conta 1 VA come 1 W. Per il limite casa, è la scelta prudente. Per la ricarica solare non sempre: ciò che immetti in rete può sembrare più grande di quanto è. Senza batteria, oppure con **Prima l’auto**, va bene. Con **Prima la batteria**, Nova ha bisogno di un valore in W, oppure [della correzione](#linky-con-pannelli-solari). Se hai un contatore in W, preferiscilo.

**Invia a intervalli fissi**, anche quando il valore non cambia, per esempio ogni 30 secondi. Altrimenti Nova pensa che il contatore si sia fermato.

**Non usare mai un timer che reinvia l’ultimo valore.** Un contatore morto sembrerebbe vivo, e Nova continuerebbe a caricare con numeri vecchi. Un timer è sicuro solo se prima controlla che il sensore stia ancora trasmettendo, come [qui](#inviare-i-valori-della-batteria-e-dei-pannelli-da-home-assistant).

## Scegliere le misure

1. Apri **Impostazioni** > **Misure**.
2. In ogni riga che ti serve, scegli **Sorgente**: **MQTT**, poi scrivi il topic in **Topic MQTT**, esattamente come viene inviato; oppure [**HTTP**](#inviare-i-valori-via-http). Lascia le altre su **Disattivato**. Alcune righe sono sotto **Altre misure**. Puoi combinare i due modi.
3. Premi **Salva**. Nova dimentica i valori e attende i nuovi. Con il limite casa attivo, nel frattempo la ricarica va in pausa o scende a 6 A.

Ogni riga mostra allora l’ultimo valore e la sua età, per esempio `La casa assorbe 1.240 W dalla rete`. Controllalo: accendi un bollitore, e la potenza dovrebbe salire di circa 2.000 W. Se il verso è invertito, cambia il segno dove il valore viene inviato.

**Messaggi ignorati** comprende le letture conservate, i topic sconosciuti e i messaggi troppo grandi. Alcuni messaggi conservati alla connessione sono normali.

## Automazione per Home Assistant

Home Assistant non invia i valori da solo: serve un’automazione. Questa è per un contatore Linky letto da un ZLinky tramite zigbee2mqtt. Si avvia ogni volta che il contatore invia un messaggio, e solo allora.

Sostituisci `zigbee2mqtt/zlinky` con il topic del tuo dispositivo, e controlla i nomi dei valori nella sua pagina in zigbee2mqtt:

```yaml
alias: Nova meter feed
description: Republish the ZLinky values to Nova as raw numbers.
mode: queued
max: 10
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
actions:
  - repeat:
      for_each:
        - key: apparent_power # three-phase Linky in standard mode: total_apparent_power
          topic: nova/meter/grid_power
          factor: 1 # -1 if the direction is wrong, 1000 if your meter sends kW
        - key: rms_current
          topic: nova/meter/grid_current_l1
        - key: rms_voltage
          topic: nova/meter/grid_voltage
        # Three-phase Linky only:
        # - key: rms_current_ph_b
        #   topic: nova/meter/grid_current_l2
        # - key: rms_current_ph_c
        #   topic: nova/meter/grid_current_l3
      sequence:
        - if:
            - condition: template
              value_template: "{{ trigger.payload_json.get(repeat.item.key) is number }}"
          then:
            - action: mqtt.publish
              data:
                topic: "{{ repeat.item.topic }}"
                payload: "{{ (trigger.payload_json[repeat.item.key] * (repeat.item.factor | default(1))) | round(3) }}"
                qos: 0
                retain: false
```

- **Segno e unità**: cambia `factor` solo sulla potenza di rete, mai su tensione o corrente. Usa `-1000` sia per i kW sia per un verso invertito.
- **Linky trifase in modalità standard**: `apparent_power` è solo la fase 1. Sostituiscilo con `total_apparent_power`, altrimenti il limite casa vedrà circa un terzo di ciò che consuma la casa.
- **Pannelli solari**: la potenza apparente di un Linky mostra solo ciò che prelevi. Vedi [Linky con pannelli solari](#linky-con-pannelli-solari).
- **Mantieni `retain: false`**, e lascia disattivata l’opzione `retain` del dispositivo zigbee2mqtt.
- **Valori vecchi**: con l’opzione `cache_state` di zigbee2mqtt (attiva per impostazione predefinita), ogni messaggio ripete tutti i valori. Se uno smette di aggiornarsi mentre gli altri continuano, Nova non può accorgersene.
- **Sensori creati da te**: imposta [`force_update: true`](https://www.home-assistant.io/integrations/sensor.mqtt/) e usa un trigger di tipo `state`, così che lo stesso valore venga inviato di nuovo.

## Contatori che inviano da soli

Un contatore che invia numeri semplici via MQTT non richiede domotica: scrivi il suo topic in Nova. Esempio per uno Shelly Gen1: `shellies/<id>/emeter/0/power`.

zigbee2mqtt può anche inviare ogni valore sul proprio topic. Nel suo `configuration.yaml`:

```yaml
advanced:
  output: attribute_and_json
```

Poi usa topic come `zigbee2mqtt/zlinky/apparent_power` (trifase in modalità standard: `total_apparent_power`) oppure `zigbee2mqtt/zlinky/rms_current`. Uno ZLinky legge alcuni valori solo ogni 600 secondi, a meno che tu non cambi il suo `measurement_poll_interval`: controlla che ogni valore che usi arrivi circa ogni 30 secondi. Non usare solo `attribute`: Home Assistant smetterebbe di aggiornarsi. Questa impostazione vale per tutti i tuoi dispositivi Zigbee e raddoppia all’incirca i loro messaggi. Tieni i topic corti (52 caratteri al massimo): se serve, rinomina il dispositivo.

## Linky con pannelli solari

Per la ricarica solare, la **Potenza di rete** richiede un unico valore con segno: ciò che prelevi **meno** ciò che immetti. Non inviare mai i due valori su due topic.

Con uno ZLinky in zigbee2mqtt, ciò che prelevi è `apparent_power` e ciò che immetti è `injected_v_a`. Nell’[automazione sopra](#automazione-per-home-assistant), elimina le tre righe di `apparent_power` (`key`, `topic`, `factor`), così che solo un’automazione invii la **Potenza di rete**. Poi aggiungi questa:

```yaml
alias: Nova solar meter feed
description: Send drawn minus sent power of a Linky to Nova.
mode: queued
max: 10
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
actions:
  - if:
      - condition: template
        value_template: >
          {{ trigger.payload_json.get('apparent_power') is number
             and trigger.payload_json.get('injected_v_a') is number }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/grid_power
          payload: "{{ trigger.payload_json.apparent_power - trigger.payload_json.injected_v_a }}"
          qos: 0
          retain: false
```

- Controlla nella pagina del dispositivo che entrambi i valori esistano. Esistono solo con il Linky in modalità standard. Entrambi devono arrivare circa ogni 30 secondi: vedi `measurement_poll_interval` [nelle impostazioni del contatore](#contatori-che-inviano-da-soli).
- **Linky trifase**: usa `total_apparent_power` per ciò che prelevi. `apparent_power` è solo la fase 1.
- **Prima la batteria, senza contatore in W**: sottrai 300 da ciò che immetti. Sostituisci le righe di `payload` con:

```yaml
          payload: >
            {{ trigger.payload_json.apparent_power
               - ([trigger.payload_json.injected_v_a - 300, 0] | max) }}
```

  Se il sistema a batteria ha una sua lettura di rete, in W con segno, invia quella come **Potenza di rete**.

## Potenza della batteria

Un valore in W: **positivo** quando la batteria alimenta la casa, **negativo** quando si carica. È anche il segno che Home Assistant usa per la sua dashboard energia. Se il tuo sensore fa l’opposto, cambia il segno. Per i kW, moltiplica per 1000.

Se la tua batteria o l’inverter invia da sé un numero semplice via MQTT, scrivi solo il suo topic in Nova. Altrimenti, usa l’automazione qui sotto.

## Potenza solare per l’auto

Si usa quando **Cosa segue Nova** è **Potenza solare per l’auto**. Nova usa il valore così com’è: non sottrae la casa né la batteria.

- **La potenza dei pannelli** basta se immetti in rete ma il tuo contatore non lo mostra. Nova non detrae i consumi di casa, quindi potresti prelevare più potenza dalla rete.
- **Con immissione limitata o zero**, non inviare la potenza dei pannelli: vedi [Immissione zero](#immissione-zero).

## Inviare i valori della batteria e dei pannelli da Home Assistant

Sostituisci `sensor.battery_power` e `sensor.solar_power` con i tuoi sensori, ed elimina la parte che non ti serve.

```yaml
alias: Nova battery and solar feed
description: Send battery power and solar panel power to Nova.
mode: single
triggers:
  - trigger: time_pattern
    seconds: "/30"
actions:
  - if:
      - condition: template
        value_template: >
          {{ has_value('sensor.battery_power')
             and now() - states.sensor.battery_power.last_reported < timedelta(seconds=90) }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/battery_power
          payload: "{{ states('sensor.battery_power') | float | round(0) }}"
  - if:
      - condition: template
        value_template: >
          {{ has_value('sensor.solar_power')
             and now() - states.sensor.solar_power.last_reported < timedelta(seconds=90) }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/solar_power
          payload: "{{ states('sensor.solar_power') | float | round(0) }}"
```

L’automazione invia ogni 30 secondi, ma **solo finché il sensore stesso sta ancora trasmettendo**. Non rimuovere questo controllo: senza, un sensore morto sembra vivo, e l’auto carica dalla rete.

Provalo: scollega la fonte, attendi 3 minuti, e controlla in **Misure** che il valore smetta di arrivare. Alcune integrazioni continuano a dare un valore vecchio come nuovo; non usare un sensore così. Un sensore che trasmette solo quando il suo valore cambia smette di essere inviato quando è stabile, e la ricarica va in pausa.

Un inverter che si spegne di notte non invia nulla. Nova dice che non ha un valore recente: è normale.

## Immissione zero

Con l’immissione zero, il sole non utilizzato non compare su nessun contatore. Home Assistant deve calcolare la potenza che l’auto può usare, e inviarla come **Potenza solare per l’auto**:

**ciò che i pannelli potrebbero dare ora − la casa senza l’auto − ciò che la batteria deve ricevere prima − un margine**

- **Ciò che i pannelli potrebbero dare**: la potenza potenziale che il tuo inverter segnala, una previsione solare per questo momento, oppure un sensore di luce sul tetto convertito in watt. La potenza che i pannelli producono ora **non** è questa.
- **La casa senza l’auto**: il tuo contatore conta anche l’auto. Sottrailla, altrimenti la ricarica si ferma da sola di continuo.
- **La batteria**: sottrai ciò che deve ricevere prima. Non sottrarre nulla per far passare prima l’auto. Nova ignora qui la propria impostazione **Batteria di casa**.
- **Potenza di rete accettata**: non aggiungerla. Ci pensa Nova.
- **Due wallbox**: dividi la potenza tra loro.

Nova pubblica la potenza dell’auto. Aggiungila a Home Assistant in `configuration.yaml`, poi riavvia Home Assistant. Sostituisci `nova/<device id>` con il **Topic di base per i valori pubblicati** della pagina **MQTT**:

```yaml
mqtt:
  sensor:
    - name: "Nova charge power"
      state_topic: "nova/<device id>/power_w"
      unit_of_measurement: "W"
      device_class: power
      force_update: true
```

Mantieni `force_update: true`: senza, Home Assistant non registra un valore che resta uguale, e l’automazione qui sotto smette di inviare. Lo stesso vale per i tuoi sensori MQTT.

Poi questa automazione. Sostituisci `sensor.solar_possible_power` e `sensor.house_power` con i tuoi sensori, e `sensor.nova_charge_power` se il sensore dell’auto ha un altro nome. Tutti e tre devono essere in W.

`sensor.house_power` **non** è il valore del contatore di rete. È tutto ciò che usano gli apparecchi di casa, da qualunque fonte arrivi (pannelli, batteria o rete), auto compresa, **senza** ciò che carica la batteria.

Se un nome è sbagliato, non viene inviato nulla, senza alcun messaggio di errore. Controlla che **Potenza solare per l’auto** mostri un valore in **Misure**. Se no, cerca ciascun nome nell’elenco degli stati di Home Assistant.

```yaml
alias: Nova spare solar power
description: Work out the power the car may use and send it to Nova.
mode: single
triggers:
  - trigger: time_pattern
    seconds: "/30"
conditions:
  - condition: template
    value_template: >
      {{ has_value('sensor.solar_possible_power')
         and has_value('sensor.house_power')
         and has_value('sensor.nova_charge_power')
         and now() - states.sensor.solar_possible_power.last_reported < timedelta(seconds=90)
         and now() - states.sensor.house_power.last_reported < timedelta(seconds=90)
         and now() - states.sensor.nova_charge_power.last_reported < timedelta(seconds=90) }}
actions:
  - action: mqtt.publish
    data:
      topic: nova/meter/solar_power
      payload: >
        {% set possible = states('sensor.solar_possible_power') | float %}
        {% set house = states('sensor.house_power') | float %}
        {% set car = states('sensor.nova_charge_power') | float %}
        {% set house_without_car = [house - car, 0] | max %}
        {# W the battery should get first. 0: no battery, or car first #}
        {% set battery = 0 %}
        {# Raise it if the house takes power from the grid while the car charges #}
        {% set margin = 300 %}
        {{ (possible - house_without_car - battery - margin) | round(0) }}
```

Per una batteria da caricare prima, la riga `battery` può essere così (2.000 W finché non è piena al 95%):

```yaml
        {% set battery = 2000 if states('sensor.battery_level') | float(0) < 95 else 0 %}
```

**Una previsione** cambia meno spesso di ogni 90 secondi. Dai alla sua riga un limite proprio, un po’ più del tempo tra due suoi aggiornamenti (per aggiornamenti orari, `timedelta(minutes=70)`), e prendi un margine più grande. Resta una stima.

## Inviare il segnale di superamento del limite

Facoltativo. Usalo se il tuo contatore dice quando la potenza impegnata è superata. Agisce solo con il limite casa attivo. Cosa fa Nova con esso: [Il segnale di superamento del limite](load-shedding.md#il-segnale-di-superamento-del-limite).

1. In **Impostazioni** > **Misure**, apri **Altre misure**. Sotto **Segnale di superamento del limite**, scegli la **Sorgente**. Per MQTT, inserisci il **Topic MQTT**, per esempio `nova/meter/grid_overrun`. Poi **Salva**.
2. Via MQTT invia `ON` o `OFF` (vanno bene anche `true`/`false` e `1`/`0`). Via HTTP invia `true`, `false`, oppure `null` se il valore si perde.
3. Controlla che la riga mostri **Sì** o **No**, con un’età recente.

Regole:

- Prendilo **dallo stesso messaggio** dei valori del contatore, e invialo **con ciascuno**, acceso e spento allo stesso modo.
- **Mai da un timer** che ripete l’ultimo stato: un contatore morto sembrerebbe vivo.
- **Non conservato.** Nova ignora un segnale conservato.
- **Un solo mittente.** Con due, vince l’ultimo messaggio.

Con Home Assistant, aggiungi questo alla fine delle `actions` dell’[automazione del contatore](#automazione-per-home-assistant). Va bene per un Linky in modalità standard letto da uno ZLinky (`status_register_breakout`, `depassement_ref_pow`). Per un altro contatore, sostituisci `(trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow')`, in entrambi i punti, con `trigger.payload_json.get('name')`, dove `name` è il nome del valore di «superamento del limite» nei messaggi del tuo contatore. Quel valore deve essere in ogni messaggio:

```yaml
  - if:
      - condition: template
        value_template: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') is not none }}"
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/grid_overrun
          payload: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') }}"
          qos: 0
          retain: false
```

**Via HTTP**, invia il segnale **in una richiesta a sé**: se non può essere letto, il valore di potenza arriva comunque. Con il [token](#il-token) e il `secrets.yaml` di [Da Home Assistant](#da-home-assistant), aggiungi questo comando sotto `rest_command:` in `configuration.yaml`, poi riavvia Home Assistant:

```yaml
  nova_grid_overrun:
    url: "http://<charger address>/api/v1/inputs/measurements"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: '{"grid_overrun": {{ value }}}'
```

Poi questa automazione, che si avvia a ogni messaggio del contatore:

```yaml
alias: Nova limit exceeded signal over HTTP
mode: queued
max: 5
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
conditions:
  - condition: template
    value_template: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') is not none }}"
actions:
  - action: rest_command.nova_grid_overrun
    data:
      value: >-
        {{ {'on': 'true', 'true': 'true', '1': 'true', 'off': 'false', 'false': 'false', '0': 'false'}
           .get((trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') | string | lower, 'null') }}
```

## Tensione

Facoltativa. Rende più precisi i dati di energia, e il limite casa la usa per trasformare il tuo limite di potenza in ampere. Senza di essa, Nova usa la **Tensione per fase** di **Impostazioni** > **Impianto elettrico**.

Invia la tensione di **una fase alla wallbox**: circa 230 V in Europa, 240 V negli Stati Uniti. Non i 400 V tra due fasi, né i 120 V di una presa americana.

Un valore sbagliato è pericoloso per il tuo interruttore generale. Con un limite di 9000 e 3000 W usati dalla casa, su una fase, con 230 V l’auto ha diritto a 26 A. Se il topic invia `120`, Nova concede fino a 50 A.

Nova mantiene l’ultima tensione ricevuta, anche se il contatore si ferma.

## Limite di potenza ricevuto

Facoltativo. La tua domotica può abbassare la soglia del **Limite casa**, per esempio nelle ore di punta. In **Limite di potenza ricevuto** scrivi il **topic** che usa, non un numero.

- Nova usa il più basso tra questo valore e il tuo limite. Non può mai alzarlo. `0` mette in pausa la ricarica.
- **Via MQTT, invialo conservato.** Nova lo dimentica a ogni riavvio e a ogni salvataggio di **MQTT** o **Misure**, e ne riceve subito uno conservato.
- **Via HTTP, invialo una volta per ogni cambiamento** (`grid_power_limit_w`). Dopo un riavvio o un salvataggio, vale solo il tuo limite finché non viene inviato di nuovo. Puoi inviarlo di nuovo ogni tanto per riaverlo prima.
- Non scade mai: per tornare alla normalità, invia il tuo limite normale.

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

Sotto **Cosa vede Nova** nel **Limite casa**, **Limite di potenza applicato** mostra allora `4.000 W`.

## Inviare i valori via HTTP

Usalo se non hai un broker MQTT, o se il tuo mittente preferisce HTTP. I valori, le unità e i segni sono gli stessi di MQTT.

1. [Crea un token](#il-token).
2. In **Impostazioni** > **Misure**, scegli **HTTP** come **Sorgente** per ogni valore che invii, poi **Salva**. Ogni riga mostra allora l’indirizzo e il nome del valore (il *campo*).
3. Invia i valori, come sotto.
4. Controlla la riga: mostra il valore e la sua età. Accendi un bollitore: la potenza di rete dovrebbe salire di circa 2.000 W.

```sh
curl -X POST http://<charger address>/api/v1/inputs/measurements \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"grid_power_w": 2300}'
```

`<charger address>` è l’indirizzo che scrivi per aprire la pagina di Nova, preferibilmente il suo indirizzo IP. La wallbox risponde `{"accepted":true}`.

| Campo | Valore |
|---|---|
| `grid_power_w` | potenza della casa in W o VA: positiva se prelevata dalla rete, negativa se immessa |
| `grid_current_l1_a`, `grid_current_l2_a`, `grid_current_l3_a` | ampere su ogni fase |
| `grid_voltage_v` | volt, vedi [Tensione](#tensione) |
| `grid_power_limit_w` | vedi [Limite di potenza ricevuto](#limite-di-potenza-ricevuto) |
| `battery_power_w` | positivo: la batteria alimenta la casa; negativo: si carica |
| `solar_power_w` | [potenza solare per l’auto](#potenza-solare-per-lauto) |
| `grid_overrun` | `true` o `false`: il [segnale di superamento del limite](#inviare-il-segnale-di-superamento-del-limite) |

- **I decimali vanno bene**: `2300.5`. Un numero semplice, con il punto, senza virgolette e senza unità.
- **W, mai kW.** Per 2,3 kW invia `2300`. Se invii `2.3`, Nova crede che la casa usi 2 W: il limite casa non protegge più il tuo interruttore generale.
- **Più valori** possono stare in un solo messaggio: `{"grid_power_w": 2300, "grid_voltage_v": 231}`. Se uno viene rifiutato, nessuno viene preso.
- **Un valore perso**: invia `null`, per esempio `{"grid_power_w": null}`. Nova reagisce allora subito, come se il contatore si fosse fermato. L’ultima tensione e il limite di potenza ricevuto restano in uso.
- **Ogni quanto**: come via MQTT, a intervalli fissi, per esempio ogni 30 secondi, e solo valori recenti. Se i valori si fermano, Nova applica ciò che hai scelto per un contatore fermo, dopo il ritardo impostato in **Limite casa**.
- **Durante un aggiornamento del firmware** della wallbox, un messaggio può essere rifiutato. Invia il successivo con un valore recente. Non conservare mai un valore vecchio per inviarlo più tardi.

### Il token

Il token è un lungo segreto che permette a un mittente di inviare valori alla wallbox.

1. Apri **Impostazioni** > **Accesso**. Sotto **Token HTTP**, premi **Crea un token**.
2. Scrivi la password installatore e conferma.
3. Premi **Copia** subito: il token viene mostrato una sola volta.

- C’è **un solo token** per tutti i mittenti, e non scade. Resta dopo un riavvio o un cambio di password. Un ripristino di fabbrica lo rimuove.
- Può **solo inviare valori**. Non può cambiare un’impostazione né controllare la ricarica.
- **Sostituisci il token** se lo hai perso o pensi che qualcuno l’abbia visto. Quello vecchio si ferma subito: dai quello nuovo a ogni mittente.
- **Revoca il token** quando non usi più HTTP. I valori già ricevuti invecchiano come se il mittente si fosse fermato. L’ultima tensione e l’ultimo limite di potenza ricevuto restano in uso fino a un riavvio o a un salvataggio delle impostazioni.

HTTP **non è cifrato**: qualcuno sulla tua rete locale può leggere il token, inviarlo di nuovo, oppure inviare valori falsi. Usalo solo su una rete di cui ti fidi, e non aprirlo mai a Internet.

### Da Home Assistant

Questo invia un sensore ogni 30 secondi, senza modifiche. Metti il token in `secrets.yaml`, dopo la parola `Bearer`:

```yaml
nova_authorization: "Bearer <token>"
```

In `configuration.yaml`, poi riavvia Home Assistant:

```yaml
rest_command:
  nova_grid_power:
    url: "http://<charger address>/api/v1/inputs/measurements"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: >-
      {% set value = states('sensor.grid_power') %}
      {"grid_power_w": {{ value if is_number(value) else 'null' }}}
```

Poi questa automazione:

```yaml
alias: Nova grid power over HTTP
triggers:
  - trigger: time_pattern
    seconds: "/30"
conditions:
  - condition: template
    value_template: >
      {{ not has_value('sensor.grid_power')
         or now() - states.sensor.grid_power.last_reported < timedelta(seconds=90) }}
actions:
  - action: rest_command.nova_grid_power
mode: single
```

- Il comando invia `sensor.grid_power` così com’è: deve essere **in W**, con il segno della tabella. Se non lo è, sostituisci **l’intera ultima riga** di `payload` con quella adatta:
  - in kW: `{"grid_power_w": {{ (value | float * 1000) | round(1) if is_number(value) else 'null' }}}`
  - in W, con il segno opposto: `{"grid_power_w": {{ (value | float * -1) | round(1) if is_number(value) else 'null' }}}`
  - in kW **e** con il segno opposto: `{"grid_power_w": {{ (value | float * -1000) | round(1) if is_number(value) else 'null' }}}`
- Un sensore `unavailable` o `unknown` viene inviato come `null`.
- Un sensore che non trasmette più **non viene inviato**: un valore vecchio non sembra mai recente. Non rimuovere questo controllo.
- `mode: single` non avvia un secondo messaggio mentre uno è ancora in viaggio, e `timeout: 5` rinuncia dopo 5 secondi.
- **Per un altro valore**, crea un secondo comando e una seconda automazione allo stesso modo, così ogni sensore ha il proprio controllo. Non per il limite di potenza: viene inviato una volta per ogni cambiamento, non ogni 30 secondi.

Home Assistant non mostra alcun errore quando la wallbox rifiuta un messaggio: in **Impostazioni** > **Sistema** > **Registri** cerca `Status code`, e vedi [Risoluzione dei problemi](troubleshooting.md#valori-inviati-via-http).

## Valori in ritardo

Alcuni contatori inviano gli ampere più tardi dei watt, e questo rallenta o mette in pausa la ricarica senza motivo. Per controllare, mentre l’auto non carica:

1. Guarda potenza e corrente in **Misure**.
2. Accendi un bollitore, poi spegnilo un minuto dopo.
3. Gli ampere moltiplicati per circa 230 dovrebbero muoversi insieme ai watt (in trifase, somma le tre fasi).

Se gli ampere sono in ritardo, lascia vuoto **Limite di corrente per fase (A)** e usa solo il limite di potenza. In trifase, in questo caso nessuna singola fase è protetta.

## Se le impostazioni sono andate perse

Se Nova mostra **Impostazioni MQTT illeggibili**, MQTT è disattivato e le impostazioni sono andate perse. Reimposta **MQTT** e salva, poi ogni topic in **Misure**. Non dimenticare **Limite di potenza ricevuto**: senza, vale solo il tuo limite, e nulla te lo segnala.

## Altri dettagli

**Valori conservati.** Lascia disattivato **Usa i valori conservati**. Un messaggio conservato può avere ore. Se è disattivato, Nova lo ignora e lo conta tra **Messaggi ignorati**. Se è attivo, Nova lo mostra come `conservato, età della misura sconosciuta`; per il limite casa può solo abbassare la corrente. **Limite di potenza ricevuto** è accettato in ogni caso.

**Topic.** Niente `+` o `#`, niente `/` a nessuna estremità, niente `$` all’inizio, ciascuno usato una sola volta. Non devono stare sotto il **Topic di base per i valori pubblicati** di Nova (`nova/<device id>` finché non lo cambi). Nova pubblica `online` o `offline` su `<base>/availability`.

**Prova senza contatore.** Con `nova/meter/grid_current_l1` nella riga L1, questo mostra `12,5 A`:

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

Se il broker chiede una password, aggiungi `-u <user> -P <password>` ai comandi di prova.
