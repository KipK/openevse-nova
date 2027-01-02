# Ontvangen vermogenslimiet

Optioneel. Om het beschikbare vermogen op piekmomenten te verlagen, stuurt je domotica de limiet in W of VA.

Nova past de laagste van de twee limieten toe. **0 pauzeert het laden.**

- **MQTT**: stuur hem met **retain: true**.
- **HTTP**: stuur hem één keer per wijziging.

Tot er een waarde binnenkomt, ook na een herstart of na het opslaan van MQTT of Metingen, geldt de vermogenslimiet van **Belastingbeperking**.

[Volledige handleiding](../../nl/home-meter.md#ontvangen-vermogenslimiet)
