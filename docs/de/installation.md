[English](../en/installation.md) · [Alle Anleitungen](README.md)

# Die Wallbox einrichten und warten

[Vor der Installation](#vor-der-installation-von-nova) · [Erste Einrichtung](#erste-einrichtung) · [Updates](#die-firmware-aktualisieren) · [Installateur-Passwort verloren](#sie-haben-das-installateur-passwort-verloren) · [Knopf der WLAN-Platine](#der-knopf-der-wlan-platine)

> Eine Elektrofachkraft führt die elektrische Installation aus. Der in Nova eingestellte **maximale Strom** muss zum Stromkreis passen: Ein zu hoher Wert kann die Leitungen überhitzen.

## Vor der Installation von Nova

Hat Ihre Wallbox noch die originale Firmware? Folgen Sie [Zu Nova wechseln](switch-to-nova.md).

Eine neue Platine oder eine Wallbox, die nicht mehr antwortet? Folgen Sie [Nova per USB installieren](install-usb.md): Eine Seite der Nova-Website installiert es aus Ihrem Browser, ohne dass Sie eine Datei herunterladen.

Ihre Wallbox enthält zwei Programme: Nova und das des **Controllers**, der Platine, die die elektrische Sicherheit übernimmt. Nova braucht einen Controller der **Version 8.2.3 oder neuer**. Ist Ihrer älter, lassen Sie ihn zuerst aktualisieren: Nova kann das nicht. Läuft Nova, steht die Version unter **Controller-Firmware** in **Einstellungen** > **Status der Wallbox**, mit einer Warnung, wenn sie zu alt ist.

Mit einer älteren Version kann das Laden blockiert bleiben. Oder es kann nach einem Stromausfall starten, bevor Nova Ihre Einstellungen anwendet: Badge, Zeitplan, Strombegrenzung.

Startet eine ältere Wallbox von selbst eine Ladung, weil auf ihrem eigenen Display eine Zeitschaltuhr eingestellt ist, schalten Sie diese aus. Nutzen Sie stattdessen den [Zeitplan](scheduled-charging.md) von Nova.

## Erste Einrichtung

Sie brauchen die eingeschaltete Wallbox, ein Telefon oder einen Computer und den Namen und das Passwort des WLANs zu Hause.

Eine neue Wallbox zeigt die Einrichtung auf Englisch. Die Schritte unten nennen die angezeigten Wörter mit ihrer Bedeutung in Klammern. Sobald die Wallbox im WLAN Ihres Hauses ist, bietet die erste Seite, die Sie dort öffnen, [Ihre Sprache](user-guide.md#sprache-wählen) an.

1. Wählen Sie in der WLAN-Liste Ihres Telefons das Netz `nova-`, gefolgt von sechs Zeichen, zum Beispiel `nova-a1b2c3`. Sein Passwort ist `openevse`. Das ist das eigene WLAN der Wallbox, der **access point** (Zugangspunkt).
2. Oft öffnet sich eine Seite von selbst. Drücken Sie **Open in browser** (im Browser öffnen) oder **Continue here** (hier weitermachen). Öffnet sich nichts, tippen Sie `http://192.168.4.1` in Ihren Browser ein.
3. Drücken Sie **Start setup** (Einrichtung starten).
4. **Create the installer password** (Installateur-Passwort festlegen): 6 bis 32 Zeichen, ohne Akzente. Notieren Sie es: [Ein verlorenes Passwort lässt sich nur schwer wiederherstellen](#sie-haben-das-installateur-passwort-verloren).
5. **Access-point password** (Passwort des Access Points): Um `openevse` zu ersetzen, tippen Sie ein eigenes Passwort mit mindestens 8 Zeichen ein und drücken Sie **Confirm password change** (Passwortänderung bestätigen). Oder drücken Sie **Skip this step** (diesen Schritt überspringen).
6. **Installer maximum** (Installateur-Maximum): Stellen Sie **Maximum current of the circuit** (Maximaler Strom des Stromkreises) ein, zum Beispiel 16 A. Wählen Sie unter **Phase count** (Anzahl der Phasen) **Single-phase** (einphasig) oder **Three-phase** (dreiphasig). Bei Unsicherheit fragen Sie die Elektrofachkraft. Setzen Sie den Haken bei **I confirm commissioning.** (Ich bestätige die Inbetriebnahme.) und drücken Sie **Save** (Speichern).

   Ist ein Auto eingesteckt, kann das Laden etwa 60 Sekunden später beginnen.

7. **Connect to Wi-Fi** (Mit Wi-Fi verbinden): Drücken Sie **Scan** (Netzwerke suchen), wählen Sie das Netz zu Hause, tippen Sie dessen Passwort ein und drücken Sie **Connect** (Verbinden). Um die Wallbox ohne WLAN zu Hause zu nutzen, drücken Sie **Skip this step** (diesen Schritt überspringen): Dann erreichen Sie sie nur über ihr eigenes WLAN.
8. Notieren Sie die zwei angezeigten Adressen. Drücken Sie dann **Finish: switch off the setup network and open Nova on my network** (Fertig: Einrichtungsnetz abschalten und Nova in meinem Netz öffnen).
9. Kommt die Seite nicht von selbst zurück, verbinden Sie Ihr Telefon mit dem WLAN zu Hause und öffnen Sie eine der beiden Adressen.

![Der Einrichtungsschritt, in dem Sie den maximalen Strom einstellen und die Anzahl der Phasen wählen](../images/en/setup.png)

## Das Installateur-Passwort

Es schützt die Einstellungen. Tippen Sie es ein und drücken Sie **Entsperren**. Nach dem Neuladen der Seite bleiben Sie entsperrt; ein neuer Tab fragt erneut nach dem Passwort. Die Seiten sperren sich nach 10 Minuten ohne Benutzung von selbst und in jedem Fall nach einer Stunde. Wenn Sie fertig sind, tippen Sie auf das Schloss oben auf der Seite (**Sperren**), besonders auf einem geteilten Gerät. Nach 5 falschen Passwörtern müssen Sie warten, jedes Mal länger.

## Wählen Sie, welche Seiten nach dem Passwort fragen

Anfangs fragt jede Einstellungsseite nach dem Passwort, außer **Zeitplan**. Um das zu ändern, öffnen Sie **Einstellungen** > **Zugang**, entfernen Sie den Haken bei der Seite unter **Geschützte Seiten**, tippen Sie das Installateur-Passwort ein und drücken Sie **Speichern**. **Zugang**, **Elektroinstallation** und **Sicherheit** fragen immer.

Lassen Sie zum Beispiel **Solar** offen, damit alle zu Hause das Solarladen ein- und ausschalten und seine Einstellungen ändern können, ohne Passwort. Den Modus **Solar** auf dem Bildschirm **Laden** zu wählen, braucht nie ein Passwort.

**Jede Person kann eine offene Seite nutzen**: jedes Gerät im WLAN zu Hause oder im eigenen WLAN der Wallbox, und jede Person im Internet, wenn Sie Nova von dort erreichbar gemacht haben. Bevor Sie eine Seite öffnen:

- **Lastmanagement**, **Solar**, **Messwerte**, **MQTT**: Falsche Werte können verhindern, dass das Lastmanagement Ihre Hauptsicherung schützt.
- **Energiezähler**: Jede Person kann die Summe dauerhaft auf null setzen oder die [Stromkalibrierung](charger-settings.md#kalibrierung-des-stroms) ändern. Falsche Werte können verhindern, dass das Lastmanagement und die Überstromprüfung schützen.
- **Netzwerk**: Jemand kann die Wallbox mit einem anderen Netz verbinden. Ein Rechner dort, der die Adresse Ihres MQTT-Brokers hat, erhält dann dessen Passwort.
- **Firmware**: Jede Person kann [den Controller neu starten](charger-settings.md#den-controller-neu-starten), und jede Firmware kann installiert werden. Sie kann alles ändern, auch die elektrischen Grenzen und Sicherheitsprüfungen, Ihre WLAN- und MQTT-Passwörter lesen, und sie bleibt auch dann bestehen, wenn Sie die Seite wieder schützen.
- **Auch das eigene WLAN der Wallbox zählt.** Es startet von selbst, wenn das WLAN zu Hause ausfällt, und jede Person kann sein Werkspasswort finden, `openevse`. Ändern Sie es zuerst unter **Netzwerk**.

Ein Zurücksetzen auf die Werkseinstellungen über die Seite fragt immer nach dem Passwort.

Ein Zähler oder eine Hausautomatisierung, die Werte über HTTP sendet, braucht kein Passwort, aber ein [Token](home-meter.md#das-token), das unter **Einstellungen** > **Zugang** erstellt wird.

## Die Firmware aktualisieren

Die Firmware ist Nova selbst. Am einfachsten lassen Sie [die Wallbox sie herunterladen](user-guide.md#nova-aktualisieren) (**Online-Update**). Wollen Sie sie selbst senden (**Manuelles Update**), brauchen Sie die **Update-Datei** für die WLAN-Platine Ihrer Wallbox. Veröffentlichte Versionen finden Sie auf der [Releases-Seite](https://github.com/KipK/openevse-nova/releases) des Projekts: Nehmen Sie `nova-esp32-vX.Y.Z.bin`, wobei `vX.Y.Z` die Version ist. Es ist für jede Platine dieselbe Datei. Die Dateien mit `usb` im Namen gehören nicht auf diese Seite. **Installieren Sie nur Nova-Dateien aus einer Quelle, der Sie vertrauen.** Nova prüft die Datei, aber nicht die Signatur des Herausgebers. Andere Firmware kann Ihren maximalen Strom ignorieren.

1. Lädt das Auto, drücken Sie **Pause**.
2. Öffnen Sie **Einstellungen** > **Firmware**. Entsperren Sie die Seite, falls sie geschützt ist.
3. Wählen Sie unter **Manuelles Update** die Datei unter **Firmware-Abbild**.
4. Drücken Sie **Installation prüfen**. Geben Sie im sich öffnenden Fenster das Installateur-Passwort erneut ein, falls die Seite geschützt ist, und drücken Sie dann **Firmware installieren**.
5. Warten Sie, bis Nova neu startet. Unterbrechen Sie die Stromzufuhr nicht.

Ihre Einstellungen bleiben erhalten. Startet die neue Version nicht richtig, kehrt die Wallbox zur vorherigen zurück und zeigt **Update fehlgeschlagen. Vorherige Version läuft.**

Um die originale Firmware der Wallbox wiederherzustellen, lesen Sie [Zur originalen Firmware zurückkehren](switch-to-nova.md#zurück-zur-ursprünglichen-firmware).

## Einstellungen speichern und wiederherstellen

Unter **Einstellungen** > **Firmware**, **Einstellungsdatei**, können Sie Ihre Einstellungen in einer Datei auf Telefon oder Computer sichern, zum Beispiel bevor Sie die WLAN-Platine ersetzen.

**In der Datei**: der Zeitplan, das Lastmanagement, Solar, die Messwerte, das Fahrzeug, das Licht, der Text des Bildschirms, die Weckoptionen und Ihre Strombegrenzung. **Nicht enthalten**: die Passwörter, das Token, das Netzwerk, der MQTT-Broker, die Badges, die Seiten, die ohne Passwort offen sind, die Einstellungen des Controllers, die Energiesumme und der Verlauf. Bewahren Sie die Datei trotzdem für sich: Sie beschreibt Ihr Zuhause.

**Zum Speichern** drücken Sie **Einstellungen herunterladen**.

**Zum Wiederherstellen**:

1. Führen Sie auf einer neuen Platine zuerst [die erste Einrichtung](#erste-einrichtung) durch, mit demselben maximalen Strom, denselben Phasen und derselben Spannung. Haben Sie die Spannung geändert, starten Sie Nova neu. Nutzen Sie MQTT, richten Sie auch den Broker ein.
2. Wählen Sie auf dem Bildschirm **Laden** **Aus**.
3. Wählen Sie unter **Einstellungen** > **Firmware** die Datei. Noch wird nichts geändert: Die Seite listet auf, was sich ändern wird, zum Beispiel `power_limit_w: 9000 → 6000`. Unterscheidet sich nichts, sagt sie das, und es gibt keine Schaltfläche **Wiederherstellen**.
4. Lesen Sie die Liste, vor allem Lastmanagement und Messwerte, und drücken Sie dann **Wiederherstellen**. Bleiben Sie auf der Seite, bis sie meldet, dass die Einstellungen wiederhergestellt sind.
5. Sendet Ihr Zähler die Werte über HTTP, erstellen Sie unter **Einstellungen** > **Zugang** ein Token und geben Sie es dem Sender. Prüfen Sie unter **Einstellungen** > **Messwerte**: Die Werte müssen ankommen und stimmen. Nutzen Sie eine [empfangene Leistungsgrenze](home-meter.md#empfangene-leistungsgrenze), senden Sie sie erneut: Bis dahin gilt nur Ihre eigene Grenze. **Angewandte Leistungsgrenze** unter **Lastmanagement** zeigt sie an.
6. Wählen Sie den Modus auf dem Bildschirm **Laden** erneut.

**Bricht die Wiederherstellung auf halbem Weg ab**, nennt die Seite die Einstellung, bei der es geschah. Was vorher gesendet wurde, bleibt erhalten, der Rest bleibt wie er war. Prüfen Sie, dass die Wallbox noch auf **Aus** steht, korrigieren Sie, was die Meldung sagt, und wählen Sie dann die Datei erneut: Nur das Fehlende wird gesendet.

## Neu beginnen

Wenn Sie das Passwort kennen, löscht **Werkseinstellungen** auf der Seite **Firmware** unter **Neustart und Zurücksetzen** jede Einstellung, jedes Passwort, jedes Badge, die Energiesumme und den [Verlauf](user-guide.md#verlauf). Sie werden nach dem Passwort gefragt und müssen `factory-reset` eingeben. Die hinzugefügten Sprachen bleiben. Führen Sie danach [die erste Einrichtung](#erste-einrichtung) erneut durch. Zeigt der Bildschirm **Laden** dann eine Pause, tippen Sie auf **Fortsetzen**.

## Sie haben das Installateur-Passwort verloren

Es gibt keinen Weg, es von der Seite aus zu lesen oder zu ändern, und offene Seiten helfen nicht: **Zugang** fragt weiterhin nach dem Passwort. Sie müssen die Wallbox mit [dem Knopf ihrer WLAN-Platine](#der-knopf-der-wlan-platine) löschen und danach [die erste Einrichtung](#erste-einrichtung) erneut durchführen. Alle Einstellungen gehen verloren.

Derselbe Knopf hilft, wenn Nova meldet, dass die Installateur-Zugangsdaten nicht lesbar sind. Meldet Nova aber auch **Speicher nur lesbar**, öffnen Sie die Wallbox dafür nicht: Der Knopf kann dann nichts löschen. In diesem Fall, oder wenn der Knopf nicht funktioniert, muss die WLAN-Platine per USB an einen Computer angeschlossen, gelöscht und [Nova erneut installiert](install-usb.md) werden.

## Der Knopf der WLAN-Platine

Die WLAN-Platine hat einen eigenen kleinen Knopf, oft mit `BOOT` oder `GPIO0` beschriftet. Es ist nicht der Knopf an der Vorderseite der Wallbox.

> **Gefahr: Netzspannung.** Dieser Knopf liegt im Inneren der Wallbox, die geöffnet werden muss: Überlassen Sie das einer Elektrofachkraft. Er funktioniert nur, wenn die Wallbox eingeschaltet ist, spannungsführende Teile sind also erreichbar.

Das Farblicht der Platine blinkt, um Sie zu leiten. Schreibt [Nova auf den Bildschirm der Wallbox](user-guide.md#der-bildschirm-der-wallbox), sagt Nova Ihnen zusätzlich, was zu tun ist.

### Das eigene WLAN der Wallbox einschalten

Zum Beispiel haben Sie den Router gewechselt, und die Wallbox ist nicht mehr in Ihrem Netz.

1. Halten Sie den Knopf etwa 3 Sekunden lang gedrückt: Das Licht blinkt **einmal** alle 2 Sekunden.
2. Lassen Sie ihn los. Das Netz `nova-` erscheint innerhalb weniger Sekunden und bleibt 5 Minuten. Das WLAN zu Hause kann kurz abbrechen.
3. Verbinden Sie sich damit, öffnen Sie `http://192.168.4.1` und dann **Einstellungen** > **Netzwerk**.

Nichts wird gelöscht, und die Passwörter bleiben gleich. Während dieser 5 Minuten kann jede Person in der Nähe, die das Passwort dieses WLANs kennt, die [offenen Seiten](#wählen-sie-welche-seiten-nach-dem-passwort-fragen) nutzen.

### Alles löschen

Dies löscht jede Einstellung, jedes Passwort, jedes Badge, die Energiesumme und den Verlauf, endgültig. Dafür braucht die Wallbox ihr Passwort nicht. Das geht auch bei einer ausgebauten Platine, die ohne den Controller mit Strom versorgt wird.

1. Stecken Sie das Auto ab.
2. Halten Sie den Knopf etwa 12 Sekunden lang gedrückt, bis das Licht alle 2 Sekunden **zweimal** blinkt, und lassen Sie ihn los. Noch wird nichts gelöscht.
3. Das Licht blinkt **dreimal**. Halten Sie den Knopf innerhalb von 10 Sekunden erneut 3 Sekunden lang gedrückt, dann lassen Sie ihn los. Zum Abbrechen tun Sie nichts.
4. Berühren Sie den Knopf nicht mehr, bis die Wallbox neu gestartet ist.
5. Führen Sie **sofort** [die erste Einrichtung](#erste-einrichtung) durch: Bis dahin hat das eigene WLAN der Wallbox das Werkspasswort `openevse`, und jede Person in der Nähe kann das Installateur-Passwort wählen.
6. Zeigt der Bildschirm **Laden** dann eine Pause, tippen Sie vor der ersten Ladung auf **Fortsetzen**.

Ist die Wallbox nach 2 Minuten nicht neu gestartet, schalten Sie sie am Sicherungsautomaten aus und wieder ein. Verlangt sie dann die erste Einrichtung, wurde sie gelöscht. Wenn nicht, hat sie abgelehnt: Ein Auto war eingesteckt, ein Fehler wurde angezeigt, ein Update lief, der Speicher war nur lesbar, oder der Controller hat nicht geantwortet. Dann kann sie auf **Aus** stehen: Wählen Sie den Modus erneut und beginnen Sie ohne Auto von vorn. Lehnt sie immer noch ab, bleibt nur die oben beschriebene USB-Methode.

## Wenn etwas nicht stimmt

| Was Sie sehen | Wahrscheinliche Ursache | Was zu tun ist |
|---|---|---|
| Das WLAN `nova-` ist wieder da | Die Wallbox erreicht das WLAN zu Hause seit über einer Minute nicht | Prüfen Sie den Router. Um das Netz zu wechseln, verbinden Sie sich mit `nova-`, öffnen Sie `http://192.168.4.1` und dann **Einstellungen** > **Netzwerk** |
| Die Wallbox ist nicht in Ihrem Netz, und `nova-` fehlt | Die Wallbox ist in einem anderen Netz oder nicht auffindbar | Schalten Sie das eigene WLAN mit [dem Knopf der WLAN-Platine](#das-eigene-wlan-der-wallbox-einschalten) ein |
| Nur ein Fehler mit `origin_rejected` | Sie nutzen einen Namen, den Nova nicht kennt | Öffnen Sie Nova über die IP-Adresse, tragen Sie dann den Namen unter **Einstellungen** > **Netzwerk** > **Zusätzliche Hostnamen** ein und starten Sie neu |
| **Installateur-Einstellungen nicht lesbar** | Gespeicherte Einstellungen sind beschädigt | Stellen Sie den maximalen Strom des Stromkreises erneut ein |

Für alltägliche Probleme siehe die [Fehlerbehebung](troubleshooting.md).

## Einstellungen

![Der Bildschirm Einstellungen](../images/en/settings.png)

| Auf dem Bildschirm Einstellungen | Was Sie dort finden | Fragt nach dem Passwort |
|---|---|---|
| **Status der Wallbox** | Gesamtenergie, Temperatur, [Zustand der Wallbox](troubleshooting.md#der-zustand-der-wallbox), Netzwerk, Versionen, Warnungen | nein |
| **Optionen** (auf dem Bildschirm selbst) | **Sprache** ([eine hinzufügen oder entfernen](user-guide.md#sprache-wählen)) und **Design**: **Automatisch**, **Hell** oder **Dunkel** | nein |
| **Laden** > **Zeitplan** | [zu den gewählten Stunden laden](scheduled-charging.md) | anfangs nein |
| **Laden** > **Solar** | [mit Ihrem Solar-Überschuss laden](solar-charging.md) | anfangs ja |
| **Laden** > **Lastmanagement** | [Ihre Hauptsicherung schützen](load-shedding.md) | anfangs ja |
| **Laden** > **Fahrzeug** | [Akkustand und Reichweite Ihres Autos](vehicle.md) | anfangs ja |
| **Verbindungen** > **Netzwerk** | WLAN zu Hause, Passwort des Access Points, Name der Wallbox (**Hostname**), **Zeitserver**; **Zusätzliche Hostnamen** | anfangs ja; für die zusätzlichen Namen immer |
| **Verbindungen** > **MQTT** und **Messwerte** | [der Zähler Ihres Hauses](home-meter.md) | anfangs ja |
| **Wallbox** > **Elektroinstallation** | [die drei maximalen Ströme, Spannungsebene, Kabelerkennung](charger-settings.md), **Anzahl der Phasen**, **Spannung pro Phase** (230 V in Europa, 240 V in den USA) | immer |
| **Wallbox** > **Sicherheit** | [die Sicherheitsprüfungen der Wallbox und Störungszähler](charger-settings.md#sicherheit) | immer |
| **Wallbox** > **Energiezähler** | Gesamtenergie; **Gesamtwert des Controllers importieren** übernimmt, was die Wallbox vorher gezählt hat; **Zähler zurücksetzen** setzt ihn dauerhaft auf null; [Stromkalibrierung](charger-settings.md#kalibrierung-des-stroms) | anfangs ja |
| **Wallbox** > **Licht und Display** | [Helligkeit der Leuchte der Wallbox](user-guide.md#das-licht-der-wallbox) und im Ruhezustand, [Text des Bildschirms](user-guide.md#der-bildschirm-der-wallbox) und [dessen Typ](charger-settings.md#displaytyp) | anfangs ja |
| **Wallbox** > **Firmware** | Versionen, [Update](#die-firmware-aktualisieren), [Controller neu starten](charger-settings.md#den-controller-neu-starten), **Nova neu starten**, **Werkseinstellungen**, [Einstellungsdatei](#einstellungen-speichern-und-wiederherstellen) (fragt immer nach dem Passwort) | anfangs ja |
| **Wallbox** > **Zugang** | Installateur-Passwort, [welche Seiten danach fragen](#wählen-sie-welche-seiten-nach-dem-passwort-fragen) | immer |

Die Spannung, die Namen und der Zeitserver gelten nach einem Neustart: **Nova neu starten** steht auf derselben Seite.

**Entwickler** brauchen Sie nicht, um die Wallbox zu nutzen. Das Passwort ist das [Installateur-Passwort](#das-installateur-passwort).
