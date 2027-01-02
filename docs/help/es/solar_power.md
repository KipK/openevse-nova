# Potencia solar para el coche

La potencia disponible para el coche, mediante un topic MQTT como nova/meter/solar_power, o por HTTP. Envía vatios a intervalos regulares, usando solo lecturas recientes.

Nova usa este valor tal cual. Si las exportaciones están limitadas o bloqueadas, haz que tu domótica calcule el excedente. Resta el consumo de la casa, **sin contar el coche**, y cualquier potencia reservada para la batería.

[Guía completa](../../es/home-meter.md#potencia-solar-para-el-coche)
