# Limite di potenza ricevuto

Facoltativo. Per ridurre la potenza disponibile nelle ore di punta, la tua domotica invia il limite in W o VA.

Nova applica il più basso dei due limiti. **0 mette in pausa la ricarica.**

- **MQTT**: invialo con **retain: true**.
- **HTTP**: invialo una volta per ogni cambiamento.

Finché non arriva un valore, anche dopo un riavvio o un salvataggio di MQTT o Misure, si applica il limite di potenza del **Limite casa**.

[Guida completa](../../it/home-meter.md#limite-di-potenza-ricevuto)
