[English](../en/load-shedding.md) · [Todas las guías](README.md)

# ¿Por qué la carga se ralentiza en casa?

¿La carga se ralentiza cuando enciendes el horno? Eso es el **Límite de la casa**. Cuando está activado, Nova ajusta la carga según tu casa consuma más o menos potencia, para ayudarte a no superar el límite de tu suministro.

Si queda muy poca potencia, la carga se pausa. **No necesitas reiniciarla.** Cuando vuelva a haber potencia suficiente, el coche puede tardar unos 30 segundos en reanudar la carga.

El límite de la casa tarda en reaccionar. **No sustituye a tu interruptor general.**

[Entender un mensaje del contador](#cuando-algo-no-parece-bien) · [Configurar el límite de la casa](#configuración-rápida)

## Un ejemplo

Una fase, un contrato de 6 kVA (límite 6000, 230 V, un cargador de 32 A).

| La casa, sin el coche | El coche recibe |
|---|---|
| consume 1200 W | 20 A |
| más un horno (2000 W) | 12 A |
| más un hervidor (2000 W) | una pausa: quedan menos de 6 A |
| el hervidor se apaga | 12 A |

---

## Configuración del límite de la casa para instaladores

### Configuración rápida

Haz los pasos en este orden. Si guardas el límite de la casa antes de que lleguen los valores del contador, la carga se pausa o baja a 6 A hasta que lleguen. Estas páginas piden la contraseña de instalador, salvo que las [hayas dejado sin contraseña](installation.md#elegir-qué-páginas-piden-la-contraseña).

1. [Conecta el contador](home-meter.md), por MQTT o [por HTTP](home-meter.md#enviar-los-valores-por-http). Enciende un hervidor de 2000 W y comprueba que **Potencia de la red** sube unos 2000 W. Sin paneles solares, nunca debes ver `La casa envía`. Si falla alguna de las dos comprobaciones, haz revisar la instalación antes de continuar.
2. **Revisa los límites del cargador.** En **Ajustes** > **Instalación eléctrica**, revisa **Intensidad máxima del circuito** y **Número de fases**, y luego pulsa **Guardar**. Describen el cargador, no la casa: deben coincidir con lo que instaló el electricista. Nova no puede guardar el límite de la casa antes de esto. Si Nova dice que no puede leer los límites guardados, vuelve a fijar la intensidad máxima, revisa el número de fases y marca **Confirmo el número de fases.** y **Confirmo la puesta en servicio.**
3. Abre **Ajustes** > **Límite de la casa** y marca **Activar el límite de la casa**.
4. Rellena **Límite de potencia (W o VA)** con la potencia de tu contrato de luz:

   | Tu contrato | Valor a escribir |
   |---|---|
   | 6 kVA | 6000 |
   | 9 kVA | 9000 |
   | 12 kVA | 12000 |

   Nova no añade ningún margen propio. Si quieres uno, escribe un número más bajo.

5. **¿Trifásico?** Si tu contador da los amperios de cada fase, rellena también **Límite de intensidad por fase (A)**: una fase puede sobrecargarse mientras el total parece bien.
6. Pulsa **Guardar**. Deja los demás ajustes como están.

Con una fase y un contrato de 9 kVA, solo has escrito un número: 9000.

![La página del límite de la casa con un límite de potencia de 9000](../images/en/load-shedding.png)

### Si el contador se para

Nova espera 90 segundos por defecto y luego hace lo que elegiste en **Cuando dejan de llegar valores del contador**:

- **Pausar la carga**: la opción segura, y la habitual.
- **Cargar a 6 A**: unos 1400 W en una fase, o 4100 W en trifásico. Nova ya no ve tu casa. Elígela solo si tu casa y el coche juntos nunca pueden superar tu límite con esa potencia. Si los últimos valores no dejaban sitio para el coche, la carga sigue en pausa. Pero tras un reinicio, Nova los ha olvidado: el coche puede cargar a 6 A aunque la casa consuma demasiado.

Cuando el contador vuelve a funcionar, la carga vuelve a la normalidad sola.

### Los demás ajustes

**Límite de intensidad por fase (A).** Con una fase y un contador que da la potencia, déjalo vacío. Rellénalo cuando:

- tengas una fase y tu contador dé amperios pero no potencia. Ejemplo: un interruptor general de 45 A, escribe `45`;
- tengas tres fases. Ejemplo: un interruptor general de 3 × 25 A, escribe `25`.

Usa el **interruptor general** de la casa, no el del cargador. Una marca como 15/45 es un intervalo: mira a qué está ajustado el interruptor. Si tu contrato es más bajo que el interruptor, escribe los amperios del contrato (9 kVA en monofásico: 45. 12 kVA en trifásico: 20).

Cuenta todo lo que hay en la fase, incluido el coche. Necesita la intensidad de cada fase que usa el cargador, en **Medidas**. Con los dos límites fijados, gana el más estricto. Si tu contador envía sus amperios con retraso, usa solo el límite de potencia ([cómo comprobarlo](home-meter.md#valores-tardíos)).

**El valor del contador es demasiado antiguo tras (segundos).** Unas tres veces el tiempo entre dos valores de tu contador: `90` para uno cada 30 segundos. Un valor más largo hace que Nova tarde más en notar un contador parado.

**Espera antes de subir la intensidad (segundos).** Deja `60`. Nova acelera solo después de que la potencia haya estado libre todo ese tiempo. Una espera más corta puede dejar que la casa supere el límite. Nunca retrasa la bajada.

**Un límite que cambia durante el día.** Tu domótica puede bajar el límite de potencia, por ejemplo en las horas punta: consulta [Límite de potencia recibido](home-meter.md#límite-de-potencia-recibido). Por MQTT, envíalo retenido; por HTTP, una vez por cada cambio. Tras un reinicio o al guardar los ajustes, se aplica el límite configurado hasta que llegue de nuevo.

**W o VA.** Algunos contadores dan VA en lugar de W. Nova cuenta 1 VA como 1 W. No conviertas nada.

### La señal de superación del límite

Opcional. Algunos contadores envían su potencia con retraso, pero pueden avisar al instante de que se supera la potencia contratada. Con esta señal de encendido y apagado, Nova reacciona antes. Para configurarla, consulta [Enviar la señal de superación del límite](home-meter.md#enviar-la-señal-de-superación-del-límite).

La señal solo puede bajar la intensidad. **No sustituye al contador**: siguen haciendo falta el límite de potencia y los valores del contador. **Tampoco garantiza que tu interruptor general no salte.**

Mientras la señal esté encendida:

- Un valor del contador por encima del límite baja la intensidad en la cantidad adecuada, como siempre.
- Si no llega ninguno dentro del **Retraso antes de 6 A** (15 segundos), la carga baja a 6 A.
- Si llega uno, el retraso vuelve a empezar, una sola vez. Si la señal sigue encendida al final, la carga baja a 6 A.
- A 6 A, la carga sigue mientras el contador envíe valores recientes dentro del límite. Si, pasado otra vez el mismo retraso, la señal sigue encendida y no hay ningún valor reciente, la carga se pausa hasta que la señal se apague, aunque el contador vuelva de inmediato.
- La intensidad nunca sube.

Tras apagarse la señal, se aplican las reglas habituales. Una carga que la señal había pausado espera primero el tiempo de **Espera antes de subir la intensidad** (60 segundos). Luego vuelve a empezar a 6 A, se queda allí al menos otro tanto y después acelera.

Un `ON` cuenta 15 minutos como máximo, salvo que se vuelva a enviar.

**¿Qué retraso?** Deja 15 segundos. Ejemplo con un coche de 7,4 kW:

| Coche a 6 A como muy tarde, con un retraso de | 15 segundos | 10 segundos |
|---|---|---|
| ningún valor del contador por encima del límite | tras 23 segundos | tras 18 segundos |
| llega uno tarde, apenas por encima del límite | tras 38 segundos | tras 28 segundos |

En un contrato de 6 kVA ya usado al máximo, el contador puede cortar el suministro tras unos 24 segundos (calculado). Ahí, 10 segundos da más margen, a cambio de unas cuantas bajadas a 6 A que no hacían falta.

**Mismo límite para los dos.** Da a Nova el mismo **Límite de potencia** que el que avisa la señal, normalmente tu contrato. Si el de Nova es más alto, la superación puede seguir mientras el coche carga a 6 A.

### Si Nova se reinicia

Si Nova había pausado la carga, lo recuerda, y la carga se reanuda sola cuando haya sitio. Esto también vale tras un corte de corriente.

Pero un corte de corriente cancela una pausa que tú hayas hecho con **Pausar**. Para mantener el cargador parado, elige el modo **Apagado**.

A veces Nova no está seguro de haber pausado la carga por sí misma. Entonces muestra `En pausa. Pulsa Reanudar para cargar.` y espera a **Reanudar**. Puede pasar si pulsaste **Pausar** antes del reinicio, tras dos reinicios seguidos, o tras una actualización fallida.

### Con qué rapidez reacciona Nova

- **Bajar la intensidad**: al momento, en el siguiente valor del contador. Con un aparato encendido, en unos 15 a 45 segundos, según la frecuencia con que envíe el contador. Varios cambios seguidos pueden tardar hasta unos 2 minutos.
- **Subir la intensidad**: unos 60 a 90 segundos después de quedar libre la potencia, a veces más.
- **Volver a empezar tras una pausa**: unos 30 segundos después de que haya sitio de nuevo.

Para que el contador funcione bien, debe enviar un valor a intervalo fijo, incluso cuando nada cambia, y cada valor debe llegar a Nova en 10 segundos. No debe enviar una media de varios minutos.

### Cuando algo no parece bien

Estos mensajes aparecen en la pantalla **Carga**. Para los demás, como `En pausa. Pulsa Reanudar para cargar.`, consulta la [guía de usuario](user-guide.md#if-something-is-wrong). Si elegiste **Cargar a 6 A**, pueden empezar por `Cargando a 6 A:` o `Limitada a 6 A:`.

| Lo que ves | Por qué | Qué hacer |
|---|---|---|
| `En pausa: el contador no ha enviado un valor reciente. Se reanuda sola.` | El contador está apagado, o envía muy de tarde en tarde | En **Lo que ve Nova**, revisa la antigüedad de cada valor. Sin valores nuevos: revisa el contador. Los valores llegan despacio: sube **El valor del contador es demasiado antiguo tras (segundos)** |
| `En pausa: Nova espera una segunda lectura del contador. Se reanuda sola.` | Nova acaba de reiniciarse, o se guardaron los ajustes del contador | Espera hasta un minuto y medio |
| `En pausa: la casa consume demasiado. Se reanuda sola.` | Un coche no puede cargar por debajo de 6 A | Apaga algo, o espera |
| `En pausa: la señal de superación del límite. Se reanuda sola.`, o `Cargando a 6 A: la señal de superación del límite.` | Tu contador o tu domótica dice que se supera el límite de tu suministro | Apaga algo, o espera. Si sigue, revisa el valor de **Señal de superación del límite** en **Medidas** |
| La carga para y arranca a menudo | Lo que queda está cerca de 6 A | Usa menos aparatos mientras carga el coche |
| `En pausa: falta configurar un valor del contador.` o `no hay ningún valor del contador configurado` | Hay un límite fijado, pero falta su valor | La página **Límite de la casa** indica cuál. Añade su topic en **Medidas**, o vacía ese límite |
| `En pausa: el contador ha enviado un valor que Nova no puede leer. Se reanuda sola.` | El contador envió una palabra como "unavailable", o un número imposible | Revisa el contador en tu domótica |
| La casa supera el límite un rato | Los valores llegan tarde, o la tensión es incorrecta | Consulta [Valores tardíos](home-meter.md#valores-tardíos) y [Tensión](home-meter.md#tensión) |
| **Ajustes de MQTT ilegibles** | Los ajustes guardados del contador están dañados | [Introdúcelos de nuevo](home-meter.md#si-se-perdieron-los-ajustes) |
| `En pausa: se han perdido los ajustes del límite de la casa.` | Los ajustes guardados están dañados | Revisa y guarda **Intensidad máxima del circuito**, luego vuelve a rellenar **Límite de la casa** y guarda |
