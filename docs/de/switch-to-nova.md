[English](../en/switch-to-nova.md) · [Alle Anleitungen](README.md)

# Zu Nova wechseln

Hat Ihre OpenEVSE-Wallbox schon eine Webseite? Dann können Sie Nova über Ihren Browser darauf installieren. Sie müssen nichts öffnen oder auseinanderbauen, und Sie können [zurückwechseln](#zurück-zur-ursprünglichen-firmware).

**Ihre jetzigen Einstellungen werden nicht übernommen.** Notieren Sie sie, bevor Sie anfangen.

[Passt das auf meine Wallbox?](#passt-das-auf-meine-wallbox) · [Was sich ändert](#was-sich-ändert) · [Nova installieren](#nova-installieren) · [Zurückwechseln](#zurück-zur-ursprünglichen-firmware) · [Per USB](#nova-per-usb-installieren)

## Passt das auf meine Wallbox?

Öffnen Sie die jetzige Seite der Wallbox und dann **Settings** (Einstellungen) > **Firmware**. Sehen Sie sich zwei Zeilen an:

| Zeile | Sie brauchen |
|---|---|
| **Device Build Environment** (Build-Umgebung des Geräts) | `openevse_wifi_v1` oder `openevse_wifi_v1_16mb` |
| **OpenEVSE firmware** (OpenEVSE-Firmware) | **8.2.3 oder neuer** |

Die Namen können sich von Version zu Version etwas unterscheiden.

- **Ein anderer Name in der ersten Zeile?** Nova passt nicht. Das gilt für Wallboxen mit einem großen farbigen Touchscreen oder einer Netzwerkbuchse (Ethernet).
- **Eine kleinere Zahl in der zweiten?** Lassen Sie zuerst den Controller der Wallbox aktualisieren. [Hier erfahren Sie, warum](installation.md#vor-der-installation-von-nova).

## Was sich ändert

Die wichtigsten Dinge finden Sie wieder, manchmal unter einem anderen Namen:

| Vorher | In Nova |
|---|---|
| Eco mode (Ökomodus), Solar Divert (Solarüberschuss) | [**Solar**-Modus](solar-charging.md) |
| Current Shaper (Strombegrenzung) | [**Lastmanagement**](load-shedding.md) |
| Charge Manager (Ladeverwaltung), timer rules (Zeitregeln) | [**Zeitplan**-Modus](scheduled-charging.md) |
| Session limit (Grenze der Sitzung) | [Grenze nach Zeit, Energie, Akku oder Reichweite](user-guide.md#diese-ladung-nach-zeit-oder-energie-beenden) |
| RFID badges (RFID-Badges) | [Badges](badges.md), neu anlegen |
| OpenEVSE integration (OpenEVSE-Integration) in Home Assistant | [Erkennung über MQTT](home-assistant.md), mit einer eigenen Karte |

**Nova bietet nicht**: OCPP, Emoncms, die direkte Verbindung zu einem Tesla-Konto, die Lastteilung zwischen mehreren Wallboxen oder eingebautes HTTPS. Können Sie auf eine davon nicht verzichten, behalten Sie die ursprüngliche Firmware.

**Ihre Automatisierungen müssen neu erstellt werden.** Die frühere Home-Assistant-Integration, die MQTT-Topics und die API funktionieren mit Nova nicht.

## Nova installieren

### 1. Notieren Sie Ihre Einstellungen

Screenshots reichen aus:

- den maximalen Strom und ob die Wallbox einphasig oder dreiphasig ist;
- Name und Passwort Ihres WLANs;
- die Adresse und den Benutzernamen Ihres MQTT-Brokers sowie die Topics des Zählers;
- Ihre Ladezeiten.

Der Verlauf Ihrer Ladungen wird nicht übernommen. Laden Sie ihn vorher herunter, wenn Sie ihn behalten möchten.

### 2. Laden Sie Nova herunter

Nehmen Sie auf der [Releases-Seite von Nova](https://github.com/KipK/openevse-nova/releases) die `.bin`-Datei **ohne** `usb` im Namen. Dieselbe Datei passt auf jede unterstützte Wallbox.

### 3. Installieren Sie Nova

1. **Stecken Sie das Auto aus.**
2. Öffnen Sie auf der jetzigen Seite der Wallbox **Settings** (Einstellungen) > **Firmware**.
3. Wählen Sie unter **Firmware update** (Firmware-Aktualisierung) die Datei und tippen Sie auf **Install firmware** (Firmware installieren).
4. Warten Sie zwei Minuten, **ohne den Strom abzuschalten**. Die alte Seite antwortet nicht mehr: Das ist normal.

### 4. Richten Sie die Wallbox ein

Ein neues WLAN-Netz erscheint, `nova-` gefolgt von sechs Zeichen. Sein Passwort ist `openevse`. Verbinden Sie sich damit und folgen Sie der [Ersten Einrichtung](installation.md#erste-einrichtung).

> **Stellen Sie den richtigen maximalen Strom des Stromkreises ein**, den Sie notiert haben. Fragen Sie Ihre Elektrofachkraft, wenn Sie unsicher sind.

Richten Sie dann wieder ein, was Sie vorher benutzt haben: [Zähler](home-meter.md), [Lastmanagement](load-shedding.md#schnelleinrichtung), [Solarladen](solar-charging.md#schnelleinrichtung), [Zeitplan](scheduled-charging.md), [Badges](badges.md#badge-hinzufügen).

Um Ihre Gesamtenergie zu behalten, öffnen Sie **Einstellungen** > **Energiezähler** und tippen Sie auf **Gesamtwert des Controllers importieren**.

### 5. Probieren Sie es aus

Stecken Sie das Auto ein und starten Sie eine Ladung. Prüfen Sie auf dem Bildschirm **Laden**, dass **Erlaubtes Maximum** den Wert zeigt, den Sie erwarten.

### Kein `nova-`-Netz?

| Was Sie sehen | Was passiert ist | Was Sie tun können |
|---|---|---|
| Die alte Seite antwortet noch | Die Datei wurde nicht installiert | Prüfen Sie die Datei und versuchen Sie es erneut |
| Ein Netz `OpenEVSE_` ist wieder da | Nova ist nicht gestartet, die Wallbox hat die alte Firmware zurückgespielt | Verbinden Sie sich mit diesem Netz, Passwort `openevse`, und geben Sie Ihre Einstellungen erneut ein. Danach können Sie es erneut versuchen |
| Gar nichts nach 5 Minuten | Die Wallbox ist möglicherweise nicht neu gestartet | Schalten Sie ihren Sicherungsautomaten eine Minute lang aus und wieder ein. Kommt nichts zurück, bleibt noch [USB](#nova-per-usb-installieren) |

## Zurück zur ursprünglichen Firmware

Die Einstellungen von Nova gehen verloren: [Speichern Sie sie in einer Datei](installation.md#einstellungen-speichern-und-wiederherstellen), falls Sie vielleicht zurückwollen.

1. Laden Sie die ursprüngliche Firmware von [ihrer Releases-Seite](https://github.com/OpenEVSE/openevse_esp32_firmware/releases) herunter. Nehmen Sie die, die Sie vorher hatten: `openevse_wifi_v1.bin` oder `openevse_wifi_v1_16mb.bin`.
2. **Stecken Sie das Auto aus.** Nova lehnt die Installation ab, solange es eingesteckt ist.
3. Öffnen Sie in Nova **Einstellungen** > **Firmware** und wählen Sie diese Datei.
4. Tippen Sie auf **Installation prüfen**. Nova warnt Sie, dass diese Firmware von einem anderen Projekt stammt: Bestätigen Sie.
5. Warten Sie auf das Netz `OpenEVSE_` (Passwort `openevse`) und richten Sie die Wallbox erneut ein.

Die ursprüngliche Firmware hat eigene Schutzfunktionen und Grenzen: Prüfen Sie den maximalen Strom, bevor Sie laden.

## Nova per USB installieren

Nur nötig bei einer neuen Platine oder wenn die Wallbox nicht mehr antwortet.

> **Gefahr: Netzspannung.** Die WLAN-Platine sitzt im Inneren der Wallbox. Eine Elektrofachkraft muss den Sicherungsautomaten ausschalten und dann die Platine herausnehmen, **bevor** sie an einen Computer angeschlossen wird.

Sie brauchen einen USB-zu-Seriell-Adapter mit **3,3 V** und das Programm [esptool](https://github.com/espressif/esptool).

**1. Finden Sie heraus, welche Platine Sie haben.** Sie hat 4 MB oder 16 MB Speicher:

```bash
esptool flash_id
```

Sehen Sie in die Zeile **Detected flash size** (erkannte Flash-Größe).

**2. Nehmen Sie die passende Datei** von der [Releases-Seite von Nova](https://github.com/KipK/openevse-nova/releases):

| Erkannte Flash-Größe | Datei, deren Name endet mit |
|---|---|
| **4MB** | `usb-4mb.bin` |
| **16MB** | `usb-16mb.bin` |

**3. Installieren Sie die Datei.** Ersetzen Sie den Dateinamen durch Ihren:

```bash
esptool erase_flash
esptool write_flash 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

**Alles auf der Platine wird gelöscht**, auch die Einstellungen. Setzen Sie die Platine wieder ein, schalten Sie den Strom ein und führen Sie dann die [Erste Einrichtung](installation.md#erste-einrichtung) durch.

**Haben Sie die 4-MB-Datei auf einer 16-MB-Platine installiert?** Nova funktioniert, behält aber drei zusätzliche Sprachen statt aller. Nur eine neue Installation per USB ändert das: Ein Update über die Seite ändert nie die Aufteilung des Speichers. Die 16-MB-Datei passt nicht auf eine 4-MB-Platine: esptool lehnt sie ab.
