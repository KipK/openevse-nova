[English](../en/solar-charging.md) · [Todas las guías](README.md)

# Cargar con energía solar

Enchufa el coche y elige **Solar** en la pantalla **Carga**. Nova ajusta la carga para usar la potencia que sobra tras cubrir las necesidades de tu casa. ¿No ves **Solar**? Consulta la [configuración](#configuración-rápida).

## ¿Por qué espera mi coche?

La carga empieza tras un excedente estable de uno o dos minutos. Con los ajustes habituales, el mínimo de 6 A necesita unos **1400 W en monofásico** o **4100 W en trifásico**. Dar prioridad a la batería de casa sube este umbral.

Incluso después de pulsar **Reanudar**, el coche espera a que haya sol suficiente.

## ¿Usaré electricidad de la red?

Puede que sí. Cuando pasa una nube, Nova sigue cargando a 6 A durante cinco minutos por defecto. La red puede aportar la diferencia. Si la nube se queda, la carga se pausa y se reanuda sola cuando haya potencia sobrante suficiente.

Tus ajustes también pueden [permitir potencia de red extra](#potencia-de-red-aceptada), incluso de noche.

## ¿Sales pronto?

- Para cargar ahora, pulsa [**Boost**](scheduled-charging.md#necesito-el-coche-ya).
- Para completar la carga por la noche, [programa la carga en horas valle](scheduled-charging.md#sol-de-día-completar-de-noche).
- Para que la carga siga apagada tras un corte de corriente, elige **Apagado**.

## Mensajes en la pantalla Carga

![La pantalla Carga en modo Solar: 2,5 kW, siguiendo al sol hasta 11 A](../images/en/solar.png)

| Lo que ves | Qué significa |
|---|---|
| `Sigue al sol: hasta …` | El coche carga con el excedente |
| `No hay sol suficiente: 6 A durante … más, después pausa.` | Una nube |
| `Sin carga. Empieza sola con sol suficiente. Boost carga ya.` | Esperando. Para cargar ahora, pulsa **Boost**, o elige **Normal** |
| `A 6 A, pausa en …` o `Carga en pausa:`, seguido de un motivo | No llega ningún valor utilizable. Revisa tu contador o tu domótica, y **Ajustes** > **Medidas** |
| `La carga solar está desactivada: elige Normal o Apagado.` | El ajuste **Solar** está desactivado |

---

## Configuración solar para instaladores

### Configuración rápida

Las páginas de ajustes piden la contraseña de instalador, salvo que las [hayas dejado sin contraseña](installation.md#elegir-qué-páginas-piden-la-contraseña).

1. [Conecta tu contador de electricidad a Nova](home-meter.md), por MQTT o [por HTTP](home-meter.md#enviar-los-valores-por-http). Para calcular el excedente, la lectura debe mostrar tanto lo que se toma de la red como lo que se envía a ella.
2. **Revisa los límites del cargador.** En **Ajustes** > **Instalación eléctrica**, revisa **Intensidad máxima del circuito** y **Número de fases**, y luego pulsa **Guardar**.
3. Abre **Ajustes** > **Solar** y marca **Activar la carga solar**.
4. Elige **Lo que sigue Nova**: consulta [Qué opción elegir para tu casa](#qué-opción-elegir-para-tu-casa).
5. Si tienes batería en casa, configura **Batería de la casa**: consulta [Batería de la casa](#batería-de-la-casa). Deja los demás ajustes como están y pulsa **Guardar**.
6. **Comprueba el sentido.** La página muestra una línea como `En este momento: 1200 W van a la red`. Compárala con tu contador.
7. **Comprueba que el contador ve el coche.** Enchufa el coche y cárgalo en modo **Normal**. Con sol estable, espera un valor nuevo en la página **Solar**: debe llegar menos a la red, o llegar más desde ella.
   - Si va en sentido contrario, el signo está mal. Cámbialo donde se envía el valor. Con la [automatización de Linky para paneles solares](home-meter.md#linky-con-paneles-solares), intercambia `apparent_power` y `injected_v_a` en el `payload`.
   - Si la lectura no cambia, comprueba si la batería de casa alimenta el coche. Si no, es posible que el contador no vea el consumo del coche. Resuélvelo antes de usar **Solar**.
8. En la pantalla **Carga**, elige el modo **Solar**.

Con **Potencia solar para el coche** no hay cifra de la red. Comprueba en su lugar que el valor de la página **Solar** coincide con su origen. Si tu domótica lo calcula, el valor no debe bajar solo porque el coche carga.

### Qué opción elegir para tu casa

Algunas casas envían poco o nada a la red: el sistema solar entonces reduce la producción de los paneles. Pregunta a tu instalador de paneles si no lo sabes.

| Tu casa | **Lo que sigue Nova** |
|---|---|
| Tu contador muestra el excedente que va a la red | **Potencia enviada a la red** (la opción habitual) |
| Envías potencia a la red, pero el contador que envías a Nova no lo muestra | **Potencia solar para el coche**, con la potencia de tus paneles. Nova no resta lo que consume la casa |
| Tu exportación está limitada a menos de 1380 W (4140 W en trifásico) | **Potencia enviada a la red**, con [potencia de red aceptada](#potencia-de-red-aceptada) suficiente para cubrir la diferencia. Ejemplo en monofásico: exportación limitada a 1000 W, aceptar 400 W. No con **Primero la batería** |
| Nunca se envía nada a la red (vertido cero), sin batería | **Potencia solar para el coche**, [calculada por tu domótica](home-meter.md#vertido-cero) |
| Vertido cero con batería de casa | Lo mismo. Resta antes lo que la batería debe recibir primero |

Con **Primero la batería**, el límite de exportación es demasiado bajo por debajo de 1580 W (4340 W en trifásico).

Con una exportación limitada o nula, no envíes a Nova la potencia que producen tus paneles: los paneles están reducidos, así que esta cifra no muestra lo que podrían dar.

### Batería de la casa

Este ajuste existe solo con **Potencia enviada a la red**.

- **Ninguna**: no tienes batería.
- **Primero la batería**: la batería se carga antes que el coche. Nova deja unos 200 W a la red para ello. El coche empieza cuando llegan a la red unos 1580 W (4340 W en trifásico). El valor de **Potencia de la batería** es opcional; con él, Nova reacciona más rápido cuando la batería alimenta la casa.
- **Primero el coche**: la potencia que carga la batería cuenta para el coche. Nova necesita el valor de **Potencia de la batería**. La batería puede aportar también la [potencia de red aceptada](#potencia-de-red-aceptada).

Para enviar el valor de la batería, consulta [Potencia de la batería](home-meter.md#potencia-de-la-batería).

**Un calentador de agua que usa tu excedente** (un desviador solar): con **Primero la batería**, conserva su prioridad sobre el coche hasta que el agua esté caliente.

**¿La batería de casa sigue baja los días de sol?** Elige **Apagado** para darle tiempo a cargarse.

**Contador en VA**, como un Linky: con **Primero la batería**, Nova necesita un valor de la red en W, o la batería puede quedarse sin carga en favor del coche. Como **Potencia de la red**, envía la lectura de la red del sistema de batería, si tiene una (en W). Si no, consulta [la corrección para un Linky](home-meter.md#linky-con-paneles-solares). Sin batería, o con **Primero el coche**, los VA funcionan tal cual.

### Potencia de red aceptada

**Potencia de red aceptada (W o VA)** es lo que aceptas comprar para que el coche llegue a 6 A. Vale 0 si no lo cambias.

Por encima de 6 A, solo la potencia solar adicional sube la intensidad de carga. Así funciona una potencia aceptada de 700 W en monofásico.

| Excedente | El coche recibe |
|---|---|
| 500 W | nada: 500 + 700 W es menos de lo que necesitan 6 A |
| 900 W | 6 A con un complemento de la red |
| 2300 W | 10 A, solo del sol |

**Desde 1380 W aceptados** (4140 W en trifásico), el coche carga a 6 A sin nada de sol, **también de noche**.

Para cargar a 16 A con sol y red a la vez, usa el modo **Normal** con un [límite de carga](user-guide.md#fijar-un-límite-de-carga) de 16 A. La potencia solar disponible se sigue usando, y la red aporta el resto. Una batería de casa también puede alimentar el coche y descargarse.

Este ajuste no se usa con **Primero la batería**.

### Nubes, paradas y días sin sol

Si dejan de llegar lecturas del contador, Nova mantiene 6 A durante el tiempo indicado abajo y luego pausa. El límite de la casa puede pausar la carga de inmediato.

**Seguir cargando cuando baje el sol (segundos)** fija cuánto tiempo sigue la carga a 6 A: 300 (5 minutos) por defecto, 0 para ninguno. Con 300, el cargador se pone en marcha como mucho 10 veces por hora. **Con 0, puede ponerse en marcha y pararse hasta 40 veces por hora.** Con **Primero el coche**, deja 300: con menos de 240, un excedente pequeño puede parar y reiniciar la carga una y otra vez. Algunos coches dejan de cargar tras varias pausas: sube el valor.

### Pausa, reanudación y parada

Cambiar a **Solar** mientras se carga puede reducir la intensidad al momento. Un temporizador del propio cargador también puede parar la carga sin que Nova lo detecte. [Pausar y reanudar](user-guide.md#pausar-y-reanudar)

Tras desactivar la carga solar, comprueba en la pantalla **Carga** que el coche sigue cargando, o pulsa **Reanudar**: una carga que acababa de empezar puede seguir en pausa.

### Conviene saber

- **Trifásico**: hacen falta unos 4100 W de excedente para empezar, también para un coche que carga en monofásico.
- **Algunos coches necesitan más de 6 A** para cargar. El Renault Zoe, por ejemplo, necesita de 8 a 10 A.
- El **Límite de la casa** también puede estar activado: se aplica el menor de los dos límites.
- **Dos cargadores en un mismo contador**: usa el modo **Solar** en uno cada vez, o deja que tu domótica reparta el excedente con **Potencia solar para el coche**.
- **El valor del contador es demasiado antiguo tras (segundos)** se comparte con el límite de la casa. Un valor más largo hace que el límite de la casa reaccione más tarde cuando el contador se detiene.
- **Tu contador** debe enviar sus valores actuales a intervalo fijo. Una media de un minuto está bien. Una media de dos minutos o más, no.
- **W o VA**: Nova cuenta 1 VA como 1 W. Si tienes un contador en W, prefiérelo.
