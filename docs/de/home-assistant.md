[English](../en/home-assistant.md) · [Alle Anleitungen](README.md)

# Nova in Home Assistant

Home Assistant kann Ihre Wallbox anzeigen und sie steuern, wenn Sie das erlauben. Es wird nichts hinzugefügt, bevor Sie es einschalten.

Diese Seite behandelt das Anzeigen der Wallbox in Home Assistant. Um nur Zähler- oder Fahrzeugwerte ohne MQTT zu senden, lesen Sie [Werte über HTTP senden](home-meter.md#werte-über-http-senden).

## Einschalten

Sie brauchen Home Assistant mit der Integration **MQTT** und Nova, [verbunden mit demselben Broker](home-meter.md#mit-dem-broker-verbinden).

1. Öffnen Sie in Nova mit dem Installateur-Passwort **Einstellungen** > **MQTT**.
2. Setzen Sie den Haken bei **Home Assistant** und drücken Sie **Speichern**.
3. Innerhalb von 30 Sekunden zeigt Home Assistant unter **Einstellungen** > **Geräte & Dienste** > **MQTT** ein neues Gerät. Es trägt den Namen Ihrer Wallbox.

Um die Wallbox aus Home Assistant zu steuern, setzen Sie außerdem den Haken bei **Befehle annehmen**. **Dann kann jeder, der auf dem Broker veröffentlichen darf, das Laden steuern.** Betreiben Sie den Broker im Heimnetz, mit einem Passwort. Sie können außerdem [die Verbindung verschlüsseln](home-meter.md#die-verbindung-verschlüsseln).

Ist das Lastmanagement oder das Solarladen aktiv, lesen Sie [dies](#bevor-sie-eine-option-ändern), bevor Sie speichern.

## Die Karte für Ihr Dashboard

Die [**OpenEVSE Nova Card**](https://github.com/KipK/openevse-nova-card) zeigt Ihre Wallbox und steuert sie von einem Dashboard aus: Zustand, Leistung, Strombegrenzung, Modus, Boost, Ladegrenze. Sie wählen die Wallbox, den Rest findet die Karte.

<img src="../images/home-assistant-card.png" alt="Die Karte: Solarladen mit 2,5 kW, Akku bei 64 % mit einer Grenze von 80 %, Stromregler, Modus, Pause und Boost" width="320">

Sie brauchen Home Assistant 2026.11 oder neuer und ein Administratorkonto, um die Karte zu installieren.

1. Öffnen Sie in Home Assistant **Einstellungen** > **Marketplace** > **Über Link hinzufügen**.
2. Fügen Sie `https://github.com/KipK/openevse-nova-card` ein, fügen Sie es hinzu und installieren Sie dann **OpenEVSE Nova Card**.
3. Laden Sie die Seite neu. Fügen Sie auf Ihrem Dashboard die Karte **OpenEVSE Nova** hinzu und wählen Sie Ihre Wallbox.

Ohne **Befehle annehmen** zeigt die Karte nur an. Zum Nachlesen oder wenn etwas schiefgeht, siehe [die Anleitung der Karte](https://github.com/KipK/openevse-nova-card/blob/main/docs/en/guide.md).

## Was erscheint

Die Namen sind immer auf Englisch, unabhängig von der Sprache von Home Assistant. Hat die Wallbox keinen Strom oder kein Netz, zeigen alle den Status nicht verfügbar.

- **Laden**: Charge enabled, Status, Charging, Problem, Vehicle connected, Pause reason, Resumes in, Closed gates, Fault code, Controller link, Warnings, Current, Power, Voltage, Temperature, Session energy, Session charging time, Total energy, Wi-Fi signal.
- **Grenzen und Modi**: Charging mode, Current limit, Temporary limit, Temporary limit left, Permitted current, Limited by, Installer maximum, Boost, Boost time, Session limit, Session energy limit, Session energy limit used, Session time limit, Session time limit used, Session limit reached.
- **Mit aktivem Solarladen**: Solar state, Solar reason, Solar hold left, Solar current, Solar power for the car, Battery power.
- **Mit aktivem Lastmanagement**: Load shedding state, Load shedding reason, Load shedding current, Load shedding power limit.
- **Bei einem der beiden**: Grid power.
- **Mit [Fahrzeug-Topics](vehicle.md)**: Vehicle battery, Vehicle range, Vehicle charge time left, Vehicle charge limit sowie die beiden Einstellungen Session battery limit und Session range limit.
- **Wenn [ein Badge verlangt wird](badges.md)**: Badge access, Start without badge allowed. Nie der Name oder die Nummer eines Badges.
- **Mit aktivem Zeitplan**: In einem Zeitfenster Schedule goal reached, Schedule goal, Next schedule change, Schedule slots. Zeitfenster werden in Nova geändert, nicht in Home Assistant.

**Charge enabled** (Laden freigegeben) ist aus, wenn das Laden angehalten ist, bis Sie handeln: Modus Aus, eine Pause, ein Stopp durch etwas anderes, eine erreichte Grenze für diese Ladung oder ein Auto, das auf den [Start](user-guide.md#start-each-charge-yourself) wartet. Es bleibt an, solange Nova nur wartet, zum Beispiel auf den Zeitplan oder die Sonne.

**Current limit** (Strombegrenzung) ist das, was Sie gewählt haben. **Permitted current** (erlaubter Strom) ist das, was Nova jetzt erlaubt, und **Limited by** (begrenzt durch) sagt, warum. **Current** (Strom) ist das, was das Auto tatsächlich aufnimmt.

**Total energy** (Gesamtenergie) kann dem Energie-Dashboard hinzugefügt werden.

## Ein Beispiel: Benachrichtigung, wenn das Laden stoppt

Erstellen Sie eine neue Automatisierung, öffnen Sie sie als YAML und fügen Sie dies ein. Ersetzen Sie die beiden Entitäts-IDs durch Ihre: Klicken Sie auf der Geräteseite auf **Charging** (lädt gerade), dann auf das Zahnrad, und kopieren Sie die **Entitäts-ID**. Gehen Sie für **Session energy** (Energie dieser Ladung) ebenso vor. Ersetzen Sie `notify.mobile_app_my_phone` durch Ihr Handy.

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

## Befehle annehmen

Mit aktiviertem **Befehle annehmen** erhalten Sie außerdem:

- **Charge enabled** wird zu einem Schalter: Aus pausiert, Ein setzt das Laden fort. Weigert sich Nova fortzusetzen, bleibt der Schalter aus, und **Command refused** (Befehl abgelehnt) sagt, warum. Verwenden Sie keine Automatisierung, die ihn immer wieder einschaltet: Sie würde eine erreichte Grenze für diese Ladung aufheben, und das Laden würde wieder beginnen. Hat die Wallbox eine Störung, vertrauen Sie **Status**, nicht diesem Schalter. Verlangt die Wallbox ein Badge, startet sie nur, wenn [Ohne Badge starten](badges.md#ohne-badge-starten) erlaubt ist.
- Schaltflächen: **Boost until unplugged**, **Stop Boost**, **Clear session limit**.
- **Temporary limit command**: ein Strom in mA, ein Leerzeichen, eine Dauer in Sekunden (1 Minute bis 24 Stunden). `8000 7200` bedeutet 8 A für 2 Stunden. `0` hebt sie auf. Die Uhr der Wallbox muss gestellt sein. Dieses Feld kann den zuletzt gesendeten Befehl zeigen, auch wenn er abgelehnt wurde: Lesen Sie das Ergebnis unter **Temporary limit** und **Temporary limit left**.
- **Command refused**: ein Ereignis, das sagt, warum ein Befehl nicht angewendet wurde.

Fünf Werte werden zu Einstellungen, die Sie ändern können: **Charging mode** (Lademodus, eine Liste), **Current limit** (von 6 A bis zum Installateur-Maximum), **Boost time**, **Session energy limit** und **Session time limit**. Bei den letzten drei bedeutet `0` keine Grenze. Sonst verwenden Sie mindestens 15 Minuten für Boost, 1 kWh für die Energie und 5 Minuten für die Zeit. Liegt das Installateur-Maximum unter 6 A, lässt sich **Current limit** nicht ändern.

Mit [Fahrzeug-Topics](vehicle.md) halten **Session battery limit** (%) und **Session range limit** (km oder mi) das Laden bei diesem Wert an. `0` bedeutet keine Grenze. Eine Grenze wird abgelehnt, solange Nova den Wert des Autos nicht hat. **Befehle annehmen** an- oder abzuwählen ersetzt diese beiden ebenfalls.

Die Grenzen von Nova und Ihres Installateurs gelten weiter. Keine Einstellung des Installateurs lässt sich ändern.

**Wenn Sie Befehle annehmen an- oder abwählen**, werden diese fünf und **Charge enabled** durch neue Entitäten ersetzt. Die Namen, die Sie ihnen gegeben haben, und die Automatisierungen, die sie nutzen, gehen verloren: Prüfen Sie danach Ihre Automatisierungen. Entscheiden Sie sich daher früh.

### Eine zeitweise Grenze mit zwei Schiebereglern

Erstellen Sie ein Skript, öffnen Sie es als YAML und fügen Sie dies ein. Ersetzen Sie die ID durch die Ihrer Entität **Temporary limit command** und `16` durch Ihr Maximum.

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

Beim Start fragt Home Assistant nach dem Strom und der Dauer.

## Gute Gewohnheiten

- **Ein Befehl kann ohne Meldung verloren gehen**, zum Beispiel während die Einstellungen **MQTT** gespeichert werden. Prüfen Sie **Status** nach einem wichtigen Befehl. Bei einem schlechten Netz kann ein Befehl auch bis zu 45 Sekunden verspätet ankommen.
- **[Eine Sprache hinzuzufügen](user-guide.md#choose-your-language) stoppt MQTT** höchstens 30 Sekunden lang. Die Wallbox zeigt sich als nicht verfügbar, und ein Befehl, der dann gesendet wird, geht verloren.
- **Senden Sie dieselbe Grenze für diese Ladung nicht immer wieder.** Jedes Mal beginnt die Zählung bei null, sodass die Grenze unter Umständen nie erreicht wird.
- **Ändern Sie den Modus oder die Strombegrenzung nicht ständig** (alle paar Sekunden oder Minuten, den ganzen Tag). Jede Änderung kann in den Speicher der Wallbox geschrieben werden, der sich abnutzt.
- **Wird ein Stopp abgelehnt** (**Command refused** zeigt `busy` oder `outcome_unknown`), prüfen Sie **Status**. Lädt das Auto noch, senden Sie den Befehl erneut.
- Wenn Sie Befehle selbst veröffentlichen, setzen Sie niemals `retain`. Nova ignoriert gespeicherte Befehle, aber mit MQTT 3.1.1 kann ein alter Befehl als neu zurückkommen, zum Beispiel wenn zwei Broker miteinander verbunden sind.

## Bevor Sie eine Option ändern

Das Speichern der **MQTT**-Einstellungen, auch dieser beiden Kästchen, lässt Nova die Zählerwerte vergessen und neu verbinden. Ist das Lastmanagement aktiv, pausiert das Laden oder fällt auf 6 A, wie Ihre Einstellungen es vorsehen, bis neue Werte ankommen. Das kann über eine Minute dauern. Dasselbe gilt für eine Solarladung. Wählen Sie einen Zeitpunkt, an dem das keine Rolle spielt.

## Wenn Ihr Broker Zugriffsregeln hat

Überspringen Sie dies, wenn Sie das Mosquitto-Add-on mit den Standardeinstellungen nutzen.

Ersetzen Sie `nova/garage` durch das **Basis-Topic für veröffentlichte Werte** auf der Seite **MQTT**. Nova muss:

- in `nova/garage/#` und `homeassistant/#` schreiben dürfen;
- `nova/garage/set/+` (Befehle) und `homeassistant/status` lesen dürfen;
- Ihre [Messwert-Topics](home-meter.md#messwerte-auswählen) und [Fahrzeug-Topics](vehicle.md#wenn-der-broker-ablehnt) lesen dürfen, falls Sie diese nutzen.

Für eine Mosquitto-Zugriffsdatei:

```text
user nova
topic write nova/garage/#
topic read nova/garage/set/+
topic write homeassistant/#
topic read homeassistant/status
topic read nova/meter/#
```

Tun Befehle nichts, prüfen Sie, ob das Lesen von `set/+` erlaubt ist. Mosquitto gibt dafür keine Meldung aus; andere Broker lassen die Seite von Nova sagen: `Der Broker lässt keine Befehle durch`. Messwerte funktionieren weiter. Bricht stattdessen die Verbindung ständig ab, wählen Sie die beiden Kästchen ab oder korrigieren Sie die Regeln.

Mit MQTT 3.1.1 trennt eine Nachricht von mehr als 512 Byte auf einem Befehls-Topic die Verbindung. War sie gespeichert, löschen Sie sie am Broker.

Die Befehls-Topics unter `nova/garage/set/` sind `mode`, `current_limit_ma`, `temporary_limit`, `boost_s`, `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct`, `session_limit_range`, `charge_enabled` (senden Sie `ON` zum Fortsetzen, `OFF` zum Pausieren), sowie `boost`, `stop_boost`, `clear_session_limit` (senden Sie `PRESS`). `mode` nimmt `normal`, `off`, `solar` oder `scheduled` entgegen. Die anderen nehmen eine ganze Zahl in der Einheit, auf die ihr Name endet (mA, s, Wh, %), und `session_limit_range` in der für die Reichweite gewählten Einheit (km oder Meilen). `temporary_limit` nimmt mA, ein Leerzeichen und Sekunden.

## Alles entfernen

1. Lassen Sie MQTT eingeschaltet. Entfernen Sie unter **Einstellungen** > **MQTT** den Haken bei **Home Assistant** (und bei **Befehle annehmen**) und drücken Sie **Speichern**.
2. Warten Sie 30 Sekunden: Das Gerät verschwindet aus Home Assistant.

Bleibt es (die Wallbox wurde inzwischen neu gestartet), setzen Sie den Haken bei **Home Assistant**, speichern Sie, wählen Sie ihn dann ab und speichern Sie erneut.

Haben Sie MQTT zuerst ausgeschaltet, den Broker gewechselt, die Wallbox ersetzt oder zurückgesetzt, löschen Sie das Gerät in Home Assistant: **Einstellungen** > **Geräte & Dienste** > **MQTT**, öffnen Sie das Gerät und wählen Sie dann **Löschen** in seinem Menü.
