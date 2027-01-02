[English](../en/solar-charging.md) · [Alle Anleitungen](README.md)

# Mit Solarstrom laden

Stecken Sie das Auto ein und wählen Sie auf dem Bildschirm **Laden** den Modus **Solar**. Nova passt das Laden an den Strom an, der nach dem Bedarf Ihres Hauses übrig bleibt. Sehen Sie **Solar** nicht? Prüfen Sie die [Einrichtung](#schnelleinrichtung).

## Warum wartet mein Auto?

Das Laden beginnt, nachdem etwa ein bis zwei Minuten lang ein stetiger Überschuss da war. Mit den üblichen Einstellungen braucht das Minimum von 6 A etwa **1400 W auf einer Phase** oder **4100 W auf drei Phasen**. Hat Ihre Hausbatterie Vorrang, steigt diese Schwelle.

Auch wenn Sie **Fortsetzen** antippen, wartet das Auto auf genug Sonne.

## Verwende ich Netzstrom?

Das kann vorkommen. Zieht eine Wolke vorbei, lädt Nova standardmäßig fünf Minuten lang mit 6 A weiter. Das Netz kann den Unterschied decken. Bleibt die Wolke, pausiert das Laden und setzt sich von selbst fort, sobald genug Leistung frei ist.

Ihre Einstellungen können außerdem [zusätzlichen Netzstrom erlauben](#akzeptierte-netzleistung), auch nachts.

## Früher weg?

- Um jetzt zu laden, tippen Sie auf [**Boost**](scheduled-charging.md#ich-brauche-das-auto-jetzt).
- Um über Nacht nachzuladen, [planen Sie das Laden in günstigen Zeiten](scheduled-charging.md#tagsüber-sonne-nachts-nachladen).
- Um das Laden nach einem Stromausfall ausgeschaltet zu lassen, wählen Sie **Aus**.

## Meldungen auf dem Bildschirm Laden

![Der Bildschirm Laden im Modus Solar: 2,5 kW, der Sonne folgend bis 11 A](../images/en/solar.png)

| Was Sie sehen | Was es bedeutet |
|---|---|
| `Folgt der Sonne: bis …` | Das Auto lädt mit dem Überschuss |
| `Wenig Sonne: 6 A noch … lang, dann eine Pause.` | Eine Wolke |
| `Lädt nicht. Startet von selbst bei genug Sonne. Boost lädt sofort.` | Es wird gewartet. Um jetzt zu laden, drücken Sie **Boost** oder wählen **Normal** |
| `Mit 6 A, Pause in …` oder `Laden pausiert:`, gefolgt von einem Grund | Kein brauchbarer Wert kommt an. Prüfen Sie Ihren Zähler oder Ihre Hausautomatisierung sowie **Einstellungen** > **Messwerte** |
| `Solarladen ist ausgeschaltet: Wählen Sie Normal oder Aus.` | Die Einstellung **Solar** ist ausgeschaltet |

---

## Solar-Einrichtung für Installateure

### Schnelleinrichtung

Die Einstellungsseiten fragen nach dem Installateur-Passwort, außer Sie haben sie [offen gelassen](installation.md#wählen-sie-welche-seiten-nach-dem-passwort-fragen).

1. [Verbinden Sie Ihren Stromzähler mit Nova](home-meter.md), über MQTT oder [über HTTP](home-meter.md#werte-über-http-senden). Um den Überschuss zu erfassen, muss der Messwert sowohl den Bezug als auch die Einspeisung zeigen.
2. **Prüfen Sie die Grenzen der Wallbox.** Prüfen Sie unter **Einstellungen** > **Elektroinstallation** **Maximaler Strom des Stromkreises** und **Anzahl der Phasen** und drücken Sie dann **Speichern**.
3. Öffnen Sie **Einstellungen** > **Solar** und schalten Sie **Solarladen aktivieren** ein.
4. Wählen Sie **Wonach Nova sich richtet**: siehe [Welche Wahl für Ihr Zuhause](#welche-wahl-für-ihr-zuhause).
5. Mit einer Hausbatterie stellen Sie **Hausbatterie** ein: siehe [Hausbatterie](#hausbatterie). Die anderen Einstellungen lassen Sie unverändert und drücken **Speichern**.
6. **Prüfen Sie die Richtung.** Die Seite zeigt eine Zeile wie `Gerade jetzt: 1200 W gehen ins Netz`. Vergleichen Sie sie mit Ihrem Zähler.
7. **Prüfen Sie, ob der Zähler das Auto sieht.** Stecken Sie das Auto ein und laden Sie im Modus **Normal**. Warten Sie bei stetiger Sonne auf einen neuen Wert auf der Seite **Solar**: Es muss weniger ins Netz gehen oder mehr aus dem Netz kommen.
   - Läuft es in die andere Richtung, stimmt das Vorzeichen nicht. Ändern Sie es dort, wo der Wert gesendet wird. Mit der [Linky-Solarautomatisierung](home-meter.md#linky-mit-solarmodulen) tauschen Sie im `payload` `apparent_power` und `injected_v_a`.
   - Bleibt der Wert gleich, prüfen Sie, ob die Hausbatterie das Auto versorgt. Sonst fehlt dem Zähler vielleicht der Verbrauch des Autos. Klären Sie das, bevor Sie **Solar** verwenden.
8. Wählen Sie auf dem Bildschirm **Laden** den Modus **Solar**.

Mit **Solarleistung für das Auto** gibt es keinen Netzwert. Prüfen Sie stattdessen, ob der Wert auf der Seite **Solar** zu seiner Quelle passt. Berechnet Ihre Hausautomatisierung den Wert, darf er nicht sinken, nur weil das Auto lädt.

### Welche Wahl für Ihr Zuhause

Manche Häuser speisen wenig oder gar nichts ins Netz ein: Die Solaranlage drosselt dann die Module. Fragen Sie Ihren Solarinstallateur, wenn Sie es nicht wissen.

| Ihr Zuhause | **Wonach Nova sich richtet** |
|---|---|
| Ihr Zähler zeigt den Überschuss, der ins Netz geht | **Ins Netz eingespeiste Leistung** (die übliche Wahl) |
| Sie speisen ins Netz ein, aber der Zähler, den Sie an Nova senden, zeigt das nicht | **Solarleistung für das Auto**, mit der Leistung Ihrer Module. Nova zieht nicht ab, was das Haus verbraucht |
| Ihre Einspeisung ist auf weniger als 1380 W begrenzt (4140 W auf drei Phasen) | **Ins Netz eingespeiste Leistung**, mit genug [akzeptierter Netzleistung](#akzeptierte-netzleistung), um die Lücke zu füllen. Beispiel auf einer Phase: Einspeisung auf 1000 W begrenzt, 400 W akzeptieren. Nicht mit **Erst die Batterie** |
| Es wird nie etwas ins Netz eingespeist (Nulleinspeisung), keine Batterie | **Solarleistung für das Auto**, [berechnet von Ihrer Hausautomatisierung](home-meter.md#nulleinspeisung) |
| Nulleinspeisung mit Hausbatterie | Dasselbe. Ziehen Sie ab, was die Batterie zuerst bekommen muss |

Mit **Erst die Batterie** ist eine Einspeisegrenze schon unter 1580 W zu niedrig (4340 W auf drei Phasen).

Bei begrenzter Einspeisung oder Nulleinspeisung senden Sie Nova nicht die Leistung, die Ihre Module erzeugen: Die Module sind gedrosselt, diese Zahl zeigt also nicht, was sie liefern könnten.

### Hausbatterie

Diese Einstellung gibt es nur mit **Ins Netz eingespeiste Leistung**.

- **Keine**: Sie haben keine Batterie.
- **Erst die Batterie**: Die Batterie wird vor dem Auto geladen. Nova lässt dafür etwa 200 W ins Netz. Das Auto startet, wenn etwa 1580 W ins Netz gehen (4340 W auf drei Phasen). Der Wert **Batterieleistung** ist optional; mit ihm reagiert Nova schneller, wenn die Batterie das Haus versorgt.
- **Erst das Auto**: Die Leistung, die die Batterie lädt, zählt für das Auto. Nova braucht den Wert **Batterieleistung**. Die Batterie darf zudem die [akzeptierte Netzleistung](#akzeptierte-netzleistung) liefern.

Den Batteriewert senden Sie wie unter [Batterieleistung](home-meter.md#batterieleistung) beschrieben.

**Ein Warmwasserboiler, der Ihren Überschuss nutzt** (ein Solar-Diverter): Mit **Erst die Batterie** behält er den Vorrang vor dem Auto, bis das Wasser warm ist.

**Hausbatterie an sonnigen Tagen immer noch schwach?** Wählen Sie **Aus**, damit die Batterie Zeit zum Laden hat.

**Zähler in VA**, etwa ein Linky: Mit **Erst die Batterie** braucht Nova einen Netzwert in W, sonst kann die Batterie dem Auto Ladung entziehen. Als **Netzleistung** senden Sie den Netzwert des Batteriesystems, falls es einen gibt (in W). Gibt es keinen, lesen Sie [die Korrektur für einen Linky](home-meter.md#linky-mit-solarmodulen). Ohne Batterie oder mit **Erst das Auto** funktioniert VA so, wie es ist.

### Akzeptierte Netzleistung

**Akzeptierte Netzleistung (W oder VA)** ist die Leistung, die Sie zuzukaufen bereit sind, damit das Auto 6 A erreicht. Der Wert ist 0, bis Sie ihn ändern.

Über 6 A erhöht nur zusätzlicher Solarstrom den Ladestrom. So wirkt ein Zuschuss von 700 W auf einer Phase.

| Überschuss | Das Auto bekommt |
|---|---|
| 500 W | nichts: 500 + 700 W sind weniger als die 6 A, die das Auto braucht |
| 900 W | 6 A mit Zukauf aus dem Netz |
| 2300 W | 10 A, nur aus der Sonne |

**Ab 1380 W akzeptierter Netzleistung** (4140 W auf drei Phasen) lädt das Auto mit 6 A ganz ohne Sonne, **auch nachts**.

Um mit 16 A aus Sonne und Netz zusammen zu laden, verwenden Sie den Modus **Normal** mit einer [Ladegrenze](user-guide.md#ladegrenze-festlegen) von 16 A. Der verfügbare Solarstrom wird weiterhin genutzt, das Netz liefert den Rest. Eine Hausbatterie kann das Auto ebenfalls versorgen und sich dabei entladen.

Diese Einstellung wird mit **Erst die Batterie** nicht verwendet.

### Wolken, Unterbrechungen und Tage ohne Sonne

Bleiben die Zählerwerte aus, hält Nova 6 A für die unten genannte Zeit und pausiert dann. Das Lastmanagement kann das Laden sofort pausieren.

**Weiterladen, wenn die Sonne nachlässt (Sekunden)** legt fest, wie lange mit 6 A weitergeladen wird: standardmäßig 300 (fünf Minuten), 0 für keine Zeit. Bei 300 schaltet sich die Wallbox höchstens zehnmal pro Stunde ein. **Bei 0 kann sie bis zu 40-mal pro Stunde ein- und ausschalten.** Mit **Erst das Auto** lassen Sie den Wert bei 300: Unter 240 kann ein kleiner Überschuss das Laden immer wieder stoppen und neu starten. Manche Autos brechen das Laden nach mehreren Pausen ab: Erhöhen Sie dann den Wert.

### Pause, Fortsetzen und Stopp

Wenn Sie während des Ladens auf **Solar** wechseln, kann der Strom sofort sinken. Ein Timer an der Wallbox selbst kann das Laden auch stoppen, ohne dass Nova es bemerkt. [Pause und Fortsetzen](user-guide.md#pausieren-und-fortsetzen)

Nach dem Ausschalten des Solarladens prüfen Sie auf dem Bildschirm **Laden**, ob das Auto noch lädt, oder drücken Sie **Fortsetzen**: Eine Ladung, die gerade erst begonnen hat, kann pausiert bleiben.

### Gut zu wissen

- **Drei Phasen**: Zum Start braucht es etwa 4100 W Überschuss, auch für ein Auto, das nur auf einer Phase lädt.
- **Manche Autos brauchen mehr als 6 A**, um zu laden. Der Renault Zoe zum Beispiel braucht 8 bis 10 A.
- **Das Lastmanagement** kann ebenfalls aktiviert sein: Es gilt die niedrigere der beiden Grenzen.
- **Zwei Wallboxen an einem Zähler**: Verwenden Sie den Modus **Solar** jeweils nur an einer, oder lassen Sie Ihre Hausautomatisierung den Überschuss mit **Solarleistung für das Auto** aufteilen.
- **Zählerwert ist zu alt nach (Sekunden)** wird mit dem Lastmanagement geteilt. Ein längerer Wert lässt das Lastmanagement später reagieren, wenn ein Zähler keine Werte mehr sendet.
- **Ihr Zähler** sollte seine aktuellen Werte in festem Abstand senden. Ein Mittelwert über eine Minute ist in Ordnung. Ein Mittelwert über zwei Minuten oder mehr nicht.
- **W oder VA**: Nova zählt 1 VA als 1 W. Haben Sie einen Zähler in W, nehmen Sie diesen vor.
