[English](../en/badges.md) · [Alle Anleitungen](README.md)

# Mit einem Badge laden

Wenn Ihre Wallbox ein Badge-Lesegerät hat, können Sie das Laden den Personen mit einem Badge vorbehalten. Zunächst braucht niemand ein Badge: Jede Person kann laden.

Das Badge allein genügt, um das Laden zu starten, zu stoppen und fortzusetzen, auch ohne WLAN.

## Im Alltag

| Ich möchte … | Was zu tun ist |
|---|---|
| Laden | Halten Sie das Badge hin und stecken Sie das Auto innerhalb einer Minute ein. Oder stecken Sie zuerst das Auto ein und halten dann das Badge hin |
| Stoppen | Halten Sie dasselbe Badge hin |
| Fortsetzen | Halten Sie es erneut hin |

Halten Sie das Badge etwa eine Sekunde an das Lesegerät. Zwischen zwei Vorgängen nehmen Sie es mindestens drei Sekunden weg. Ein Badge, das auf dem Lesegerät liegen bleibt, zählt nur einmal.

Beispiel: Abends steckt Anna ihr Auto im Modus **Zeitplan** ein und hält ihr Badge hin. Das Laden beginnt um 22:00 von selbst. Überlegt sie es sich um 21:00 anders, hält sie ihr Badge erneut hin, und nichts startet.

- Der gewählte Modus wird beachtet: Im Modus **Solar** oder **Zeitplan** wartet das Auto auf die Sonne bzw. auf die geplante Zeit. Im Modus **Aus** startet ein Badge nichts.
- Nach einem Stopp wartet die Wallbox 30 Sekunden, bevor sie erneut startet. Sie müssen das Badge dafür kein weiteres Mal hinhalten.
- Verbraucht das Haus viel Strom, lässt das [Lastmanagement](load-shedding.md) das Auto warten. Danach startet es von selbst.
- Solange Annas Auto lädt, bewirkt Marcs Badge nichts.
- Hat eine [Grenze für diese Ladung](user-guide.md#diese-ladung-nach-zeit-oder-energie-beenden) das Auto gestoppt, entfernt das Hinhalten des Badges die Grenze und startet das Laden wieder.

**Sie müssen das Badge erneut hinhalten**, sobald das Auto abgesteckt wurde, sowie nach einem Stromausfall, einem Update oder einem Neustart der Wallbox. Nach einem nächtlichen Stromausfall wartet das Auto also auf Ihr Badge. Der [**Start**](user-guide.md#jede-ladung-selbst-starten) einer Ladung ist anders: Nach einem Stromausfall wird er nicht erneut verlangt.

## Badge hinzufügen

1. Öffnen Sie **Einstellungen** > **Zugang** und geben Sie das [Installateur-Passwort](installation.md#das-installateur-passwort) ein.
2. Geben Sie unter **Badges** einen Namen ein, zum Beispiel „Anna“, und drücken Sie **Badge hinzufügen**.
3. Der Bildschirm der Wallbox zeigt `Badge anlernen`. Halten Sie das Badge innerhalb einer Minute an das Lesegerät: Dort erscheint `Badge angelernt`, und auf der Seite erscheint **Badge hinzugefügt.**
4. Setzen Sie den Haken bei **Für das Laden ein Badge verlangen**.

Sie können bis zu 16 Badges speichern. Zum Löschen drücken Sie **Entfernen**. Hat dieses Badge die laufende Ladung gestartet, stoppt die Ladung. Solange ein Badge verlangt wird, muss mindestens eines gespeichert bleiben.

**Den Haken zu setzen stoppt die laufende Ladung.** Halten Sie dann ein Badge hin, um sie fortzusetzen.

Ein Handy taugt meist nicht als Badge: Es gibt bei jedem Mal eine andere Nummer aus.

## Ohne Badge starten

Badge vergessen? Mit **Start ohne Badge über die Webseite oder MQTT erlauben** zeigt der Bildschirm **Laden** den Knopf **Ohne Badge starten**, sobald ein Auto eingesteckt ist. Die Option ist zu Beginn ausgeschaltet.

**Dann kann jede Person in Ihrem Netz das Laden starten**, auch über das eigene WLAN der Wallbox. Das kann auch Home Assistant, wenn Sie [**Befehle annehmen**](home-assistant.md#befehle-annehmen) aktiviert haben: [Die Karte](home-assistant.md#die-karte-für-ihr-dashboard) zeigt dann denselben Knopf.

Diese Erlaubnis gilt nur für das eingesteckte Auto. Die nächste Ladung braucht ein Badge oder erneut **Ohne Badge starten**. Jedes gespeicherte Badge kann diese Ladung stoppen.

Ohne diese Option kann trotzdem jede Person die Ladung auf der Seite pausieren und eine Ladung fortsetzen, die ein Badge bereits erlaubt hat.

## Was die Wallbox sagt

| Bildschirm **Laden** | Bildschirm der Wallbox | Was zu tun ist |
|---|---|---|
| **Halten Sie Ihr Badge zum Laden hin.** | `Badge auflegen` | Halten Sie Ihr Badge hin |
| **Unbekanntes Badge.** | `Badge unbekannt` | Dieses Badge ist nicht gespeichert: Fügen Sie es hinzu |
| **Der Badge-Leser antwortet nicht.** | `RFID-Fehler` | Siehe unten |

Beim Hinzufügen eines Badges kann der Bildschirm der Wallbox auch `Schon bekannt` (dieses Badge ist schon in der Liste) oder `Nicht angelernt` (fügen Sie es erneut hinzu) zeigen.

Der Bildschirm der Wallbox zeigt diese Texte nur, wenn [Nova sie dort anzeigt](user-guide.md#der-bildschirm-der-wallbox).

## Wenn der Leser nicht mehr antwortet

Die laufende Ladung geht weiter. Es kann keine neue Ladung beginnen, auch nicht mit **Ohne Badge starten**.

Bis er repariert ist, entfernen Sie den Haken bei **Für das Laden ein Badge verlangen** unter **Einstellungen** > **Zugang**. Ihre Badges bleiben gespeichert.

Wenn die Seite meldet, dass die Badge-Einstellungen beschädigt sind, drücken Sie **Schutz ausschalten** und fügen Sie Ihre Badges danach erneut hinzu.

## Gut zu wissen

- **Ein Badge kann kopiert werden.** Es hält Vorbeikommende davon ab, Ihre Wallbox zu benutzen, ist aber kein Schloss für hohe Sicherheit.
- Nova zeigt oder sendet die Nummer eines Badges nie. Namen erscheinen nur auf der Seite **Zugang**.
