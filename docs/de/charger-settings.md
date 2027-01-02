[English](../en/charger-settings.md) · [Alle Anleitungen](README.md)

# Die Einstellungen des Controllers

Der **Controller** ist der Teil der Wallbox, der den Ladevorgang und die Sicherheitsprüfungen ausführt; Nova steuert ihn. Diese Anleitung erklärt seine Einstellungen. Sie richtet sich an den Installateur oder an alle, die das Installateur-Passwort kennen.

[Maximale Ströme](#die-drei-maximalen-ströme) · [Spannung](#spannungsebene) · [Kabel](#kabelerkennung) · [Sicherheit](#sicherheit) · [Kalibrierung](#kalibrierung-des-stroms) · [Neustart](#den-controller-neu-starten)

Jede Einstellung wird einzeln gespeichert, und die Seite zeigt danach den Wert, den die Wallbox zurückmeldet. Stecken Sie das Auto ab, bevor Sie eine Einstellung des Controllers ändern: Solange es eingesteckt ist, sind sie ausgegraut. **Auf dieser Wallbox nicht verfügbar** oder **Diese Wallbox kann diese Einstellung nicht ändern.**: Ihre Wallbox bietet sie nicht an.

## Die drei maximalen Ströme

Sie finden sie unter **Einstellungen** > **Elektroinstallation**: den ersten unter **Einstellungen von Nova**, die beiden anderen unter **Einstellungen des Controllers (EVSE-Modul)**. Beispiel: ein Stromkreis mit 20 A und eine Wallbox mit 32 A.

| Einstellung | Was sie schützt | Im Beispiel |
|---|---|---|
| **Maximaler Strom des Stromkreises** | die Leitungen und die Sicherung: Nova fordert nie mehr an. Diese ändern Sie, wenn sich der Stromkreis ändert | 20 |
| **Maximum des Controllers** | den Stromkreis jederzeit, auch wenn Nova die Wallbox nicht steuert, zum Beispiel kurz nach einem Neustart | 20 oder weniger |
| **Maximum der Hardware** | die Wallbox selbst | 32 |

- Der Schieberegler des Stromkreises endet beim Maximum der Hardware: Die Wallbox kann nicht mehr liefern. Der des Controllers endet beim niedrigeren der beiden Werte. Um ihn zu erhöhen, erhöhen Sie zuerst den des Stromkreises, wenn Leitungen und Sicherung das erlauben.
- Halten Sie das Maximum des Controllers nicht höher als das des Stromkreises. Liegt es darunter, begrenzt es das Laden zusätzlich. Liegt es darüber, warnt Sie die Seite.
- Das Maximum der Hardware ist die Angabe auf dem Typenschild der Wallbox, **nicht die des Stromkreises**. Es kann **nur einmal** gesetzt werden, und nur, wenn es noch nie gesetzt wurde: Andernfalls zeigt die Seite es an, ohne dass Sie es ändern können. **Speichern** funktioniert erst, wenn Sie den Schieberegler bewegt haben, auch wenn Sie zum selben Wert zurückkehren. Ein zu niedriger Wert lässt sich nie korrigieren.

## Spannungsebene

**120 V** oder **208–240 V** (der Fall in Europa). Um sie zu ändern, wählen Sie zuerst den Modus **Aus** auf dem Bildschirm **Laden**. Prüfen Sie dann das Maximum des Controllers, bevor Sie **Aus** verlassen.

## Kabelerkennung

Die Wallbox liest dann aus, wie viel Strom das Ladekabel führen kann.

- **Schalten Sie sie ein** bei einer Steckdose, die ein abnehmbares Kabel aufnimmt.
- **Lassen Sie sie aus**, wenn das Kabel fest an der Wallbox angebracht ist: Sie kann das Laden verweigern, mit der Störung **Kabelkennwert nicht gefunden**. Stecken Sie dann das Auto ab und schalten Sie sie aus.

Führt das Kabel weniger Strom als die anderen Grenzen, zeigt der Bildschirm **Laden** **Das Kabel begrenzt das Laden auf …**. Die niedrigste Grenze gilt immer ([die Meldungen](troubleshooting.md#warum-ist-das-laden-begrenzt-oder-pausiert)).

## Sicherheit

**Einstellungen** > **Sicherheit** verlangt immer das Passwort. Lassen Sie jede Prüfung eingeschaltet. **Eine Prüfung, die ständig fehlschlägt, ist ein Grund, eine Elektrofachkraft zu rufen, und kein Grund, sie auszuschalten.**

| Prüfung | Was sie tut | Ohne sie |
|---|---|---|
| **FI-Selbsttest** | prüft, ob der Fehlerstromschutz der Wallbox funktioniert | dieser Schutz wird nicht mehr geprüft |
| **Diodenprüfung** | stellt sicher, dass am Ende des Kabels ein echtes Fahrzeug hängt | die Wallbox prüft das nicht mehr |
| **Lüftungsprüfung** | verweigert das Laden eines Fahrzeugs, das einen belüfteten Raum verlangt | es wird trotzdem geladen |
| **Erdungsprüfung** | prüft die Erdverbindung | die Wallbox kann ohne Erde laden |
| **Prüfung auf klebendes Relais** | prüft, ob sich der interne Schalter der Wallbox öffnet | der Stecker kann ohne Fahrzeug unter Spannung bleiben, und niemand wird gewarnt |
| **Temperaturprüfung** | senkt oder stoppt das Laden, wenn die Wallbox zu heiß wird | das geschieht nicht mehr |
| **Überstromprüfung** | stoppt ein Fahrzeug, das mehr als erlaubt zieht | es wird nicht mehr gestoppt |
| **Startsperre** | nach einem Neustart wartet die Wallbox auf Nova, bevor sie lädt | die Wallbox kann von selbst einen Ladevorgang starten, auch im Modus **Aus** oder bei einer Pause, mit ihrem eigenen Maximum, bis Nova übernimmt |

Um eine Prüfung auszuschalten, lesen Sie den angezeigten Satz und drücken Sie dann **Ausschalten**. Die Wallbox zeigt danach die Warnung **Eine Schutzfunktion ist deaktiviert**, außer beim FI-Selbsttest. Um die **Startsperre** auszuschalten, verlangt die Seite unter Umständen zuerst den Modus **Aus**.

- **FI-Selbsttest**: Schalten Sie ihn nur aus, wenn der Stromkreis einen eigenen FI-Schutz hat. Starten Sie dann [den Controller neu](#den-controller-neu-starten), bevor das nächste Laden beginnt.
- **Relais klebt**: Klebt das Relais, kann der Stecker jetzt unter Spannung stehen. Schalten Sie den Stromkreis am Sicherungsautomaten ab und lassen Sie das Relais prüfen.
- **Temperatur und Überstrom**: Bei manchen Controllern ist dies eine einzige Einstellung. Schalten Sie eine davon aus oder ein, wirkt das auch auf die andere, und die Seite zeigt beide. Kommt die Überstromprüfung nicht wieder ein, schalten Sie zuerst die Temperaturprüfung ein.
- Meldet die Wallbox nach dem Ausschalten einer Prüfung weiter eine Störung, verlangt die Seite einen Neustart des Controllers.

**Störungszähler**: Eine Zahl, die steigt, bedeutet ein Problem: Rufen Sie eine Elektrofachkraft ([was sie zählen](troubleshooting.md#der-zustand-der-wallbox)). **Auf null setzen** löscht auch die eigene Energiesumme des Controllers; die von Nova bleibt erhalten.

## Kalibrierung des Stroms

Unter **Einstellungen** > **Energiezähler**. Die gezählte Energie, das Lastmanagement und die Überstromprüfung beruhen auf dieser Messung: Ändern Sie sie nur, wenn eine Zangenmessung einen Unterschied zeigt.

- **Skalierungsfaktor**: Je höher er ist, desto größer ist der gemessene Strom.
- **Versatz (mA)**: eine feste Korrektur in Milliampere, die vom gemessenen Strom abgezogen wird. Meist lassen Sie den angezeigten Wert unverändert.

Eine Zangenmessung misst einen einzelnen Draht, im Verteilerkasten oder im Gehäuse: Überlassen Sie das einer Elektrofachkraft.

1. **Schreiben Sie beide angezeigten Werte auf**, zum Beispiel 220 und 0.
2. Starten Sie einen Ladevorgang. Vergleichen Sie die Anzeige **Gemessener Strom** (Bildschirm **Laden**, **Details**) mit der Zangenmessung: zum Beispiel Nova 15 A, Zange 16 A.
3. Stecken Sie das Auto ab. Hier zeigt Nova zu wenig an: Erhöhen Sie den Faktor etwas, zum Beispiel auf 230. Zeigt Nova zu viel an, senken Sie ihn. Drücken Sie **Speichern**.
4. Stecken Sie wieder ein, vergleichen Sie erneut und passen Sie an, bis die beiden Werte nah beieinander liegen.

**Zum Zurückgehen** tragen Sie die aufgeschriebenen Werte ein und speichern Sie. Manche älteren Controller speichern einen negativen Versatz falsch: Der angezeigte Wert nach dem Speichern ist dann nicht der, den Sie eingegeben haben. Tragen Sie dann als Versatz 0 ein und speichern Sie.

## Displaytyp

Unter **Einstellungen** > **Licht und Display**, **Displaytyp**: Wählen Sie **Farbe** oder **Monochrom**, passend zum Display Ihrer Wallbox.

## Den Controller neu starten

Drücken Sie unter **Einstellungen** > **Firmware** die Schaltfläche **Controller neu starten** und dann **Neustart bestätigen**. Das kann bis zu 25 Sekunden dauern.

Das hilft nach einem fehlgeschlagenen FI-Selbsttest oder nachdem eine Prüfung ausgeschaltet wurde. Nova wird dabei nicht neu gestartet, keine Einstellung geändert und nichts repariert: Ist die Ursache noch da, kommt die Störung zurück. Eine pausierte Ladung bleibt pausiert.

| Meldung | Was zu tun ist |
|---|---|
| **Pausieren Sie zuerst die Ladung.** | Drücken Sie auf dem Bildschirm Laden **Pause** |
| **Trennen Sie zuerst das Fahrzeug.** | Stecken Sie es ab. Bei einer Störung durch ein klebendes Relais schalten Sie den Stromkreis am Sicherungsautomaten ab, bevor Sie den Stecker anfassen |
| **Warten Sie eine Minute und versuchen Sie es dann erneut.** | Warten Sie |
| **Schalten Sie den Stromkreis am Sicherungsautomaten ab und lassen Sie das Relais prüfen.** | Tun Sie das, ohne es erneut zu versuchen |
| **Schalten Sie die Wallbox am Sicherungsautomaten aus und wieder ein.** | Tun Sie das. Dadurch wird eine Pause aufgehoben |
| **Die Antwort ging verloren.** | Der Neustart hat vielleicht stattgefunden. Sehen Sie auf dem Bildschirm Laden nach, bevor Sie es erneut versuchen |
| **Sie meldet eine Störung: …** | Der Controller wurde neu gestartet, aber eine Störung bleibt: siehe [Fehlerbehebung](troubleshooting.md#wenn-etwas-nicht-stimmt) |
