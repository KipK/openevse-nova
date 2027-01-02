[English](../en/troubleshooting.md) · [Alle Anleitungen](README.md)

# Fehlersuche

Tippen Sie auf dem Bildschirm **Laden** auf eine Warnung oder öffnen Sie **Details**, um zu sehen, was das Laden aufhält.

- [Die Seite öffnet sich nicht oder die Wallbox zeigt eine Störung](#wenn-etwas-nicht-stimmt)
- [Das Laden wird langsamer oder pausiert](#warum-ist-das-laden-begrenzt-oder-pausiert)
- [Die Wallbox ist heiß](#die-wallbox-ist-heiß) oder [eine Sicherheitsprüfung ist ausgeschaltet](#der-zustand-der-wallbox)
- [Über HTTP gesendete Werte werden abgelehnt oder fehlen](#werte-über-http-senden)
- [Ein Update funktioniert nicht](#ein-update-funktioniert-nicht)
- [Eine Sprache kommt nicht an](#eine-sprache-kommt-nicht-an)
- [Mein Auto wartet auf Sonne](solar-charging.md#meldungen-auf-dem-bildschirm-laden) oder [auf ein Zeitfenster](scheduled-charging.md#uhrzeit-und-zeitzone)
- [Die Wallbox wartet auf Zählerwerte](load-shedding.md#wenn-etwas-nicht-stimmt)
- [Das nächste Auto lädt nicht](#ladegrenzen-und-stromausfälle)
- [Der Akku meines Autos fehlt oder das Laden stoppt nicht](vehicle.md#wenn-eine-grenze-nicht-oder-verspätet-stoppt)
- [Ich habe das Installateur-Passwort vergessen](installation.md#sie-haben-das-installateur-passwort-verloren)

## Wenn etwas nicht stimmt

| Was Sie sehen | Wahrscheinliche Ursache | Was Sie tun können |
|---|---|---|
| Die Seite öffnet sich nicht | Handy in einem anderen Netz, oder die IP-Adresse der Wallbox hat sich geändert | Verbinden Sie sich mit Ihrem WLAN zu Hause. Suchen Sie die IP-Adresse in der Geräteliste Ihres Routers. Prüfen Sie, ob die Wallbox Strom hat |
| **Keine Verbindung zur Wallbox. Verbindung wird neu aufgebaut…** | Das WLAN ist schwach oder die Wallbox ist aus | Gehen Sie näher an Ihren Router und prüfen Sie den Strom |
| **Die Wallbox hat die Live-Verbindung abgelehnt.** | Zu viele Seiten oder Geräte sind geöffnet | Schließen Sie andere Seiten |
| **Laden aus** | Der Modus ist **Aus** | Tippen Sie auf **Zurück zu Normal** |
| **Pausiert. Drücken Sie „Fortsetzen“, um zu laden.** | Jemand hat das Laden pausiert, oder die Wallbox war schon gestoppt, als Nova neu startete | Tippen Sie auf **Fortsetzen** |
| **Drücken Sie Start, um zu laden.** | Sie haben gewählt, [jede Ladung selbst zu starten](user-guide.md#jede-ladung-selbst-starten) | Tippen Sie auf **Start**. Keine Schaltfläche zu sehen? Prüfen Sie, ob das Auto eingesteckt ist |
| Das Laden beginnt nicht nach dem Zeitplan | Das Auto ist während des Wartens möglicherweise in den Schlafmodus gegangen | Prüfen Sie die [Uhr der Wallbox und die Zeitplan-Tage](scheduled-charging.md). Sind beide richtig, prüfen Sie, ob das Auto schläft |
| **Stellen Sie zuerst die Uhr der Wallbox.** | Die Wallbox kennt die Uhrzeit nicht | Prüfen Sie, ob Ihr WLAN das Internet erreicht |
| **Der Ladecontroller antwortet nicht** | Die beiden Teile der Wallbox sprechen nicht mehr miteinander | Schalten Sie den Sicherungsautomaten der Wallbox eine Minute lang aus und wieder ein. Das hebt eine Pause auf. Bleibt es so, rufen Sie Ihren Installateur |
| **Störung der Wallbox** | Die Wallbox hat ein elektrisches Problem erkannt | Siehe unten |

**Störung der Wallbox.** Öffnen Sie **Details** und notieren Sie Name und Code der Störung. Schalten Sie den Sicherungsautomaten der Wallbox aus und stecken Sie das Auto aus. Fassen Sie kein beschädigtes Kabel an. Sieht nichts verbrannt aus, schalten Sie einmal wieder ein. Kommt die Störung zurück, lassen Sie die Wallbox aus und rufen Sie eine Elektrofachkraft.

Für alles andere (ein anderes WLAN, ein vergessenes Passwort, ein Update) siehe die [Einrichtungsanleitung](installation.md).

## Werte über HTTP senden

Die Wallbox antwortet auf jede Nachricht. `{"accepted":true}` bedeutet, dass sie die Werte erhalten hat. Andernfalls gilt:

| Antwort | Was Sie tun können |
|---|---|
| `401` | Das Token ist falsch, wurde ersetzt oder widerrufen. Prüfen Sie die Zeile `Bearer` oder [erstellen Sie ein neues Token](home-meter.md#das-token) |
| `403` | Verwenden Sie die IP-Adresse der Wallbox als Adresse des Absenders |
| `409` `inputs_changed` | Die Einstellungen wurden gespeichert, während die Nachricht ankam. Senden Sie sie mit einem aktuellen Wert erneut |
| `400` | Die Nachricht ist keine einfache Liste von Feldern und Zahlen: keine Einheit, keine Anführungszeichen um eine Zahl, keine Uhrzeit |
| `422` mit einem Feldnamen | Dieser Wert ist auf der Seite nicht auf **HTTP** gestellt, liegt außerhalb des Bereichs (zum Beispiel mA statt A) oder die Reichweite ist in der anderen Einheit angegeben |
| `503` | Die Wallbox ist beschäftigt, zum Beispiel während eines Zurücksetzens. Die nächste Nachricht klappt |

**Die Zeile sagt „Der Sender hat keinen Wert gemeldet“:** Der Sender hat `null` gesendet. Prüfen Sie seinen Sensor. **„Bisher nichts vom Sender empfangen.“:** Seit dem letzten Start oder Speichern ist nichts angekommen. Testen Sie mit dem [`curl`-Beispiel](home-meter.md#werte-über-http-senden).

## Warum ist das Laden begrenzt oder pausiert?

Die niedrigste Grenze gilt immer. Die Meldung auf dem Bildschirm Laden nennt sie.

| Meldung | Was sie bedeutet |
|---|---|
| **Nach … wie gewünscht gestoppt.** | [Die Grenze dieser Ladung](user-guide.md#diese-ladung-nach-zeit-oder-energie-beenden) ist erreicht |
| **Bei … wie gewünscht gestoppt.** | [Der Akkustand oder die Reichweite, die Sie gewählt haben](vehicle.md#bei-einem-akkustand-oder-einer-reichweite-stoppen), ist erreicht |
| **Wartet auf einen neuen Wert vom Auto.** | [Nova stoppt beim nächsten neuen Wert des Autos](vehicle.md#wenn-eine-grenze-nicht-oder-verspätet-stoppt) |
| **Ihre Grenze gilt als Maximum.** | Sie haben diese Grenze gewählt. Erhöhen Sie sie, wenn Sie möchten |
| **Installationsgrenze** | Das Maximum, das der Installateur eingestellt hat |
| **Das Kabel begrenzt das Laden** | Ihr Ladekabel kann nicht mehr tragen: [Kabelerkennung](charger-settings.md#kabelerkennung) |
| **Wallbox heiß: Strom gesenkt** | [Die Wallbox schützt sich vor der Hitze](#die-wallbox-ist-heiß) |
| **Maximum des Controllers** | Das [Maximum des Controllers](charger-settings.md#die-drei-maximalen-ströme) |
| **Grenze bei Verlust der Verbindung zum Controller** | Eine Sicherheitsgrenze, wenn Nova den Kontakt zum Controller verliert |
| **Halten Sie Ihr Badge zum Laden hin.** | Die Wallbox [verlangt ein Badge](badges.md) |
| Eine Meldung zur **Sonne** | Modus **Solar**: siehe [Solarladen](solar-charging.md#meldungen-auf-dem-bildschirm-laden) |
| Eine Meldung zum **Zeitplan**, einem Zeitfenster oder einem **Ziel** | Modus **Zeitplan**: siehe [Laden nach Zeitplan](scheduled-charging.md) |
| Eine Meldung zu Ihrem **Haus** oder Ihrem **Zähler** | Das [Lastmanagement](load-shedding.md) schützt Ihre Hauptsicherung |
| **Störung der Wallbox** | Die Wallbox hat aus Sicherheitsgründen angehalten. Siehe [die Tabelle oben](#wenn-etwas-nicht-stimmt) |

Ein Hinweis **Warnungen** oben auf dem Bildschirm Laden bedeutet, dass etwas Ihre Aufmerksamkeit braucht. Tippen Sie darauf, um mehr zu lesen.

## Ein Update funktioniert nicht

Öffnen Sie **Einstellungen** > **Firmware**. Die laufende Version ändert sich nur, wenn das Update erfolgreich war.

| Was die Seite sagt | Was Sie tun können |
|---|---|
| **Nach Updates kann nicht gesucht werden** | Prüfen Sie, ob Ihr Handy oder Computer Internet hat. Oder senden Sie die Update-Datei |
| **Die Wallbox erreicht GitHub nicht oder die Verbindung ist zu langsam** | Prüfen Sie, ob Ihr Router Internet hat und ob das WLAN die Wallbox gut erreicht. Oder senden Sie die Update-Datei |
| **Diese Version ist noch nicht bereit.** | Warten Sie zehn Minuten und prüfen Sie erneut |
| **Ein Ladevorgang läuft.** | Tippen Sie auf dem Bildschirm **Laden** auf **Pause** und versuchen Sie es erneut |
| **Es läuft kein Update. Versuchen Sie es erneut.** | Die Anfrage hat die Wallbox nicht erreicht. Versuchen Sie es erneut |
| **Update fehlgeschlagen** oder **Download fehlgeschlagen** | Versuchen Sie es später erneut oder senden Sie die Update-Datei |

[So aktualisieren Sie](user-guide.md#nova-aktualisieren) · [Eine Datei senden](installation.md#die-firmware-aktualisieren)

## Eine Sprache kommt nicht an

[So funktionieren die Sprachen](user-guide.md#sprache-wählen)

| Was Sie sehen | Was Sie tun können |
|---|---|
| Kein Sprachknopf oben | Die Knöpfe erscheinen nur, wenn die Wallbox in Ihrem WLAN zu Hause ist und ihr eigenes `nova-`-Netz aus ist. Haben Sie einmal auf **English** getippt, wählen Sie unter **Einstellungen** > **Sprache** |
| **Die Wallbox erreicht das Internet nicht.** | Prüfen Sie, ob Ihr Router Internet hat. Warten Sie direkt nach dem Start der Wallbox eine Minute. Ohne Internet bleibt sie auf Englisch |
| **Nach dem Ladevorgang erneut versuchen.** | MQTT ist eingeschaltet und das Auto lädt. Warten Sie das Ende des Ladevorgangs ab oder tippen Sie auf **Pause** und wählen Sie die Sprache dann erneut |
| **Erst eine Sprache entfernen.** | Eine WLAN-Platine mit 4 MB Speicher behält drei Sprachen. Entfernen Sie unter **Einstellungen** eine davon |
| **Zu viele Versuche. Später erneut versuchen.** | Warten Sie bis zu einer Stunde |
| **Die Wallbox ist beschäftigt. Versuchen Sie es erneut.** oder **Download fehlgeschlagen.** | Warten Sie einige Minuten und, falls gerade ein Update läuft, bis es beendet ist. Versuchen Sie es dann erneut |
| Nach einem Update sind manche Texte auf Englisch | Öffnen Sie die Seite, wenn keine Ladung läuft, und achten Sie darauf, dass die Wallbox Internet hat |

## Die Wallbox ist heiß

Oberhalb von etwa 65 °C im Inneren senkt die Wallbox den Strom selbst, bei Bedarf bis auf 6 A. Das Laden geht weiter, nur langsamer. Der normale Strom kommt zurück, sobald sie auf etwa 60 °C abgekühlt ist. Wird sie noch heißer, stoppt das Laden mit einer Störung.

- Bei praller Sonne oder in einem geschlossenen Kasten sorgen Sie für Schatten und Luft.
- Eine niedrigere [Ladegrenze](user-guide.md#ladegrenze-festlegen) verringert die Hitze ebenfalls.
- Tritt es bei kühlem Wetter auf, oder riechen Sie Verbranntes oder sehen Sie eine Verfärbung am Kabel oder am Stecker, schalten Sie den Sicherungsautomaten aus und rufen Sie eine Elektrofachkraft. Eine lose Ader wird heiß.

## Der Zustand der Wallbox

**Einstellungen** > **Status der Wallbox** zeigt unter **Zustand der Wallbox**, wie viele Störungen die Wallbox seit ihrer Herstellung gezählt hat und welche Sicherheitsprüfungen aktiv sind.

| Zähler | Was er zählt |
|---|---|
| **Erkannte Fehlerströme** | Strom ist an einer anderen Stelle als durch das Auto entwichen, und die Wallbox hat den Strom abgeschaltet |
| **Erdungsfehler** | Die Wallbox hat den Erdungsanschluss des Hauses nicht gefunden |
| **Fehler „Relais klebt“** | Der Schalter im Inneren der Wallbox hat sich nicht geöffnet, als er sollte |

Diese Zähler sinken nie von selbst und bleiben bei etwa 250 stehen. Eine alte Zahl ist für sich genommen kein Problem: Bei manchen Wallboxen fügt ein einfacher Stromausfall einen fehlenden Erdungsfehler hinzu. Achten Sie darauf, ob eine Zahl **steigt**. Wenn ja, rufen Sie eine Elektrofachkraft. Bei einem klebenden Relais schalten Sie vorher den Sicherungsautomaten aus.

**Eine Sicherheitsprüfung ist ausgeschaltet.** Eine Schutzfunktion der Wallbox wurde in ihren Einstellungen abgeschaltet. Fragen Sie Ihren Installateur, warum, und lassen Sie sie wieder einschalten ([was jede Prüfung macht](charger-settings.md#sicherheit)). Die Selbstprüfung des FI-Schutzschalters kann ohne Warnung ausgeschaltet sein: Sie ist nicht nötig, wenn der Stromkreis bereits einen eigenen FI-Schutzschalter hat.

**Nicht gemeldet** bedeutet, dass die Wallbox diese Prüfung nicht hat oder Nova es nicht erkennen kann.

## Ladegrenzen und Stromausfälle

**Um weiterzuladen**, warten Sie 30 Sekunden und tippen Sie dann auf **Ohne Grenze fortsetzen** oder drücken Sie kurz den Knopf der Wallbox. Sie können auch eine neue Grenze setzen. Das Laden wird dann fortgesetzt, außer Sie haben es pausiert.

Ausstecken oder **Ladegrenze** > **Diese Ladung** > **Grenze aufheben** hebt die Grenze auf. Das Aufheben einer erreichten Grenze kann das Laden wieder starten. **Fortsetzen**, **Boost** oder das Verlassen von **Aus** hebt ebenfalls eine erreichte Grenze auf.

Eine Pause, ein Moduswechsel oder eine Störung lässt eine aktive Grenze bestehen, bis sie erreicht ist.

**Nach einem Stromausfall oder Neustart**

- Die Grenze ist noch da. Eine erreichte Grenze wird sofort gespeichert, und die Ladung bleibt gestoppt.
- Eine noch nicht erreichte Grenze zählt möglicherweise bis zu 5 Minuten Ladezeit erneut: Das Auto bekommt dann etwas mehr.
- Eine Grenze, die in den letzten 30 Sekunden vor dem Ausfall gesetzt oder aufgehoben wurde, kann verloren gehen oder zurückkommen.
- Haben Sie während des Ausfalls das Auto gewechselt, kann die Wallbox das nicht immer erkennen.

**Wenn das nächste Auto nicht lädt.** Normalerweise genügt das Ausstecken. Nach einem Stromausfall oder Neustart hat die Wallbox das Ausstecken des Autos unter Umständen nicht bemerkt, zum Beispiel wenn in der Wallbox selbst ein Verzögerungstimer eingestellt ist. Tippen Sie auf **Ohne Grenze fortsetzen** oder auf **Fortsetzen**.

## Zeitplan nach einem Stromausfall

Das Laden kann das Ziel um bis zu fünf Minuten Ladezeit überschreiten. Haben Sie das Auto während des Ausfalls gewechselt und blieb das Laden angehalten, zählt Nova unter Umständen noch die Energie des vorherigen Autos. Prüfen Sie das Ziel, bevor Sie es erhöhen oder einen **Boost** starten.
