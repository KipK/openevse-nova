# Empfangene Leistungsgrenze

Optional. Um zu Spitzenzeiten die verfügbare Leistung zu senken, sendet Ihre Hausautomatisierung die Grenze in W oder VA.

Nova wendet den niedrigeren der beiden Werte an. **0 pausiert das Laden.**

- **MQTT**: Senden Sie sie mit **retain: true**.
- **HTTP**: Senden Sie sie einmal pro Änderung.

Solange kein Wert angekommen ist, auch nach einem Neustart oder nach dem Speichern von MQTT oder Messwerten, gilt die Leistungsgrenze des **Lastmanagements**.

[Vollständige Anleitung](../../de/home-meter.md#empfangene-leistungsgrenze)
