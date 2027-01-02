# Límite de potencia recibido

Opcional. Para reducir la potencia disponible en las horas punta, tu domótica envía el límite en W o VA.

Nova aplica el menor de los dos límites. **0 pausa la carga.**

- **MQTT**: envíalo con **retain: true**.
- **HTTP**: envíalo una vez por cada cambio.

Mientras no llegue ningún valor, también tras un reinicio o al guardar MQTT o Medidas, se aplica el límite de potencia de **Límite de la casa**.

[Guía completa](../../es/home-meter.md#límite-de-potencia-recibido)
