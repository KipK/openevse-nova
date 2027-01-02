# MQTT

Der **Broker** leitet die Zählerwerte an Nova weiter. Aktivieren Sie MQTT und tragen Sie seine IP-Adresse, den Port (meist **1883**) und bei Bedarf die Anmeldedaten ein. Namen, die auf .local enden, funktionieren nicht.

Mit dem Mosquitto-Add-on verwenden Sie die IP-Adresse von Home Assistant.

**Verschlüsselte Verbindung (TLS)** verbirgt Ihr Passwort und Ihre Werte vor anderen im Netz. Schalten Sie sie ein, wenn Ihr Broker sie anbietet, meist am Port **8883**. Welches Zertifikat Sie wählen, hängt vom Zertifikat des Brokers ab:

- **Let’s Encrypt**: keines.
- **Eine andere öffentliche Zertifizierungsstelle**: das Root-Zertifikat dieser Stelle.
- **Von Ihnen erstellt**: das Zertifikat Ihrer eigenen Zertifizierungsstelle (die Datei **ca.crt** in der Anleitung).

Sobald ein Zertifikat gespeichert ist, akzeptiert Nova nichts anderes. Wählen Sie nie eine Datei, die einen Schlüssel enthält. Der Broker-Host muss der Name oder die Adresse sein, die im Zertifikat des Brokers steht.

Tippen Sie auf **Speichern**. Zeigt **Verbindung** den Status **Verbunden**, öffnen Sie **Messwerte**.

[Vollständige Anleitung](../../de/home-meter.md#mit-dem-broker-verbinden)
