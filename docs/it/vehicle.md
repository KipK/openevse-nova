[English](../en/vehicle.md) · [Tutte le guide](README.md)

# La batteria della mia auto

[La ricarica non riprende dopo una pausa?](#la-ricarica-non-riprende) Le due opzioni per questo funzionano senza MQTT.

Nova può mostrare il livello della batteria o l’autonomia della tua auto, e fermare una ricarica all’80% o a 300 km.

Nova non parla con l’auto. Qualcosa in casa deve già conoscere questi valori, per esempio l’integrazione Home Assistant della tua auto, oppure TeslaMate, e inviarli via MQTT o [via HTTP](#inviare-i-valori-via-http).

## Di cosa hai bisogno

- Nova [collegato al tuo broker MQTT](home-meter.md#collegare-il-broker), oppure un [token per HTTP](home-meter.md#il-token).
- Via MQTT, un **topic** (nome di un messaggio) per ogni valore che hai. Ogni messaggio contiene solo un numero.

| Valore | Invia | Esempio |
|---|---|---|
| Livello della batteria | percentuale, da 0 a 100 | `62` |
| Autonomia | km o miglia, da 0 a 2000 | `312.5` |
| Tempo di ricarica rimanente | **secondi** | `5400` per 1 h 30 |
| Limite di ricarica dell’auto | percentuale, da 0 a 100 | `90` |

Tutti e quattro sono facoltativi. Non inviare testo, unità o JSON: `62 %` e `{"level": 62}` non vengono letti.

## Impostare i topic

1. In Nova, apri **Impostazioni** > **Veicolo** con la password installatore.
2. Per ogni valore che hai, scegli **Sorgente** > **MQTT** e inserisci il suo topic, per esempio `car/soc` e `car/range`. Per HTTP, scegli **HTTP** e vedi [più sotto](#inviare-i-valori-via-http).
3. Per l’autonomia, scegli **km** o **mi**, l’unità usata dal tuo mittente. Nova non converte.
4. Premi **Salva**.

Con MQTT attivo, il salvataggio fa riconnettere Nova al broker. Con il limite casa attivo e il contatore via MQTT, la ricarica può andare in pausa per un momento.

## Inviare i valori da Home Assistant

Crea una nuova automazione, aprila in YAML e incolla questo. Sostituisci i due nomi dei sensori con quelli della tua auto.

```yaml
alias: Send my car to Nova
triggers:
  - trigger: state
    entity_id:
      - sensor.my_car_battery
      - sensor.my_car_range
    to:
conditions:
  - condition: template
    value_template: "{{ trigger.to_state.state not in ['unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: "{{ 'car/soc' if trigger.entity_id == 'sensor.my_car_battery' else 'car/range' }}"
      payload: "{{ trigger.to_state.state }}"
      retain: true
mode: queued
```

- Invia un valore quando cambia, e salta `unavailable` e `unknown`.
- `retain: true` permette al broker di conservare l’ultimo valore, così Nova lo mostra dopo un riavvio.

### Tempo rimanente

Nova lo mostra solo **durante una ricarica**, appena l’auto invia un nuovo valore. Il resto del tempo è sconosciuto in Home Assistant, anche se il broker conserva un valore vecchio: non sarebbe più corretto.

Nova si aspetta **secondi**. Se la tua auto fornisce **ore**, crea una **seconda** automazione solo per il tempo rimanente, e non modificare la prima:

```yaml
alias: Send my car’s time left to Nova
triggers:
  - trigger: state
    entity_id: sensor.my_car_time_to_full
    to:
conditions:
  - condition: template
    value_template: "{{ trigger.to_state.state not in ['unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: car/time_left
      payload: "{{ (trigger.to_state.state | float * 3600) | round | int }}"
      retain: true
mode: queued
```

Poi inserisci `car/time_left` in Nova.

### Con TeslaMate

TeslaMate invia già `battery_level`, `est_battery_range_km` e `charge_limit_soc` come numeri: inserisci i suoi topic in Nova. Il suo `time_to_full_charge` è in ore. Convertilo con questa automazione, poi inserisci `car/time_left` in Nova:

```yaml
alias: Send TeslaMate time left to Nova
triggers:
  - trigger: mqtt
    topic: teslamate/cars/1/time_to_full_charge
conditions:
  - condition: template
    value_template: "{{ trigger.payload not in ['', 'unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: car/time_left
      payload: "{{ (trigger.payload | float * 3600) | round | int }}"
      retain: true
mode: queued
```

## Inviare i valori via HTTP

Prima [crea un token](home-meter.md#il-token), poi scegli **HTTP** per ogni valore in **Impostazioni** > **Veicolo** e premi **Salva**. Leggi l’avviso sull’HTTP che accompagna il token.

```sh
curl -X POST http://<charger address>/api/v1/inputs/vehicle \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"soc_pct": 62}'
```

I campi sono `soc_pct` (batteria, %), `range_km` o `range_mi` (l’unità scelta nella pagina), `charge_time_left_s` (**secondi**) e `charge_limit_pct` (%). Sono accettati i decimali. Invia `null` quando l’auto non fornisce più un valore: Nova smette subito di mostrarlo.

**Invia un valore solo quando cambia.** Un vecchio valore ripetuto sembra nuovo e può fermare una ricarica troppo presto. Controlla il valore e la sua età nella pagina.

### Da Home Assistant

Metti il token in `secrets.yaml` come [per il contatore](home-meter.md#da-home-assistant), e aggiungi questo a `configuration.yaml`:

```yaml
rest_command:
  nova_car:
    url: "http://<charger address>/api/v1/inputs/vehicle"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: >-
      {% set value = states(entity) %}
      {"{{ field }}": {{ value if is_number(value) else 'null' }}}
```

Se hai già una riga `rest_command:`, aggiungi solo quello che sta sotto. Riavvia Home Assistant, poi crea questa automazione con i tuoi due sensori:

```yaml
alias: Send my car to Nova over HTTP
triggers:
  - trigger: state
    entity_id:
      - sensor.my_car_battery
      - sensor.my_car_range
    to:
actions:
  - action: rest_command.nova_car
    data:
      entity: "{{ trigger.entity_id }}"
      field: "{{ 'soc_pct' if trigger.entity_id == 'sensor.my_car_battery' else 'range_km' }}"
mode: queued
```

Invia un valore quando cambia, `null` quando diventa `unavailable` o `unknown`, e un messaggio dopo l’altro. In miglia, scrivi `range_mi`.

Dopo un riavvio della wallbox o un salvataggio delle sue impostazioni, un valore ricompare al suo prossimo cambiamento.

## Cosa vedi

Mentre un’auto è collegata, la schermata **Ricarica** mostra il suo livello della batteria, oppure l’autonomia. **Dettagli** mostra ogni valore e quando è arrivato.

Un valore in grigio ha più di un’ora, oppure un’età sconosciuta. Dopo 24 ore senza notizie, Nova smette di mostrarlo. Scollegare non cancella i valori.

**Un’auto per wallbox.** Nova non può sapere quale auto è collegata. Con due auto, i topic devono riguardare quella che viene caricata.

## Fermati a un livello della batteria o a un’autonomia

1. Apri **Limite di ricarica** > **Questa ricarica**.
2. Scegli **Batteria** o **Autonomia**. Compaiono solo quando Nova ha il valore.
3. Imposta il valore e tocca **Applica limite**.

La schermata mostra per esempio **62 / 80 %**. Scollegare rimuove il limite. Se il limite dell’auto è più basso, l’auto si ferma prima.

Se l’auto smette di inviare dati, **la ricarica continua**. Un limite è una comodità: l’auto protegge comunque la sua batteria.

## Quando un limite non ferma, o ferma in ritardo

Nova ferma la ricarica solo con un valore **nuovo** inviato dopo il collegamento.

- **L’auto invia dati raramente**, oppure è in sospensione. La ricarica si ferma al prossimo invio, anche ben oltre il tuo limite.
- **L’auto ripete il valore di prima.** Collegata all’85% con un limite dell’80%, la ricarica si ferma solo quando l’auto invia un altro numero, per esempio 86%. La schermata dice **In attesa di un nuovo valore dall’auto**.
- **Nova si è appena riconnesso al broker.** Il valore che il broker restituisce allora (conservato grazie a `retain: true`) viene mostrato, ma non ferma mai una ricarica. Lo fanno i messaggi nuovi.
- **È stata cambiata l’unità dell’autonomia.** Togli il limite e impostalo di nuovo.

Dopo **Riprendi senza limite**, non resta alcun limite. Se una tua automazione imposta di nuovo il limite più volte, fermerà di nuovo la ricarica.

Un’automazione dovrebbe ripetere **un solo limite**. Se ripete sia l’80% sia i 300 km, ciascuno sostituisce l’altro: una ricarica fermata riparte, poi si ferma di nuovo.

## Quando il broker rifiuta

Se il tuo broker ha regole di accesso, consenti a Nova di **leggere** ogni topic dell’auto. Per un file di accesso Mosquitto:

```text
user nova
topic read car/soc
topic read car/range
```

Un topic rifiutato è segnato nella sua riga in **Impostazioni** > **Veicolo**.

Con MQTT 3.1.1, un messaggio di più di 512 byte interrompe la connessione, e il limite casa rallenta o mette in pausa la ricarica. Se il messaggio era conservato, eliminalo dal broker, oppure svuota il topic in Nova.

## La ricarica non riprende

Il terzo interruttore di quella pagina, **Avvio manuale**, è un’altra cosa: vedi [Avvia tu ogni ricarica](user-guide.md#avviare-ogni-ricarica-da-solo).

Se la ricarica riprende normalmente, lascia disattivate entrambe le opzioni. Altrimenti, controlla prima il timer e il limite di ricarica dell’auto. Se l’auto riparte solo quando la sblocchi o la ricolleghi, potrebbe essere andata in sospensione.

In **Impostazioni** > **Veicolo**, prova un’opzione alla volta. Premi **Salva** subito sotto gli interruttori. Le modifiche si applicano subito, senza MQTT.

- **Risveglia l’auto**. Quando Nova riprende la ricarica e l’auto non chiede corrente per un minuto, Nova mette in pausa, interrompe per un momento il segnale verso l’auto e offre di nuovo potenza. L’interruzione dura 10 secondi al primo tentativo e 30 secondi al secondo. La wallbox può mostrare «Disabled» o «Disattivata» durante ogni interruzione. In modalità Solare, ogni tentativo attende di nuovo abbastanza sole.
- **Ricarica breve al collegamento**. Se l’auto dovesse attendere il sole o una fascia programmata, Nova offre fino a 8 A per 30 secondi di ricarica prima di attendere. **Questo può prelevare energia dalla rete**, anche fuori dai tuoi orari abituali. Prova questa opzione la prossima volta che colleghi l’auto. Una pausa manuale e il limite casa restano comunque validi.

I risultati dipendono dall’auto. Dopo due tentativi falliti, la schermata **Ricarica** indica che l’auto non chiede corrente. Potrebbe essere carica, in attesa del proprio timer oppure in sospensione.

Ti chiediamo di [segnalare i tuoi risultati su GitHub](https://github.com/KipK/openevse-nova/issues), anche se nessuna delle due opzioni ha aiutato. Indica modello e anno dell’auto, la modalità di ricarica, cosa ha messo in pausa la ricarica e per quanto tempo, le opzioni attivate, e se la ricarica è ripresa al primo tentativo, al secondo o mai.
