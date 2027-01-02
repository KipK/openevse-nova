# Señal de superación del límite

Opcional. Tu contador o tu domótica envía **ON** cuando se supera la potencia contratada, y **OFF** si no. Solo puede bajar la intensidad.

Si ningún valor del contador supera el límite dentro del retardo, la carga baja a 6 A. Con un coche de 7,4 kW, eso ocurre como mucho a los 23 segundos, o a los 38 con un valor tardío. Deja 15 segundos. Con 10 hay más margen en 6 kVA (18 y 28 segundos).

A 6 A, la señal pausa la carga solo si no hay valores recientes del contador, y en ese caso la pausa dura hasta que la señal pase a OFF, aunque el contador vuelva de inmediato.

Usa el mismo límite para la señal y en Nova.

Envía la señal con cada mensaje del contador, tanto ON como OFF, nunca con un temporizador que repita el último estado. Un ON que no se vuelve a enviar dura 15 minutos como máximo.

[Guía completa](../../es/load-shedding.md#la-señal-de-superación-del-límite)
