# MQTT

De **broker** stuurt de meterwaarden door naar Nova. Zet MQTT aan en vul het IP-adres in, de poort (meestal **1883**) en, als die nodig zijn, de inloggegevens. Namen die eindigen op .local werken niet.

Met de Mosquitto-add-on gebruik je het IP-adres van Home Assistant.

**Versleutelde verbinding (TLS)** verbergt je wachtwoord en je meterwaarden voor anderen op het netwerk. Zet dit aan als je broker het ondersteunt, meestal op poort **8883**. Welk certificaat je kiest, hangt af van dat van de broker:

- **Let’s Encrypt**: geen.
- **Een andere publieke instantie**: het root-certificaat van die instantie.
- **Zelf gemaakt**: dat van je eigen certificeringsinstantie (het bestand **ca.crt** in de handleiding).

Zodra een certificaat is opgeslagen, accepteert Nova niets anders. Kies nooit een bestand dat een sleutel bevat. De host van de broker moet de naam of het adres zijn dat in het certificaat van de broker staat.

Tik op **Opslaan**. Wanneer **Verbinding** **Verbonden** toont, open je **Metingen**.

[Volledige handleiding](../../nl/home-meter.md#verbinden-met-de-broker)
