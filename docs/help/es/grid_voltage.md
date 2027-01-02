# Tensión

Opcional. Sin valor, Nova usa la tensión indicada en **Instalación eléctrica**.

Envía la **tensión por fase en el cargador**, mediante un topic MQTT como nova/meter/grid_voltage, o por HTTP. Con un cargador de 230 V, evita la lectura de 400 V entre fases. Con uno de 240 V, evita la lectura de una toma de 120 V.

Una lectura baja puede hacer que el límite de la casa deje pasar más potencia que el límite de tu suministro.

[Guía completa](../../es/home-meter.md#tensión)
