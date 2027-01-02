[English](../en/install-usb.md) · [Alle Anleitungen](README.md)

# Nova per USB installieren

Für eine neue Platine oder eine Wallbox, die nicht mehr antwortet. Zeigt Ihre Wallbox ihre Webseite, brauchen Sie kein USB: [aktualisieren Sie sie über die Seite](user-guide.md#nova-aktualisieren), oder [wechseln Sie von der originalen Firmware](switch-to-nova.md#nova-installieren).

> **Gefahr: Netzspannung.** Die WLAN-Platine sitzt im Inneren der Wallbox. Eine Elektrofachkraft muss den Sicherungsautomaten ausschalten und dann die Platine herausnehmen, **bevor** sie an einen Computer angeschlossen wird.

Diese Seite gilt für die Platine **OpenEVSE WiFi V1**: kein Farbbildschirm und keine Netzwerkbuchse. Nova funktioniert auf den anderen nicht.

## Zwei Arten der Installation

| | Neue Installation | Aktualisierung |
|---|---|---|
| Für | Eine neue Platine, eine andere Firmware, eine Platine, die nicht startet | Eine Platine, auf der Nova schon läuft |
| Ihre Einstellungen | **Alle gelöscht**, WLAN eingeschlossen | Bleiben erhalten |
| Zu nehmende Datei | Endet mit `usb-4mb.bin` oder `usb-16mb.bin` | Die ohne `usb` im Namen |

Wenn Sie nicht sicher sind, versuchen Sie zuerst die Aktualisierung: Sie löscht keine Einstellungen. Startet Nova danach immer noch nicht, machen Sie eine neue Installation.

## Die Platine anschließen

Sie brauchen einen Computer und einen USB-zu-Seriell-Adapter. **Stellen Sie den Adapter auf 3,3 V.** Der Versorgungspin der Platine akzeptiert auch 5 V, falls Ihr Adapter nur das liefert.

1. Verbinden Sie den Adapter mit der Platine: TX mit RX, RX mit TX, Masse (GND) mit Masse und die Stromversorgung.
2. Setzen Sie die Platine in den Installationsmodus: **Halten Sie die Taste `GPIO0` gedrückt**, drücken und lösen Sie `RESET`, dann lassen Sie `GPIO0` los.

Bekommt der Computer keine Antwort, wiederholen Sie Schritt 2. Eventuell ist das vor jedem Befehl nötig.

## Mit dem Browser

Der einfachste Weg, ohne etwas zu installieren: Öffnen Sie die **[Nova-Installationsseite](https://kipk.github.io/openevse-nova/install/)** in Chrome, Edge oder Opera auf einem Computer. Sie erkennt den Speicher der Platine, wählt die richtigen Dateien aus und bietet beide Arten an.

1. Setzen Sie das Häkchen zur Sicherheit, drücken Sie dann **Port wählen und verbinden** und wählen Sie den Port Ihres Adapters.
2. Wählen Sie **Aktualisierung, Einstellungen behalten** oder **Neue Installation**.
3. Warten Sie auf **Fertig**, ohne etwas abzuziehen: höchstens etwa vier Minuten.

Um sich erneut zu verbinden, versetzen Sie die Platine zuerst wieder in den Installationsmodus.

## Mit Befehlen

### 1. esptool installieren

[esptool](https://github.com/espressif/esptool) ist das Werkzeug des Herstellers des Chips. Verwenden Sie Version 5 oder neuer:

- **Windows, Mac, Linux**: laden Sie es von der [esptool-Releases-Seite](https://github.com/espressif/esptool/releases) herunter, entpacken Sie es und öffnen Sie ein Terminal in seinem Ordner;
- **oder mit Python**: `pip install esptool`.

Haben Sie es heruntergeladen, schreiben Sie unter Windows `.\esptool` statt `esptool`, und unter Mac und Linux `./esptool`.

### 2. Die Platine ansehen

```bash
esptool flash-id
```

Lesen Sie die Zeile **Detected flash size** (erkannte Flash-Größe): `4MB` oder `16MB`. Wählt esptool den falschen Port, fügen Sie Ihren hinzu: `esptool --port COM5 flash-id` unter Windows, `esptool --port /dev/ttyUSB0 flash-id` unter Linux.

### 3. Installieren

Holen Sie die Datei von der [Nova-Releases-Seite](https://github.com/KipK/openevse-nova/releases) und ersetzen Sie unten den Dateinamen durch den Ihrer Datei.

**Neue Installation: alles auf der Platine wird gelöscht.**

Für eine 4-MB-Platine:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

Für eine 16-MB-Platine:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-16mb.bin
```

**Aktualisierung: Ihre Einstellungen bleiben erhalten.** Dieselben zwei Befehle für beide Platinen, in dieser Reihenfolge:

```bash
esptool write-flash 0x10000 nova-esp32-v1.0.0.bin
esptool erase-region 0xe000 0x2000
```

Der erste schreibt Nova. Der zweite sagt der Platine, dass sie diese Version starten soll, nicht die vorherige.

Prüfen Sie die Adressen, bevor Sie Enter drücken: Eine Datei an der falschen Stelle verhindert, dass die Platine startet. Dann können Sie immer noch eine neue Installation machen.

## Die Platine wieder einsetzen

1. Ziehen Sie den Adapter ab.
2. Bei noch ausgeschaltetem Sicherungsautomaten setzt die Elektrofachkraft die Platine wieder ein, schließt die Wallbox und schaltet dann den Strom ein.
3. Nach einer neuen Installation machen Sie die [erste Einrichtung](installation.md#erste-einrichtung). Nach einer Aktualisierung öffnen Sie Nova wie gewohnt.

## Wenn etwas schiefgeht

| Was Sie sehen | Was zu tun ist |
|---|---|
| `Failed to connect`, oder keine Antwort | Versetzen Sie die Platine erneut in den Installationsmodus. Prüfen Sie, dass TX und RX gekreuzt sind |
| Der Port ist belegt oder wird nicht gefunden | Schließen Sie die anderen Programme, die ihn benutzen. Probieren Sie ein anderes USB-Kabel: Manche übertragen nur Strom |
| Das Kabel hat sich beim Schreiben gelöst | Starten Sie dieselbe Installation noch einmal. Nichts ist dauerhaft kaputt |
| Die 16-MB-Datei wird abgelehnt | Die Platine hat 4 MB: Nehmen Sie die Datei `usb-4mb.bin` |
| Eine 16-MB-Platine behält nur drei zusätzliche Sprachen | Sie hat die 4-MB-Datei. Nur eine neue Installation mit der Datei `usb-16mb.bin` ändert das |
