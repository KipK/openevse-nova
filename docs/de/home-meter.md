[English](../en/home-meter.md) · [Alle Anleitungen](README.md)

# Ihren Stromzähler mit Nova verbinden

Diese Anleitung richtet sich an Personen, die die Hausautomatisierung einrichten. Um das Laden ohne Änderung der Einstellungen zu verstehen, lesen Sie [Lastmanagement](load-shedding.md) oder [Solarladen](solar-charging.md).

> Prüfen Sie die Werte, bevor Sie das Lastmanagement oder das Solarladen aktivieren.

Ihre Hausautomatisierung kann Werte auf zwei Arten senden: über **MQTT** oder über **HTTP** (ohne Broker). Verwenden Sie unter **Einstellungen** das Installateur-Passwort, um [MQTT zu verbinden](#mit-dem-broker-verbinden) oder [ein Token für HTTP zu erstellen](#werte-über-http-senden), und [wählen Sie danach die Messwerte](#messwerte-auswählen). Prüfen Sie, dass die Werte regelmäßig ankommen, bevor Sie mit **Lastmanagement** oder **Solar** weitermachen.

## Welches Beispiel passt zu Ihrer Anlage?

- [Zähler, die bereits Zahlen über MQTT senden](#zähler-die-von-selbst-senden)
- [Linky mit Home Assistant](#automatisierung-in-home-assistant) und [Änderungen für Solarmodule](#linky-mit-solarmodulen)
- [Hausbatterie oder Solarmodule mit Home Assistant](#batterie--und-modulwerte-aus-home-assistant-senden)
- [Solar mit Nulleinspeisung](#nulleinspeisung)
- [Senden über HTTP, ohne MQTT](#werte-über-http-senden)
- [Ein Zähler, der eine überschrittene Grenze meldet](#das-signal-grenzüberschreitung-senden)

**MQTT** lässt Geräte Nachrichten austauschen. Der **Broker** leitet sie weiter. Jeder Messwert hat einen Namen, sein **Topic**, etwa `nova/meter/grid_power`. Der Broker bewahrt **gespeicherte** (retained) Nachrichten auf und sendet sie bei jeder Verbindung erneut.

## Mit dem Broker verbinden

1. Öffnen Sie **Einstellungen** > **MQTT** und setzen Sie den Haken bei **MQTT aktivieren**.
2. Tragen Sie den **Broker-Host (IP-Adresse oder DNS-Name, nicht .local)** ein, zum Beispiel `192.168.1.10`, und den **Broker-Port** (in den meisten Haushalten `1883`). Mit dem Mosquitto-Add-on ist der Host die Adresse von Home Assistant.
3. Füllen Sie **Benutzer** und **Passwort** aus, wenn der Broker sie verlangt.
4. Lassen Sie die anderen Felder, wie sie sind, und drücken Sie **Speichern**. Ändern Sie später die Adresse oder den Port des Brokers, tragen Sie das Passwort erneut ein (oder leeren Sie es): Nova sendet es nicht von selbst an eine neue Adresse.

**Verbindung** sollte `Verbunden` zeigen. Sagt **Letzter Fehler** `Die Antwort des Brokers ist nicht lesbar.`, wählen Sie unter **Protokoll** **MQTT 3.1.1**.

## Die Verbindung verschlüsseln

Ohne Verschlüsselung kann jemand in Ihrem Netz das Broker-Passwort und Ihre Werte lesen. Schalten Sie die Verschlüsselung ein, wenn andere Personen Ihr Netz nutzen oder der Broker nicht in Ihrem Haus steht. In einem Heimnetz, dem Sie vertrauen, können Sie darauf verzichten. Der Broker muss **TLS 1.3** anbieten. Das Mosquitto-Add-on von Home Assistant tut das, sobald es ein Zertifikat hat.

Vor dem Verbinden prüft Nova das Zertifikat des Brokers. Was Sie Nova geben, hängt davon ab, woher dieses Zertifikat stammt:

| Zertifikat des Brokers | Datei, die Sie in Nova wählen |
|---|---|
| Let’s Encrypt | keine |
| Eine andere öffentliche Zertifizierungsstelle (ZeroSSL, Sectigo, DigiCert…) | das **Root**-Zertifikat dieser Zertifizierungsstelle |
| Von Ihnen selbst erstellt | das Zertifikat Ihrer eigenen Zertifizierungsstelle, `ca.crt` unten |

Sobald Sie ein Zertifikat angeben, akzeptiert Nova nichts anderes: Let’s-Encrypt-Zertifikate werden dann abgelehnt, bis Sie das Zertifikat entfernen.

**Hat Ihr Broker schon ein Let’s-Encrypt-Zertifikat** (zum Beispiel das Ihrer Home-Assistant-Adresse): Tragen Sie in Nova diesen Namen als Broker-Host ein, setzen Sie den Haken bei **Verschlüsselte Verbindung (TLS)**, geben Sie das MQTT-Passwort erneut ein, falls Sie eines haben (der Port ändert sich), und drücken Sie **Speichern**. Es gibt keine Datei zu wählen. Dieser Name muss aus Ihrem Heimnetz auch zu Ihrem Broker führen.

**Stammt das Zertifikat von einer anderen öffentlichen Zertifizierungsstelle**: Laden Sie das Root-Zertifikat von deren Webseite herunter. Es liegt manchmal bei Ihrem Zertifikat, unter einem Namen wie `root` oder `CA`. Gehen Sie in Nova wie bei Let’s Encrypt vor und wählen Sie diese Datei ebenfalls, bevor Sie **Speichern** drücken. Sie darf nur **ein** Zertifikat enthalten: `fullchain.pem` zum Beispiel enthält mehrere und wird abgelehnt. Erneuern Sie das Zertifikat des Brokers, ändert sich in Nova nichts, solange die Root gleich bleibt.

**Andernfalls erstellen Sie ein eigenes Zertifikat.** Sie brauchen einen Computer mit OpenSSL 3, zum Beispiel einen Linux-Rechner. Unter Windows verwenden Sie Git Bash, installiert mit Git für Windows, und tippen zuerst `export MSYS_NO_PATHCONV=1`. Unter macOS installieren Sie `openssl@3` mit Homebrew und schreiben `$(brew --prefix openssl@3)/bin/openssl` statt `openssl`. In diesem Beispiel ist der Broker unter `192.168.1.10` erreichbar: Tragen Sie Ihre eigene Adresse ein. Für einen Namen schreiben Sie `DNS:` und den Namen statt `IP:` und der Adresse.

1. Führen Sie in einem leeren Ordner diese zwei Befehle aus. Der erste erstellt Ihre eigene **Zertifizierungsstelle**, der zweite das Zertifikat des Brokers, von dieser unterschrieben. Beide gelten zehn Jahre.

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My home authority" -keyout ca.key -out ca.crt
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My broker" -addext "subjectAltName=IP:192.168.1.10" -addext "basicConstraints=critical,CA:FALSE" -CA ca.crt -CAkey ca.key -keyout mqtt-key.pem -out mqtt-cert.pem
```

2. Kopieren Sie `mqtt-cert.pem` und `mqtt-key.pem` in den Ordner `ssl` von Home Assistant.
3. Setzen Sie in den Einstellungen des Mosquitto-Add-ons **certfile** auf `mqtt-cert.pem` und **keyfile** auf `mqtt-key.pem` und starten Sie das Add-on neu. Ersetzen Sie keine anderen Dateien im Ordner `ssl`: Home Assistant braucht sie vielleicht.
4. Öffnen Sie in Nova **Einstellungen** > **MQTT**. Der Broker-Host muss genau die Adresse oder der Name aus Schritt 1 sein. Setzen Sie den Haken bei **Verschlüsselte Verbindung (TLS)**: Der Port wechselt auf `8883`. Geben Sie deshalb das MQTT-Passwort erneut ein, falls Sie eines haben. Wählen Sie die Datei `ca.crt` und drücken Sie **Speichern**.

Bewahren Sie `ca.key` sicher auf und kopieren Sie es nirgendwohin: Wer es hat, kann Ihren Broker nachahmen. Die Dateien, deren Name `key` enthält, bleiben geheim, und Nova fragt nie danach.

**Geben Sie Nova die Zertifizierungsstelle (`ca.crt`), nicht das Zertifikat des Brokers.** Dann können Sie das Zertifikat des Brokers erneuern, ohne Nova anzufassen. Haben Sie nur ein Zertifikat des Brokers, das sich selbst unterschrieben hat, akzeptiert Nova auch diese Datei, bis es erneuert wird.

Gut zu wissen:

- Nova akzeptiert Schlüssel vom Typ **ECDSA P-256 oder P-384** und **RSA**-Schlüssel mit 2048 bis 4096 Bit. Pro Datei nimmt Nova ein Zertifikat an, im PEM- oder DER-Format.
- Der Broker muss eine kurze Kette senden: sein Zertifikat und eine oder zwei Zertifizierungsstellen, insgesamt etwa 4000 Byte. Eine längere Kette lehnt Nova ab.
- Um Daten zu prüfen, braucht Nova die Uhrzeit. Ohne Internet siehe den Zeitserver auf der Seite **Netzwerk**.
- Das Ändern oder Entfernen des Zertifikats braucht das Installateur-Passwort, auch wenn die MQTT-Seite offen ist. Um die Verschlüsselung auszuschalten, geben Sie das MQTT-Passwort erneut ein.
- Haben Sie jedem erlaubt, die MQTT-Seite zu öffnen (**Zugang**), kann jede Person in Ihrem Netz die Broker-Einstellungen ändern.
- Startet Nova nach dem Einschalten der Verschlüsselung immer wieder neu, stoppen Sie den Broker und schalten Sie die Verschlüsselung in Nova aus.

## Was Sie senden

**Eine einfache Zahl pro Topic** (außer beim [Signal Grenzüberschreitung](#das-signal-grenzüberschreitung-senden)): `1240` oder `230.5`. Keine Einheit, kein Text, kein JSON, kein Dezimalkomma. Alles andere wird als Fehler angezeigt.

| Zeile unter **Messwerte** | Wert |
|---|---|
| **Netzleistung** | Leistung des ganzen Hauses, Auto eingeschlossen, in W oder VA. Positiv, wenn Sie Strom aus dem Netz beziehen, negativ, wenn Sie einspeisen |
| **Netzstrom L1** (bei einer Phase: **Strom der Phase, an der die Wallbox hängt**) | Ampere auf dieser Phase, Auto eingeschlossen |
| **Netzstrom L2**, **Netzstrom L3** | nur bei drei Phasen |
| **Batterieleistung** (Solarladen mit Hausbatterie) | siehe [Batterieleistung](#batterieleistung) |
| **Solarleistung für das Auto** (Solarladen) | siehe [Solarleistung für das Auto](#solarleistung-für-das-auto) |
| **Spannung** (optional) | Volt, siehe [Spannung](#spannung) |
| **Empfangene Leistungsgrenze** (optional) | siehe [Empfangene Leistungsgrenze](#empfangene-leistungsgrenze) |
| **Signal Grenzüberschreitung** (optional) | `ON` oder `OFF`, keine Zahl: siehe [Das Signal Grenzüberschreitung senden](#das-signal-grenzüberschreitung-senden) |

Eine Leistungsgrenze braucht **Netzleistung**. Eine Strombegrenzung braucht den Strom jeder Phase, die die Wallbox nutzt. Lassen Sie die anderen Zeilen leer.

**Watt, nicht Kilowatt.** Für 1,24 kW senden Sie `1240`. Senden Sie `1.24`, verlangsamt das Lastmanagement das Laden nie.

**W oder VA.** Manche Zähler, wie der französische Linky, geben VA an. Senden Sie den Wert so, wie er ist: Nova zählt 1 VA als 1 W. Für das Lastmanagement liegt man damit auf der sicheren Seite. Beim Solarladen stimmt das nicht immer: Was Sie ins Netz einspeisen, kann größer aussehen, als es ist. Ohne Batterie oder mit **Erst das Auto** ist das in Ordnung. Mit **Erst die Batterie** braucht Nova einen Wert in W oder [die Korrektur](#linky-mit-solarmodulen). Haben Sie einen Zähler in W, nehmen Sie diesen vor.

**In festem Abstand senden**, auch wenn sich der Wert nicht ändert, zum Beispiel alle 30 Sekunden. Sonst glaubt Nova, der Zähler sei ausgefallen.

**Verwenden Sie nie einen Timer, der den letzten Wert erneut sendet.** Ein toter Zähler würde lebendig wirken, und Nova würde mit alten Zahlen weiterladen. Ein Timer ist nur sicher, wenn er zuerst prüft, dass der Sensor noch meldet, wie [hier](#batterie--und-modulwerte-aus-home-assistant-senden).

## Messwerte auswählen

1. Öffnen Sie **Einstellungen** > **Messwerte**.
2. Wählen Sie in jeder benötigten Zeile die **Quelle**: **MQTT**, dann tragen Sie das Topic unter **MQTT-Topic** genau so ein, wie es gesendet wird; oder [**HTTP**](#werte-über-http-senden). Die anderen lassen Sie auf **Deaktiviert**. Manche Zeilen stehen unter **Weitere Messwerte**. Sie können beides mischen.
3. Drücken Sie **Speichern**. Nova vergisst die Werte und wartet auf neue. Ist das Lastmanagement aktiv, pausiert das Laden oder fällt in der Zwischenzeit auf 6 A.

Jede Zeile zeigt dann den letzten Wert und sein Alter, zum Beispiel `Das Haus bezieht 1.240 W aus dem Netz`. Prüfen Sie es: Schalten Sie einen Wasserkocher ein, die Leistung sollte um etwa 2000 W steigen. Ist die Richtung umgekehrt, ändern Sie das Vorzeichen dort, wo der Wert gesendet wird.

**Ignorierte Nachrichten** umfasst gespeicherte Werte, unbekannte Topics und zu große Nachrichten. Einige gespeicherte Nachrichten bei der Verbindung sind normal.

## Automatisierung in Home Assistant

Home Assistant sendet Werte nicht von selbst: Dafür braucht es eine Automatisierung. Diese ist für einen Linky-Zähler gedacht, der von einem ZLinky über zigbee2mqtt gelesen wird. Sie läuft jedes Mal, wenn der Zähler eine Nachricht sendet, und nur dann.

Ersetzen Sie `zigbee2mqtt/zlinky` durch das Topic Ihres Geräts und prüfen Sie die Namen der Werte auf dessen Seite in zigbee2mqtt:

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

- **Vorzeichen und Einheit**: Ändern Sie `factor` nur bei der Netzleistung, nie bei Spannung oder Strom. Verwenden Sie `-1000` für kW und eine umgekehrte Richtung zugleich.
- **Dreiphasiger Linky im Standardmodus**: `apparent_power` ist nur Phase 1. Ersetzen Sie es durch `total_apparent_power`, sonst sieht das Lastmanagement etwa ein Drittel dessen, was das Haus verbraucht.
- **Solarmodule**: Die Scheinleistung eines Linky zeigt nur, was Sie beziehen. Siehe [Linky mit Solarmodulen](#linky-mit-solarmodulen).
- **Lassen Sie `retain: false` stehen** und die Option `retain` des zigbee2mqtt-Geräts ausgeschaltet.
- **Alte Werte**: Mit der Option `cache_state` von zigbee2mqtt (standardmäßig an) wiederholt jede Nachricht alle Werte. Aktualisiert sich einer nicht mehr, während die anderen weiterlaufen, kann Nova das nicht erkennen.
- **Eigene Sensoren**: Setzen Sie [`force_update: true`](https://www.home-assistant.io/integrations/sensor.mqtt/) und verwenden Sie einen `state`-Trigger, damit derselbe Wert erneut gesendet wird.

## Zähler, die von selbst senden

Ein Zähler, der einfache Zahlen über MQTT sendet, braucht keine Hausautomatisierung: Tragen Sie sein Topic in Nova ein. Beispiel für ein Shelly Gen1: `shellies/<id>/emeter/0/power`.

zigbee2mqtt kann auch jeden Wert auf einem eigenen Topic senden. In seiner `configuration.yaml`:

```yaml
advanced:
  output: attribute_and_json
```

Verwenden Sie dann Topics wie `zigbee2mqtt/zlinky/apparent_power` (dreiphasig im Standardmodus: `total_apparent_power`) oder `zigbee2mqtt/zlinky/rms_current`. Ein ZLinky liest manche Werte nur alle 600 Sekunden, außer Sie ändern dessen `measurement_poll_interval`: Prüfen Sie, dass jeder Wert, den Sie nutzen, etwa alle 30 Sekunden ankommt. Verwenden Sie nicht `attribute` allein: Die Werte in Home Assistant würden nicht mehr aktualisiert. Diese Einstellung gilt für alle Ihre Zigbee-Geräte und verdoppelt deren Nachrichten ungefähr. Halten Sie Topics kurz (höchstens 52 Zeichen): Benennen Sie das Gerät bei Bedarf um.

## Linky mit Solarmodulen

Für das Solarladen braucht **Netzleistung** einen einzigen Wert mit Vorzeichen: was Sie beziehen **minus** was Sie einspeisen. Senden Sie die beiden nie auf zwei Topics.

Mit einem ZLinky in zigbee2mqtt ist das Bezogene `apparent_power`, das Eingespeiste `injected_v_a`. Löschen Sie in der [Automatisierung oben](#automatisierung-in-home-assistant) die drei Zeilen von `apparent_power` (`key`, `topic`, `factor`), damit nur eine Automatisierung **Netzleistung** sendet. Fügen Sie dann diese hinzu:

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

- Prüfen Sie auf der Geräteseite, dass beide Werte vorhanden sind. Sie gibt es nur beim Linky im Standardmodus. Beide müssen etwa alle 30 Sekunden ankommen: siehe `measurement_poll_interval` [in den Zählereinstellungen](#zähler-die-von-selbst-senden).
- **Dreiphasiger Linky**: Verwenden Sie für das Bezogene `total_apparent_power`. `apparent_power` ist nur Phase 1.
- **Erst die Batterie, ohne Zähler in W**: Ziehen Sie 300 von dem ab, was Sie einspeisen. Ersetzen Sie die `payload`-Zeilen durch:

```yaml
          payload: >
            {{ trigger.payload_json.apparent_power
               - ([trigger.payload_json.injected_v_a - 300, 0] | max) }}
```

  Hat das Batteriesystem eine eigene Netzmessung in W mit Vorzeichen, senden Sie diese stattdessen als **Netzleistung**.

## Batterieleistung

Ein Wert in W: **positiv**, wenn die Batterie das Haus versorgt, **negativ**, wenn sie geladen wird. Dieses Vorzeichen verwendet auch das Energie-Dashboard von Home Assistant. Macht Ihr Sensor das Gegenteil, drehen Sie das Vorzeichen um. Für kW multiplizieren Sie mit 1000.

Sendet Ihre Batterie oder Ihr Wechselrichter selbst eine einfache Zahl über MQTT, tragen Sie einfach deren Topic in Nova ein. Wenn nicht, verwenden Sie die Automatisierung unten.

## Solarleistung für das Auto

Wird verwendet, wenn **Wonach Nova sich richtet** auf **Solarleistung für das Auto** steht. Nova übernimmt den Wert so, wie er ist: Das Haus oder die Batterie werden nicht abgezogen.

- **Die Leistung Ihrer Module** reicht, wenn Sie ins Netz einspeisen, Ihr Zähler das aber nicht zeigt. Nova zieht den Haushaltsverbrauch nicht ab, daher kann es sein, dass Sie mehr Strom aus dem Netz beziehen.
- **Bei begrenzter Einspeisung oder Nulleinspeisung** senden Sie nicht die Leistung der Module: siehe [Nulleinspeisung](#nulleinspeisung).

## Batterie- und Modulwerte aus Home Assistant senden

Ersetzen Sie `sensor.battery_power` und `sensor.solar_power` durch Ihre Sensoren und löschen Sie den Teil, den Sie nicht brauchen.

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

Die Automatisierung sendet alle 30 Sekunden, aber **nur, solange der Sensor selbst noch meldet**. Entfernen Sie diese Prüfung nicht: Ohne sie wirkt ein toter Sensor lebendig, und das Auto lädt aus dem Netz.

Testen Sie es: Trennen Sie die Quelle, warten Sie 3 Minuten und prüfen Sie unter **Messwerte**, dass der Wert nicht mehr ankommt. Manche Integrationen geben weiterhin einen alten Wert als neu aus; verwenden Sie einen solchen Sensor nicht. Ein Sensor, der nur bei einer Änderung seines Wertes meldet, wird bei gleichbleibendem Wert nicht gesendet, und das Laden pausiert.

Ein Wechselrichter, der nachts abschaltet, sendet dann nichts. Nova meldet, dass kein aktueller Wert vorliegt: Das ist normal.

## Nulleinspeisung

Bei Nulleinspeisung erscheint die ungenutzte Sonne auf keinem Zähler. Home Assistant muss die Leistung berechnen, die das Auto nutzen darf, und als **Solarleistung für das Auto** senden:

**was die Module jetzt liefern könnten − das Haus ohne das Auto − was die Batterie zuerst braucht − eine Reserve**

- **Was die Module liefern könnten**: die mögliche Leistung, die Ihr Wechselrichter meldet, eine Solarprognose für diesen Moment oder ein Lichtsensor auf dem Dach, umgerechnet in Watt. Die Leistung, die Ihre Module **jetzt** erzeugen, ist **nicht** dasselbe.
- **Das Haus ohne das Auto**: Ihr Zähler erfasst das Auto mit. Ziehen Sie es ab, sonst hört das Laden immer wieder von selbst auf.
- **Die Batterie**: Ziehen Sie ab, was sie zuerst bekommen soll. Ziehen Sie nichts ab, damit das Auto zuerst lädt. Nova ignoriert dabei ihre eigene Einstellung **Hausbatterie**.
- **Akzeptierte Netzleistung**: nicht hinzurechnen. Nova tut das.
- **Zwei Wallboxen**: Teilen Sie die Leistung zwischen ihnen auf.

Nova veröffentlicht die Leistung des Autos. Fügen Sie sie in Home Assistant in `configuration.yaml` hinzu und starten Sie Home Assistant neu. Ersetzen Sie `nova/<device id>` durch das **Basis-Topic für veröffentlichte Werte** auf der Seite **MQTT**:

```yaml
mqtt:
  sensor:
    - name: "Nova charge power"
      state_topic: "nova/<device id>/power_w"
      unit_of_measurement: "W"
      device_class: power
      force_update: true
```

Behalten Sie `force_update: true` bei: Ohne es zeichnet Home Assistant einen gleich bleibenden Wert nicht auf, und die Automatisierung unten hört auf zu senden. Dasselbe gilt für Ihre eigenen MQTT-Sensoren.

Dann diese Automatisierung. Ersetzen Sie `sensor.solar_possible_power` und `sensor.house_power` durch Ihre Sensoren und `sensor.nova_charge_power`, falls der Sensor des Autos anders heißt. Alle drei müssen in W sein.

`sensor.house_power` ist **nicht** der Wert des Netzzählers. Es ist alles, was die Geräte des Hauses verbrauchen, woher auch immer der Strom kommt (Module, Batterie oder Netz), Auto eingeschlossen, aber **ohne** das, was die Batterie lädt.

Ist ein Name falsch, wird nichts gesendet, und es gibt keine Fehlermeldung. Prüfen Sie, dass **Solarleistung für das Auto** unter **Messwerte** einen Wert zeigt. Tut er das nicht, suchen Sie jeden Namen in der Zustandsliste von Home Assistant.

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

Für eine Batterie, die zuerst geladen werden soll, kann die Zeile `battery` so aussehen (2000 W, bis sie zu 95 % voll ist):

```yaml
        {% set battery = 2000 if states('sensor.battery_level') | float(0) < 95 else 0 %}
```

**Eine Prognose** ändert sich seltener als alle 90 Sekunden. Geben Sie ihrer Zeile eine eigene Grenze, etwas mehr als den Abstand zwischen zwei Aktualisierungen (bei stündlichen Aktualisierungen `timedelta(minutes=70)`), und nehmen Sie eine größere Reserve. Sie bleibt eine Schätzung.

## Das Signal Grenzüberschreitung senden

Optional. Nutzen Sie es, wenn Ihr Zähler meldet, wann Ihre vertraglich vereinbarte Leistung überschritten wird. Es wirkt nur, solange das Lastmanagement aktiv ist. Was Nova damit tut: [Das Signal Grenzüberschreitung](load-shedding.md#das-signal-grenzüberschreitung).

1. Öffnen Sie unter **Einstellungen** > **Messwerte** den Bereich **Weitere Messwerte**. Wählen Sie unter **Signal Grenzüberschreitung** die **Quelle**. Bei MQTT tragen Sie das **MQTT-Topic** ein, zum Beispiel `nova/meter/grid_overrun`. Dann **Speichern**.
2. Über MQTT senden Sie `ON` oder `OFF` (`true`/`false` und `1`/`0` funktionieren ebenfalls). Über HTTP senden Sie `true`, `false` oder `null`, wenn der Wert verloren geht.
3. Prüfen Sie, dass die Zeile **Ja** oder **Nein** mit einem aktuellen Alter zeigt.

Regeln:

- Entnehmen Sie es **derselben Nachricht** wie die Zählerwerte und senden Sie es **mit jedem davon**, ob das Signal ein- oder ausgeschaltet ist.
- **Nie von einem Timer**, der den letzten Zustand wiederholt: Ein toter Zähler würde lebendig wirken.
- **Nicht als gespeicherte Nachricht (retained).** Nova ignoriert ein so gesendetes Signal.
- **Nur ein Sender.** Bei zwei gewinnt die letzte Nachricht.

Mit Home Assistant fügen Sie dies am Ende der `actions` der [Zähler-Automatisierung](#automatisierung-in-home-assistant) hinzu. Es passt zu einem Linky im Standardmodus, gelesen von einem ZLinky (`status_register_breakout`, `depassement_ref_pow`). Für einen anderen Zähler ersetzen Sie `(trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow')` an beiden Stellen durch `trigger.payload_json.get('name')`, wobei `name` der Name des Werts „Grenze überschritten“ in den Nachrichten Ihres Zählers ist. Dieser Wert muss in jeder Nachricht stehen:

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

**Über HTTP** senden Sie das Signal **in einer eigenen Anfrage**: Kann es nicht gelesen werden, kommt der Leistungswert trotzdem an. Mit dem [Token](#das-token) und der `secrets.yaml` aus [Aus Home Assistant](#aus-home-assistant) fügen Sie diesen Befehl unter `rest_command:` in `configuration.yaml` hinzu und starten Sie Home Assistant neu:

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

Dann diese Automatisierung, die bei jeder Nachricht des Zählers läuft:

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

## Spannung

Optional. Sie macht die Energiewerte genauer, und das Lastmanagement nutzt sie, um Ihre Leistungsgrenze in Ampere umzurechnen. Ohne sie nutzt Nova **Spannung pro Phase** aus **Einstellungen** > **Elektroinstallation**.

Senden Sie die Spannung **einer Phase an der Wallbox**: etwa 230 V in Europa, 240 V in den USA. Nicht die 400 V zwischen zwei Phasen, nicht die 120 V einer US-Steckdose.

Ein falscher Wert ist gefährlich für Ihre Hauptsicherung. Bei einer Grenze von 9000 W und 3000 W Hausverbrauch auf einer Phase erlaubt 230 V dem Auto 26 A. Sendet das Topic `120`, erlaubt Nova bis zu 50 A.

Nova behält die zuletzt empfangene Spannung, auch wenn der Zähler stehen bleibt.

## Empfangene Leistungsgrenze

Optional. Ihre Hausautomatisierung kann die Grenze des Lastmanagements senken, zum Beispiel in Spitzenzeiten. Tragen Sie bei **Empfangene Leistungsgrenze** das **Topic** ein, das sie nutzt, keine Zahl.

- Nova verwendet den niedrigeren Wert aus diesem und Ihrer eigenen Grenze. Dieser Wert kann Ihre Grenze nie anheben. `0` pausiert das Laden.
- **Über MQTT senden Sie sie als gespeicherte Nachricht (retained).** Nova vergisst sie bei jedem Neustart und jedem Speichern von **MQTT** oder **Messwerten** und erhält eine gespeicherte sofort zurück.
- **Über HTTP senden Sie sie einmal pro Änderung** (`grid_power_limit_w`). Nach einem Neustart oder Speichern gilt nur Ihre eigene Grenze, bis sie erneut gesendet wird. Sie dürfen sie ab und zu erneut senden, um sie schneller zurückzubekommen.
- Sie läuft nie ab: Um zur Normalität zurückzukehren, senden Sie Ihre normale Grenze.

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

Unter **Was Nova sieht** im **Lastmanagement** zeigt **Angewandte Leistungsgrenze** dann `4.000 W`.

## Werte über HTTP senden

Nutzen Sie dies, wenn Sie keinen MQTT-Broker haben oder Ihr Sender HTTP bevorzugt. Werte, Einheiten und Vorzeichen sind dieselben wie bei MQTT.

1. [Erstellen Sie ein Token](#das-token).
2. Wählen Sie in **Einstellungen** > **Messwerte** als **Quelle** für jeden Wert, den Sie senden, **HTTP**, dann **Speichern**. Jede Zeile zeigt dann die Adresse und den Namen des Werts (das *Feld*).
3. Senden Sie die Werte, wie unten beschrieben.
4. Prüfen Sie die Zeile: Sie zeigt den Wert und sein Alter. Schalten Sie einen Wasserkocher ein: Die Netzleistung sollte um etwa 2000 W steigen.

```sh
curl -X POST http://<charger address>/api/v1/inputs/measurements \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"grid_power_w": 2300}'
```

`<charger address>` ist die Adresse, die Sie zum Öffnen der Nova-Seite eintippen, am besten die IP-Adresse. Die Wallbox antwortet mit `{"accepted":true}`.

| Feld | Wert |
|---|---|
| `grid_power_w` | Leistung des Hauses in W oder VA: positiv aus dem Netz bezogen, negativ ins Netz eingespeist |
| `grid_current_l1_a`, `grid_current_l2_a`, `grid_current_l3_a` | Ampere auf jeder Phase |
| `grid_voltage_v` | Volt, siehe [Spannung](#spannung) |
| `grid_power_limit_w` | siehe [Empfangene Leistungsgrenze](#empfangene-leistungsgrenze) |
| `battery_power_w` | positiv: die Batterie versorgt das Haus; negativ: sie wird geladen |
| `solar_power_w` | [Solarleistung für das Auto](#solarleistung-für-das-auto) |
| `grid_overrun` | `true` oder `false`: das [Signal Grenzüberschreitung](#das-signal-grenzüberschreitung-senden) |

- **Dezimalzahlen sind erlaubt**: `2300.5`. Eine einfache Zahl mit Punkt, ohne Anführungszeichen und ohne Einheit.
- **W, nie kW.** Für 2,3 kW senden Sie `2300`. Senden Sie `2.3`, glaubt Nova, das Haus verbrauche 2 W: Das Lastmanagement schützt dann Ihre Hauptsicherung nicht mehr.
- **Mehrere Werte** können in einer Nachricht stehen: `{"grid_power_w": 2300, "grid_voltage_v": 231}`. Wird einer abgelehnt, wird keiner übernommen.
- **Ein verlorener Wert**: Senden Sie `null`, zum Beispiel `{"grid_power_w": null}`. Nova reagiert dann sofort, als wäre der Zähler angehalten. Die letzte Spannung und die zuletzt empfangene Leistungsgrenze bleiben in Gebrauch.
- **Wie oft**: wie bei MQTT, in festem Abstand, zum Beispiel alle 30 Sekunden, und nur mit aktuellen Werten. Kommen die Werte nicht mehr, wendet Nova an, was Sie für einen angehaltenen Zähler gewählt haben, nach der Verzögerung unter **Lastmanagement**.
- **Während eines Firmware-Updates** der Wallbox kann eine Nachricht abgelehnt werden. Senden Sie die nächste mit einem aktuellen Wert. Halten Sie nie einen alten Wert zurück, um ihn später zu senden.

### Das Token

Das Token ist ein langes Geheimnis, mit dem ein Sender Werte an die Wallbox geben kann.

1. Öffnen Sie **Einstellungen** > **Zugang**. Drücken Sie unter **HTTP-Token** auf **Token erstellen**.
2. Geben Sie das Installateur-Passwort ein und bestätigen Sie.
3. Drücken Sie sofort auf **Kopieren**: Das Token wird nur einmal angezeigt.

- Es gibt **ein Token** für alle Sender, und es läuft nicht ab. Es bleibt nach einem Neustart oder einer Passwortänderung erhalten. Ein Zurücksetzen auf die Werkseinstellungen entfernt es.
- Es kann **nur Werte senden**. Es kann keine Einstellung ändern und das Laden nicht steuern.
- **Token ersetzen**, wenn Sie es verloren haben oder glauben, dass es jemand gesehen hat. Das alte hört sofort auf zu funktionieren: Geben Sie das neue jedem Sender.
- **Token widerrufen**, wenn Sie HTTP nicht mehr nutzen. Bereits empfangene Werte werden alt, als hätte der Sender aufgehört. Die letzte Spannung und die zuletzt empfangene Leistungsgrenze bleiben bis zu einem Neustart oder dem Speichern der Einstellungen in Gebrauch.

HTTP ist **nicht verschlüsselt**: Jemand in Ihrem lokalen Netz kann das Token lesen, es erneut senden oder falsche Werte schicken. Nutzen Sie es nur in einem Netz, dem Sie vertrauen, und öffnen Sie es nie dem Internet.

### Aus Home Assistant

Dies sendet einen Sensor alle 30 Sekunden, unverändert. Legen Sie das Token in `secrets.yaml` ab, nach dem Wort `Bearer`:

```yaml
nova_authorization: "Bearer <token>"
```

In `configuration.yaml`, dann Home Assistant neu starten:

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

Dann diese Automatisierung:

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

- Der Befehl sendet `sensor.grid_power` so, wie er ist: Der Sensor muss **in W** messen, mit dem Vorzeichen der Tabelle. Tut er das nicht, ersetzen Sie die **ganze letzte Zeile** von `payload` durch die passende Zeile:
  - in kW: `{"grid_power_w": {{ (value | float * 1000) | round(1) if is_number(value) else 'null' }}}`
  - in W, Vorzeichen umgekehrt: `{"grid_power_w": {{ (value | float * -1) | round(1) if is_number(value) else 'null' }}}`
  - in kW **und** Vorzeichen umgekehrt: `{"grid_power_w": {{ (value | float * -1000) | round(1) if is_number(value) else 'null' }}}`
- Ein Sensor, der `unavailable` oder `unknown` ist, wird als `null` gesendet.
- Ein Sensor, der nicht mehr meldet, wird **nicht gesendet**: Ein alter Wert wirkt nie frisch. Entfernen Sie diese Prüfung nicht.
- `mode: single` startet nie eine zweite Nachricht, solange eine noch unterwegs ist, und `timeout: 5` gibt nach 5 Sekunden auf.
- **Für einen anderen Wert** erstellen Sie auf dieselbe Weise einen zweiten Befehl und eine zweite Automatisierung, damit jeder Sensor seine eigene Prüfung hat. Nicht für die Leistungsgrenze: Sie wird bei jeder Änderung gesendet, nicht alle 30 Sekunden.

Home Assistant zeigt keinen Fehler, wenn die Wallbox eine Nachricht ablehnt: Sehen Sie unter **Einstellungen** > **System** > **Protokolle** nach `Status code` und lesen Sie [Fehlerbehebung](troubleshooting.md#werte-über-http-senden).

## Verspätete Werte

Manche Zähler senden ihre Ampere später als ihre Watt. Dadurch wird das Laden ohne Grund verlangsamt oder pausiert. Zur Prüfung, während das Auto nicht lädt:

1. Beobachten Sie Leistung und Strom unter **Messwerte**.
2. Schalten Sie einen Wasserkocher ein und eine Minute später wieder aus.
3. Ampere mal etwa 230 sollten sich zusammen mit den Watt bewegen (bei drei Phasen addieren Sie die drei).

Hinken die Ampere hinterher, lassen Sie **Strombegrenzung je Phase (A)** leer und verwenden Sie nur die Leistungsgrenze. Bei drei Phasen ist dann keine einzelne Phase geschützt.

## Wenn die Einstellungen verloren gegangen sind

Zeigt Nova **MQTT-Einstellungen nicht lesbar**, ist MQTT ausgeschaltet und die Einstellungen sind verloren. Tragen Sie **MQTT** erneut ein und speichern Sie, dann jedes Topic unter **Messwerte**. Vergessen Sie nicht **Empfangene Leistungsgrenze**: Ohne sie gilt nur Ihre eigene Grenze, und nichts warnt Sie.

## Weitere Details

**Gespeicherte Werte.** Lassen Sie **Gespeicherte Werte verwenden** ausgeschaltet. Eine gespeicherte Nachricht kann Stunden alt sein. Ist die Option aus, ignoriert Nova sie und zählt sie unter **Ignorierte Nachrichten**. Ist sie an, zeigt Nova sie als `gespeichert, Alter der Messung unbekannt`; für das Lastmanagement kann sie dann nur den Strom senken. **Empfangene Leistungsgrenze** wird in beiden Fällen akzeptiert.

**Topics.** Kein `+` oder `#`, kein `/` an einem Ende, kein `$` am Anfang, jedes nur einmal verwendet. Sie dürfen nicht unter dem eigenen **Basis-Topic für veröffentlichte Werte** von Nova liegen (`nova/<device id>`, sofern Sie das nicht ändern). Nova veröffentlicht `online` oder `offline` auf `<base>/availability`.

**Test ohne Zähler.** Mit `nova/meter/grid_current_l1` in der Zeile L1 zeigt dies `12,5 A`:

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

Verlangt der Broker ein Passwort, fügen Sie `-u <user> -P <password>` den Testbefehlen hinzu.
