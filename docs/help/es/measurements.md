# Medidas

Para cada valor, elige un **Origen**:

- **MQTT**: conecta primero Nova al broker, y después escribe el nombre del mensaje, llamado **topic**, por ejemplo nova/meter/grid_power.
- **HTTP**: tu emisor entrega el valor a Nova. Crea antes un token en **Acceso**.

Para un límite de potencia, configura **Potencia de la red**. Para un límite de intensidad, configura cada fase usada. Deja desactivadas las demás.

Tras pulsar **Guardar**, Nova espera valores recientes. Mientras tanto, el límite de la casa puede pausar la carga o limitarla a 6 A.

[Guía completa](../../es/home-meter.md#elegir-las-medidas)
