[English](../en/vehicle.md) · [Alle Anleitungen](README.md)

# Der Akku meines Autos

[Geht das Laden nach einer Pause nicht weiter?](#das-laden-geht-nicht-weiter) Die beiden Optionen dafür funktionieren ohne MQTT.

Nova kann den Akkustand oder die Reichweite Ihres Autos anzeigen und eine Ladung bei 80 % oder bei 300 km stoppen.

Nova spricht nicht mit dem Auto. Etwas in Ihrem Haus muss diese Werte bereits kennen, zum Beispiel die Home-Assistant-Integration Ihres Autos oder TeslaMate, und sie über MQTT oder [über HTTP](#die-werte-über-http-senden) senden.

## Was Sie brauchen

- Nova, [verbunden mit Ihrem MQTT-Broker](home-meter.md#mit-dem-broker-verbinden), oder ein [Token für HTTP](home-meter.md#das-token).
- Über MQTT ein **Topic** (einen Nachrichtennamen) für jeden Wert, den Sie haben. Jede Nachricht enthält nur eine Zahl.

| Wert | Senden | Beispiel |
|---|---|---|
| Akkustand | Prozent, 0 bis 100 | `62` |
| Reichweite | km oder Meilen, 0 bis 2000 | `312.5` |
| Verbleibende Ladezeit | **Sekunden** | `5400` für 1 Std. 30 Min. |
| Eigene Ladegrenze des Autos | Prozent, 0 bis 100 | `90` |

Alle vier sind optional. Senden Sie keinen Text, keine Einheit und kein JSON: `62 %` und `{"level": 62}` werden nicht gelesen.

## Die Topics eintragen

1. Öffnen Sie in Nova mit dem Installateur-Passwort **Einstellungen** > **Fahrzeug**.
2. Wählen Sie für jeden Wert, den Sie haben, **Quelle** > **MQTT** und tragen Sie dessen Topic ein, zum Beispiel `car/soc` und `car/range`. Für HTTP wählen Sie **HTTP** und lesen [unten](#die-werte-über-http-senden) nach.
3. Wählen Sie bei der Reichweite **km** oder **mi**, die Einheit, die Ihr Sender verwendet. Nova rechnet nicht um.
4. Drücken Sie **Speichern**.

Ist MQTT aktiv, verbindet sich Nova beim Speichern erneut mit dem Broker. Ist das Lastmanagement aktiv und der Zähler über MQTT angebunden, kann das Laden kurz pausieren.

## Die Werte aus Home Assistant senden

Erstellen Sie eine neue Automatisierung, öffnen Sie sie als YAML und fügen Sie dies ein. Ersetzen Sie die beiden Sensornamen durch die Ihres Autos.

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

- Sie sendet einen Wert, wenn er sich ändert, und überspringt `unavailable` und `unknown`.
- `retain: true` lässt den Broker den letzten Wert behalten, damit Nova ihn nach einem Neustart anzeigt.

### Restzeit

Nova zeigt die Restzeit nur **während eines Ladevorgangs** an, sobald Ihr Auto einen neuen Wert sendet. Den Rest der Zeit ist sie in Home Assistant unbekannt, auch wenn der Broker einen alten Wert behält: Er wäre nicht mehr richtig.

Nova erwartet **Sekunden**. Liefert Ihr Auto **Stunden**, erstellen Sie eine **zweite** Automatisierung nur für die Restzeit und ändern Sie die erste nicht:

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

Tragen Sie danach `car/time_left` in Nova ein.

### Mit TeslaMate

TeslaMate sendet `battery_level`, `est_battery_range_km` und `charge_limit_soc` bereits als Zahlen: Tragen Sie deren Topics in Nova ein. Sein `time_to_full_charge` ist in Stunden. Rechnen Sie es mit dieser Automatisierung um und tragen Sie danach `car/time_left` in Nova ein:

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

## Die Werte über HTTP senden

Erstellen Sie zuerst ein [Token](home-meter.md#das-token), wählen Sie dann für jeden Wert **HTTP** unter **Einstellungen** > **Fahrzeug** und drücken Sie **Speichern**. Lesen Sie beim Token die Warnung zu HTTP.

```sh
curl -X POST http://<charger address>/api/v1/inputs/vehicle \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"soc_pct": 62}'
```

Die Felder sind `soc_pct` (Akku, %), `range_km` oder `range_mi` (die auf der Seite gewählte Einheit), `charge_time_left_s` (**Sekunden**) und `charge_limit_pct` (%). Dezimalzahlen werden akzeptiert. Senden Sie `null`, wenn das Auto keinen Wert mehr liefert: Nova zeigt ihn sofort nicht mehr an.

**Senden Sie einen Wert nur, wenn er sich ändert.** Ein wiederholter alter Wert sieht neu aus und kann eine Ladung zu früh stoppen. Prüfen Sie den Wert und sein Alter auf der Seite.

### Aus Home Assistant

Legen Sie das Token wie [beim Zähler](home-meter.md#aus-home-assistant) in `secrets.yaml` ab und fügen Sie dies in `configuration.yaml` ein:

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

Haben Sie schon eine Zeile `rest_command:`, fügen Sie nur das darunter Stehende hinzu. Starten Sie Home Assistant neu und erstellen Sie dann diese Automatisierung mit Ihren beiden Sensoren:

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

Sie sendet einen Wert, wenn er sich ändert, `null`, wenn er `unavailable` oder `unknown` wird, und eine Nachricht nach der anderen. In Meilen schreiben Sie `range_mi`.

Nach einem Neustart der Wallbox oder dem Speichern ihrer Einstellungen kommt ein Wert erst bei seiner nächsten Änderung zurück.

## Was Sie sehen

Solange ein Auto eingesteckt ist, zeigt der Bildschirm **Laden** seinen Akkustand, sonst seine Reichweite. **Details** zeigt jeden Wert und wann er ankam.

Ein ausgegrauter Wert ist mehr als eine Stunde alt oder hat ein unbekanntes Alter. Nach 24 Stunden ohne Nachricht zeigt Nova ihn nicht mehr an. Das Abstecken löscht die Werte nicht.

**Ein Auto pro Wallbox.** Nova kann nicht erkennen, welches Auto eingesteckt ist. Bei zwei Autos müssen die Topics zu dem Auto gehören, das lädt.

## Bei einem Akkustand oder einer Reichweite stoppen

1. Öffnen Sie **Ladegrenze** > **Diese Ladung**.
2. Wählen Sie **Akku** oder **Reichweite**. Sie erscheinen nur, solange Nova den Wert hat.
3. Stellen Sie den Wert ein und tippen Sie auf **Grenze übernehmen**.

Der Bildschirm zeigt zum Beispiel **62 / 80 %**. Abstecken hebt die Grenze auf. Ist die eigene Grenze des Autos niedriger, stoppt das Auto zuerst.

Schweigt das Auto, geht das Laden weiter. Eine Grenze ist eine Komfortfunktion: Ihr Auto schützt seinen Akku trotzdem.

## Wenn eine Grenze nicht oder verspätet stoppt

Nova stoppt nur bei einem **neuen** Wert, der nach dem Einstecken gesendet wurde.

- **Das Auto meldet selten** oder schläft. Das Laden stoppt bei der nächsten Meldung, eventuell deutlich über Ihrer Grenze.
- **Das Auto wiederholt den Wert von vorher.** Eingesteckt bei 85 % mit einer Grenze von 80 % stoppt das Laden erst, wenn das Auto eine andere Zahl meldet, zum Beispiel 86 %. Der Bildschirm zeigt **Wartet auf einen neuen Wert vom Auto**.
- **Nova hat sich gerade neu mit dem Broker verbunden.** Der Wert, den der Broker dann zurückgibt (dank `retain: true` gespeichert), wird angezeigt, stoppt aber nie eine Ladung. Neue Nachrichten tun das.
- **Die Einheit der Reichweite wurde geändert.** Heben Sie die Grenze auf und setzen Sie sie erneut.

Nach **Ohne Grenze fortsetzen** bleibt keine Grenze übrig. Setzt eine Ihrer Automatisierungen die Grenze immer wieder, stoppt das Laden dann erneut.

Eine Automatisierung sollte nur **eine** Grenze wiederholen. Wiederholt sie 80 % und 300 km, ersetzt jede die andere: Eine gestoppte Ladung startet erneut und stoppt dann wieder.

## Wenn der Broker ablehnt

Hat Ihr Broker Zugriffsregeln, erlauben Sie Nova, jedes Fahrzeug-Topic zu **lesen**. Für eine Mosquitto-Zugriffsdatei:

```text
user nova
topic read car/soc
topic read car/range
```

Ein abgelehntes Topic ist in seiner Zeile unter **Einstellungen** > **Fahrzeug** markiert.

Mit MQTT 3.1.1 trennt eine Nachricht von mehr als 512 Byte die Verbindung, und das Lastmanagement verlangsamt oder pausiert dann das Laden. War die Nachricht gespeichert, löschen Sie sie am Broker oder leeren Sie das Topic in Nova.

## Das Laden geht nicht weiter

Der dritte Schalter dort, **Manueller Start**, ist etwas anderes: siehe [Jede Ladung selbst starten](user-guide.md#start-each-charge-yourself).

Geht das Laden normal weiter, lassen Sie beide Optionen aus. Andernfalls prüfen Sie zuerst den eigenen Timer und die Ladegrenze des Autos. Startet das Auto nur wieder, wenn Sie es entriegeln oder erneut einstecken, ist es vielleicht eingeschlafen.

Probieren Sie unter **Einstellungen** > **Fahrzeug** jeweils eine Option aus. Drücken Sie **Speichern** direkt unter den Schaltern. Änderungen gelten sofort, ohne MQTT.

- **Auto aufwecken**. Setzt Nova das Laden fort und fordert das Auto eine Minute lang keinen Strom an, pausiert Nova, unterbricht kurz das Signal an das Auto und bietet wieder Strom an. Die Unterbrechung dauert beim ersten Versuch 10 Sekunden und beim zweiten 30 Sekunden. Die Wallbox zeigt während jeder Unterbrechung möglicherweise „Disabled“ oder „Deaktiviert“. Im Modus Solar wartet jeder Versuch erneut auf genug Sonne.
- **Kurze Ladung beim Einstecken**. Müsste das Auto auf Sonne oder ein Zeitfenster warten, bietet Nova bis zu 8 A für 30 Sekunden Laden an, bevor Nova wartet. **Dies kann Strom aus dem Netz ziehen**, auch außerhalb Ihrer üblichen Zeiten. Probieren Sie diese Option beim nächsten Einstecken aus. Eine manuelle Pause und das Lastmanagement gelten weiterhin.

Die Ergebnisse hängen vom Auto ab. Nach zwei erfolglosen Versuchen zeigt der Bildschirm **Laden**, dass das Auto keinen Strom anfordert. Es ist vielleicht vollständig geladen, wartet auf seinen eigenen Timer oder schläft.

Bitte [melden Sie Ihre Ergebnisse auf GitHub](https://github.com/KipK/openevse-nova/issues), auch wenn keine der beiden Optionen geholfen hat. Nennen Sie das Modell und Baujahr des Autos, den Lademodus, was die Ladung pausiert hat und wie lange, die Optionen, die Sie aktiviert haben, und ob das Laden beim ersten Versuch, beim zweiten oder gar nicht wieder startete.
