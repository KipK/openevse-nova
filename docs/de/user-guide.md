[English](../en/user-guide.md) · [Alle Anleitungen](README.md)

# Ihr Auto laden

## Die Wallbox wiederfinden

1. Verbinden Sie Ihr Handy oder Ihren Computer mit Ihrem WLAN zu Hause.
2. Öffnen Sie in Ihrem Browser die Adresse, die bei der [Ersten Einrichtung](installation.md) angezeigt wurde, zum Beispiel `http://nova-a1b2c3.local`.
3. Setzen Sie ein Lesezeichen für die Seite oder [installieren Sie Nova auf Ihrem Handy](https-access.md).

Funktioniert der Name `.local` nicht, finden Sie die IP-Adresse der Wallbox in der Geräteliste Ihres Routers. Öffnen Sie diese Adresse, zum Beispiel `http://192.168.1.50`.

## Ihr Auto laden

Stecken Sie das Auto ein und wählen Sie auf dem Bildschirm **Laden** den Modus **Normal**. Das Laden startet automatisch, sobald die Bedingungen es erlauben, außer Sie haben sich dafür entschieden, [jede Ladung selbst zu starten](#jede-ladung-selbst-starten). Haben Sie das Laden vorher pausiert, tippen Sie auf **Fortsetzen**.

Suchen Sie nach **Lädt gerade**. Verlangt der Bildschirm ein Badge, lesen Sie [Mit Badge laden](badges.md). Wartet das Auto oder lädt es langsam, öffnen Sie **Details** oder sehen Sie in der [Fehlersuche](troubleshooting.md) nach.

## Lademodi

| Ich möchte… | Modus |
|---|---|
| So schnell wie möglich laden | **Normal** |
| Überschüssigen Solarstrom nutzen | [**Solar**](solar-charging.md) |
| Zu bestimmten Zeiten laden | [**Zeitplan**](scheduled-charging.md) |
| Das Laden auch nach einem Stromausfall ausgeschaltet lassen | **Aus** |

**Solar** und **Zeitplan** erscheinen, sobald Sie sie aktiviert haben. Müssen Sie früher los? Nutzen Sie in beiden Modi [**Boost**](scheduled-charging.md#ich-brauche-das-auto-jetzt). Um **Aus** zu verlassen, wählen Sie **Normal**.

## Pausieren und fortsetzen

Tippen Sie auf **Pause** und, wenn Sie bereit sind, auf **Fortsetzen**. Ein kurzer Druck auf den Knopf der Wallbox wirkt genauso, außer der Modus ist **Aus**. Ein Wechsel zu **Solar** oder **Zeitplan** beendet die Pause ebenfalls.

Die Wallbox wartet nach einer Pause mindestens 30 Sekunden. Tippen Sie während des Countdowns „Weiter in“ auf **Pause beibehalten**, damit das Laden nicht wieder startet.

**Ein Neustart oder Stromausfall hebt eine Pause auf.** Das Auto kann dann von selbst wieder laden oder auf **Fortsetzen** warten. Wählen Sie **Aus**, damit es gestoppt bleibt.

## Jede Ladung selbst starten

Möchten Sie, dass das Auto wartet, bis Sie es sagen? Öffnen Sie **Einstellungen** > **Fahrzeug** (Installateur-Passwort), aktivieren Sie **Manueller Start** und tippen Sie darunter auf **Speichern**. Anfangs ist das ausgeschaltet.

Beispiel: Sie stecken um 18 Uhr ein. Der Bildschirm zeigt **Drücken Sie Start, um zu laden.** Sie tippen auf **Start**, und das Auto lädt, bis Sie es ausstecken. Beim nächsten Mal wartet es wieder.

- Sie können auch in [Home Assistant](home-assistant.md#befehle-annehmen) **Charge enabled** einschalten oder kurz den Knopf der Wallbox drücken, bei Wallboxen, bei denen er das Laden pausiert. Hört das Laden gleich wieder auf, nutzen Sie die Seite.
- Die Option gilt nur im Modus **Normal**. **Solar**, **Zeitplan** und **Boost** warten nicht auf **Start**. Ein Auto, das nur auf Sonne oder ein Zeitfenster wartet, wartet auf **Start**, wenn Sie danach **Normal** wählen.
- Ein **Start** genügt, bis Sie ausstecken. **Nach einem Stromausfall läuft eine schon gestartete Ladung von selbst weiter.** Ein Auto, das noch nicht gestartet wurde, wartet weiter.
- Hält das [Lastmanagement](load-shedding.md) die Ladung zurück, können Sie trotzdem auf **Start** tippen: Das Laden beginnt, sobald Platz ist.
- Erkennt die Wallbox das Auto nicht, zum Beispiel direkt nach einem Stromausfall, bleibt **Start** eine Minute lang wirksam. Fragt der Bildschirm erneut, tippen Sie noch einmal darauf.
- Das Einschalten der Option stoppt eine laufende Ladung nicht.
- Wo [ein Badge verlangt wird](badges.md), ist das Badge der Start.
- **Es hält andere nicht vom Laden ab**: Jeder in Ihrem WLAN kann auf **Start** tippen.

## Ladegrenze festlegen

Um das Laden zu bremsen, öffnen Sie **Ladegrenze** (am Computer rechts).

1. Wählen Sie **Dauerhaft** oder **Zeitweise**.
2. Stellen Sie den Strom zwischen 6 A und dem Installateur-Maximum ein.
3. Bei einer zeitweisen Grenze wählen Sie eine Dauer von 5 Minuten bis 24 Stunden.
4. Tippen Sie auf **Grenze übernehmen**.

Eine zeitweise Grenze braucht die [Uhr der Wallbox](scheduled-charging.md#uhrzeit-und-zeitzone). Ist die Zeit abgelaufen oder tippen Sie auf **Grenze aufheben**, gilt wieder die dauerhafte Grenze.

## Diese Ladung nach Zeit oder Energie beenden

Um zum Beispiel einmalig 10 kWh oder zwei Stunden zu laden, gehen Sie so vor.

1. Öffnen Sie **Ladegrenze** > **Diese Ladung**.
2. Wählen Sie **Energie** (1 bis 200 kWh) oder **Dauer** (5 Minuten bis 24 Stunden).
3. Stellen Sie den Wert ein und tippen Sie auf **Grenze übernehmen**.

Die Zählung beginnt jetzt, oder beim nächsten Einstecken, wenn das Auto gerade ausgesteckt ist. Pausen zählen nicht. Das Auto kann früher aufhören.

Sobald Sie die Grenze erreicht haben, warten Sie 30 Sekunden, bevor Sie auf **Ohne Grenze fortsetzen** tippen. Ausstecken hebt die Grenze normalerweise auf. [Was passiert nach einem Stromausfall?](troubleshooting.md#ladegrenzen-und-stromausfälle)

Erhält Nova die Werte Ihres Autos, können Sie auch **Akku** oder **Reichweite** wählen, zum Beispiel um bei 80 % zu stoppen: siehe [Der Akku Ihres Autos](vehicle.md).

Jeder in Ihrem WLAN kann das Laden starten oder stoppen und diese Grenze ändern, außer wenn [ein Badge zum Starten verlangt wird](badges.md). Verlassen Sie sich niemals darauf, wenn es um die elektrische Sicherheit geht.

## Der Bildschirm Laden

![Der Bildschirm Laden: Leistung auf einem grünen Block, der mit dem Akku des Autos gefüllt ist, erlaubtes Maximum, Akku, Energie, Zeit, Modus und die Schaltfläche Pause](../images/en/charging.png)

Oben auf dem Bildschirm steht, was passiert, zum Beispiel **Kein Fahrzeug angeschlossen**, **Fahrzeug angeschlossen**, **Lädt gerade** oder **Ladung pausiert**. In den anderen Fällen informiert ein Hinweis, **Eingesteckt** oder **Ausgesteckt**, über das Auto.

Während einer Ladung füllt sich dieser Block wie eine Anzeige: mit dem Akku Ihres Autos oder mit dem Anteil, den eine Ladegrenze schon genutzt hat. Die gestrichelte Linie markiert den Akkustand, bei dem das Laden endet. Ohne beides ist der Block einfarbig.

| Auf dem Bildschirm | Was es bedeutet |
|---|---|
| **kW** und **A** | wie schnell das Auto lädt und welchen Strom es aufnimmt |
| **Erlaubtes Maximum** | der höchste Strom, den das Auto im Moment aufnehmen darf |
| **Gewählte Grenze** | die Grenze, die Sie gewählt haben |
| **Akku** oder **Reichweite** | der Wert Ihres Autos, falls [Nova ihn erhält](vehicle.md) |
| **Ladeenergie** | Energie seit dem Einstecken des Autos |
| **Ladedauer** | Ladezeit seit dem Einstecken des Autos |

**Details** zeigt jede Grenze und was das Laden blockiert. Ein ausgegrauter Wert ist alt. Der Controller meldet den Nennstrom eines abnehmbaren Kabels nur, wenn er niedriger ist als das eigene Maximum des Controllers. Sonst zeigt Nova zum Beispiel **32 A oder mehr**.

## Das Licht der Wallbox

Manche Wallboxen haben auf ihrer WLAN-Platine ein farbiges Licht, andere haben keines. Die Farbe zeigt, was die Wallbox gerade tut.

| Farbe | Bedeutung |
|---|---|
| **Grün** | kein Auto eingesteckt |
| **Gelb** | Auto eingesteckt, lädt nicht |
| **Türkis** (blaugrün) | lädt |
| **Violett** | pausiert, auf **Aus** oder wartet auf Ihr Einverständnis: Badge, **Start**, Zeitplan. Mit oder ohne Auto |
| **Rot** | Störung: siehe [Fehlersuche](troubleshooting.md#wenn-etwas-nicht-stimmt) |
| **Weiß** | Zustand noch nicht bekannt, zum Beispiel direkt nach dem Start, oder Verbindung im Inneren der Wallbox verloren |

- **Dauerhaft leuchtend**: Die Wallbox ist in Ihrem WLAN zu Hause.
- **Langsam blinkend**: Das eigene WLAN der Wallbox ist eingeschaltet, zum Beispiel bei der Einrichtung.
- **Schnell blinkend**: Die Wallbox verbindet sich gerade mit Ihrem WLAN zu Hause.
- **Ein, zwei oder drei Blitze** alle 2 Sekunden: Jemand benutzt [den Knopf der WLAN-Platine](installation.md#der-knopf-der-wlan-platine).
- Eine Störung leuchtet immer dauerhaft rot.

Beim Einschalten zeigt das Licht nacheinander Rot, Grün und Blau. Das ist ein Test.

Ändert sich nichts, ruht das Licht: Nach 1 Minute wird es dunkler, außer Sie haben es anders eingestellt. Eine Änderung, eine Warnung, eine Störung oder ein Auto, das ein- oder ausgesteckt wird, holt es zurück. Bei einer Störung bleibt Rot an. Ein kurzer Druck auf den Knopf der Wallbox kann das Licht ebenfalls wecken, **er pausiert oder setzt das Laden aber auch fort** (außer im Modus **Aus**).

Um Helligkeit und Zeit bis zum Ruhezustand zu ändern, öffnen Sie **Einstellungen** > **Licht und Display**. Dafür wird das [Installateur-Passwort](installation.md#das-installateur-passwort) verlangt, außer die Seite ist ohne Passwort offen.

**Das Licht ist kein Sicherheitssignal.** Seine Farbe sagt Ihnen nie, dass ein Kabel oder ein Stecker gefahrlos berührt werden kann.

## Der Bildschirm der Wallbox

Hat Ihre Wallbox einen zweizeiligen Bildschirm, kann Nova darauf schreiben, auf Englisch, Französisch, Spanisch, Deutsch, Tschechisch, Niederländisch, Italienisch, Portugiesisch oder Ungarisch, ohne Akzente. Es wird nichts heruntergeladen. Der Bildschirm kann kein Chinesisch, Japanisch oder Koreanisch anzeigen. Um auf den Bildschirm zu schreiben, braucht Nova einen Controller ab Version 8.2.3: siehe **Controller-Firmware** unter **Einstellungen** > **Status der Wallbox**.

Öffnen Sie **Einstellungen** > **Licht und Display**, wählen Sie unter **Bildschirmtext** eine Sprache, zum Beispiel **Englisch**, und tippen Sie darunter auf **Speichern**. Die Sprache Ihrer Seite steht ganz oben in der Liste, wenn der Bildschirm sie anzeigen kann. Diese Wahl gilt nur für den Bildschirm. Mit **Die Wallbox selbst** geben Sie ihr den Bildschirm zurück.

Die erste Zeile zeigt, was die Wallbox tut, und den Strom. Die zweite zeigt nacheinander die Energie dieser Ladung, den nächsten geplanten Start oder das nächste Ende und die Adresse der Nova-Seite. Zum Beispiel während einer Ladung:

    Charging  15.8 A
    Session 12.4 kWh

- Der Bildschirm übernimmt die Farbe des Lichts, ohne zu blinken. Nach der Zeit bis zum Ruhezustand wird er dunkel, bleibt aber während einer Ladung an. Um ihn immer eingeschaltet zu lassen, deaktivieren Sie **Bildschirm im Ruhezustand ausschalten**.
- **Eine Störung zeigt immer die Wallbox selbst an**, was Sie auch wählen.
- Hört Nova auf zu arbeiten oder verliert Nova den Kontakt zur Wallbox, können der letzte Text und die letzte Farbe auf dem Bildschirm stehen bleiben. Verlassen Sie sich dann nicht darauf. Das Ausschalten und Wiedereinschalten der Wallbox am Sicherungsautomaten löscht sie.

Mit dem eigenen Text der Wallbox erscheint eine Pause bei eingestecktem Auto weiß auf dem Bildschirm, während das Licht violett ist.

## Energie

Der Bildschirm Laden zeigt Energie und Ladedauer seit dem Einstecken des Autos. Die Werte bleiben nach dem Ausstecken stehen, bis das nächste Auto eingesteckt wird.

Die Summe seit dem Start des Zählers finden Sie unter **Einstellungen** > **Status der Wallbox** unter **Gesamtenergie**.

Die Energie ist eine Schätzung. Ihr Auto zeigt wegen der Ladeverluste eventuell etwas weniger an.

Um das Design zu ändern, öffnen Sie [Einstellungen](installation.md#einstellungen).

## Verlauf

Der Reiter **Verlauf** listet Ihre letzten 50 Ladungen auf, die neueste zuerst: wann Sie das Auto eingesteckt haben, die geladene Energie und die Ladedauer ohne Pausen. Eine Ladung erscheint, wenn Sie ausstecken. Zum Beispiel:

    5/4/27, 1:30 AM    12.4 kWh    2:05:10

Am 4. Mai 2027 um 1:30 Uhr nachts haben Sie eingesteckt. Das Auto hat in 2 Stunden und 5 Minuten Ladezeit 12,4 kWh geladen.

![Der Reiter Verlauf: eine Zeile pro Ladung, mit Datum, Energie und Zeit](../images/en/history.png)

- **Ladungen unter 0,1 kWh werden nicht gespeichert**, damit ein defekter Stecker, der ständig ein- und ausgesteckt wird, die Liste nicht füllt.
- **Datum unbekannt**: Nova hat die Uhrzeit vor dem Ende der Ladung nie erfahren, zum Beispiel weil Ihr Router nach einem Stromausfall aus war. Die Ladung, die während des Updates lief, das den Verlauf gebracht hat, hat ebenfalls kein Datum.
- **Nach einem Stromausfall** gehen höchstens die letzten 5 Minuten der Zählung verloren. Eine Ladung, die kurz vor dem Ausfall endete, fehlt in der Liste möglicherweise oder zeigt etwas weniger Energie.
- **Jeder in Ihrem Heimnetz kann die Liste lesen**, ohne Passwort.
- **Nur ein Zurücksetzen auf die Werkseinstellungen löscht sie.** Das Zurücksetzen des Energiezählers tut es nicht.

## Sprache wählen

Die Seite spricht Englisch. Sie können Französisch, Spanisch, Deutsch, Tschechisch, Niederländisch, Italienisch, Portugiesisch, Ungarisch, Chinesisch (vereinfacht), Japanisch oder Koreanisch hinzufügen.

**Oben auf der Seite.** Ist Ihr Handy auf einer dieser Sprachen eingestellt und hat die Wallbox sie noch nicht, erscheinen oben zwei Schaltflächen, zum Beispiel **Deutsch** und **English**. Tippen Sie auf **Deutsch**: Die Wallbox lädt Deutsch herunter, dann wechselt die Seite. Tippen Sie auf **English**, um auf Englisch zu bleiben. Dann erscheinen die Schaltflächen auf diesem Browser nicht wieder.

**Über die Einstellungen.** Öffnen Sie **Einstellungen** und wählen Sie unter **Sprache**. Um eine Sprache zu entfernen, tippen Sie gleich darunter auf **Entfernen** mit dem Namen der Sprache, zum Beispiel **Français entfernen**.

- Ein Download genügt für das ganze Haus. Jedes Handy und jeder Computer behält seine eigene Wahl.
- Hat die WLAN-Platine 4 MB Speicher, behält die Wallbox **drei** zusätzliche Sprachen. Für eine vierte entfernen Sie zuerst eine. Mit 16 MB behält sie **alle**.
- Ein Passwort ist nicht nötig: Jeder in Ihrem WLAN kann Sprachen hinzufügen oder entfernen.
- Die Wallbox braucht Internet und die Uhrzeit, die sie aus dem Internet bezieht. Ohne Internet bleibt sie vorerst auf Englisch.
- **Mit MQTT eingeschaltet**: Fügen Sie eine Sprache zwischen zwei Ladungen hinzu, nicht während einer Ladung. MQTT hält höchstens 30 Sekunden an und kommt dann von selbst zurück.
- Ihre Sprachen bleiben nach einem Update erhalten. Die erste Seite, die in einer Sprache geöffnet wird, aktualisiert sie, wenn keine Ladung läuft. Bis dahin sind neue Texte auf Englisch.

**War Ihre Seite auf Französisch und ist jetzt auf Englisch?** Eine frühere Entwicklungsversion hatte Französisch fest eingebaut. Tippen Sie einmal oben auf **Français**.

Die Hilfefenster mit „?“ und diese Anleitungen gibt es in all diesen Sprachen. Die Bilder zeigen die Seite auf Englisch. Problem? Siehe [Eine Sprache kommt nicht an](troubleshooting.md#eine-sprache-kommt-nicht-an).

## Nova aktualisieren

Ihre Wallbox kann eine veröffentlichte Version von Nova selbst herunterladen: Das ist das **Online-Update**. Wallbox und Ihr Handy oder Computer brauchen dafür beide Internet. (**Manuelles Update** direkt darunter auf der Seite ist dafür gedacht, [selbst eine Datei zu senden](installation.md#die-firmware-aktualisieren).)

1. Öffnen Sie **Einstellungen** > **Firmware** und entsperren Sie die Seite, wenn danach gefragt wird.
2. Behalten Sie unter **Online-Update** bei **Versionen** den angezeigten Kanal bei oder [wählen Sie einen anderen](#welcher-kanal).
3. Tippen Sie auf **Nach Updates suchen**. Die Seite zeigt **Version** mit einem Link **Neuerungen** oder sagt **Keine andere Version in diesem Kanal.**
4. Tippen Sie auf die Schaltfläche mit der Version, zum Beispiel **v1.2.0 installieren**. Ein Fenster bittet um Bestätigung, wieder mit dem Installateur-Passwort, außer die Seite ist ohne Passwort offen.

Der Download dauert einige Minuten. **Das Laden wartet während des Updates**, planen Sie das Update also für eine Zeit, in der das Auto warten kann. Lädt das Auto, tippen Sie zuerst auf **Pause**.

Sie können die Seite schließen: Die Wallbox macht von selbst weiter. Öffnen Sie die Seite erneut, um den Fortschritt zu sehen. Am Ende startet die Wallbox neu und zeigt die neue Version unter **Laufende Version**. Ihre Einstellungen bleiben erhalten. Startet die neue Version nicht richtig, kommt die vorherige zurück.

### Welcher Kanal?

| Kanal | Was Sie bekommen | Für wen |
|---|---|---|
| **Stabile Version** | Die fertigen Versionen, zum Beispiel `v1.2.0` | Alle. **Im Zweifel wählen Sie diese** |
| **Betaversion** | Die nächste Version, bevor sie fertig ist, zum Beispiel `v1.3.0-beta.2` | Sie wollen sie früh ausprobieren und Probleme melden |
| **Entwicklungsversion** | Die neuesten Änderungen, benannt nach 7 Zeichen, zum Beispiel `1a2b3c4`. Sie kann sich täglich ändern | Sie helfen zum Beispiel beim Test einer Korrektur |

Betaversion und Entwicklungsversion sind **Testversionen**, die kaum oder nie auf einer echten Wallbox ausprobiert wurden: Die Seite sagt das. Eine Entwicklungsversion hat vielleicht nicht einmal alle automatischen Tests bestanden. Ein Kanal kann noch leer sein: Dann sagt die Seite **Keine andere Version in diesem Kanal.**

Die Seite merkt sich Ihre Wahl nicht: Sie startet mit dem Kanal der laufenden Version. Nach der Installation einer stabilen Version steht sie wieder auf **Stabile Version**. Wählen Sie für die nächste Betaversion also erneut **Betaversion**.

### Vor der Installation einer älteren Version

Die Seite sagt **Diese Version ist möglicherweise älter**, wenn sie nicht erkennen kann, dass die Version neuer ist. Bei einer Entwicklungsversion ist das immer der Fall.

1. **Laden Sie zuerst die Einstellungen herunter**: **Einstellungen** > **Firmware**, **Einstellungsdatei**, [Einstellungen herunterladen](installation.md#einstellungen-speichern-und-wiederherstellen). Eine ältere Version nimmt diese Datei vielleicht nicht an: Sicher nutzen können Sie sie erst wieder, wenn Sie auf der neueren Version sind.
2. Nach der Installation **prüfen Sie Ihre Grenzen und Schutzfunktionen**. Eine ältere Version ignoriert ohne Hinweis die Einstellungen, die sie nicht kennt.
3. **Bleibt Nova auf Aus oder lehnt Nova Ihr Passwort ab**, schalten Sie die Wallbox am Sicherungsautomaten aus und wieder ein: Die neuere Version kommt zurück. Sie startet mit ihrem eigenen Modus, zum Beispiel **Normal**, und kann mit dem Laden beginnen. Damit das Laden gestoppt bleibt, tippen Sie vor dem Ausschalten der Wallbox erneut auf **Aus**, oder Sie stecken das Auto aus. Kommt die neuere Version nicht zurück, installieren Sie sie über diese Seite neu. Verwenden Sie dafür niemals den [Reset-Knopf der WLAN-Platine](installation.md#der-knopf-der-wlan-platine): Er löscht Ihre Einstellungen.

**Keine Internetverbindung oder eine langsame Verbindung?** Nutzen Sie **Manuelles Update**: Sie können die Update-Datei trotzdem von Ihrem Handy oder Computer [senden](installation.md#die-firmware-aktualisieren). Veröffentlichte Versionen finden Sie auf der [Releases-Seite](https://github.com/KipK/openevse-nova/releases) des Projekts. Laden Sie die Datei zum Beispiel zu Hause herunter und senden Sie sie dann über das eigene WLAN der Wallbox.

## Wenn etwas nicht stimmt

[Ihre Meldung finden und wissen, was als Nächstes zu tun ist](troubleshooting.md).
