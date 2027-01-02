[English](../en/troubleshooting.md) · [Todas las guías](README.md)

# Solución de problemas

En la pantalla **Carga**, pulsa un aviso o abre **Detalles** para ver qué frena la carga.

- [La página no se abre o el cargador muestra un fallo](#si-algo-va-mal)
- [La carga se ralentiza o se pausa](#por-qué-está-limitada-o-pausada-la-carga)
- [El cargador está caliente](#el-cargador-está-caliente) o [una comprobación de seguridad está desactivada](#la-salud-del-cargador)
- [Los valores enviados por HTTP son rechazados o faltan](#valores-enviados-por-http)
- [Una actualización no funciona](#una-actualización-no-funciona)
- [Un idioma no llega](#un-idioma-no-llega)
- [Mi coche espera al sol](solar-charging.md#mensajes-en-la-pantalla-carga) o [a una franja programada](scheduled-charging.md#hora-y-zona-horaria)
- [El cargador espera las lecturas del contador](load-shedding.md#cuando-algo-no-parece-bien)
- [El siguiente coche no carga](#límites-de-sesión-y-cortes-de-luz)
- [Falta la batería de mi coche o la carga no se para](vehicle.md#cuando-un-límite-no-para-o-para-tarde)
- [Olvidé la contraseña de instalador](installation.md#perdiste-la-contraseña-de-instalador)

## Si algo va mal

| Lo que ves | Causa probable | Qué hacer |
|---|---|---|
| La página no se abre | El teléfono está en otra red, o cambió la dirección IP del cargador | Conéctate al Wi-Fi de tu casa. Busca su dirección IP en la lista de dispositivos de tu router. Comprueba que el cargador tiene corriente |
| **Conexión con el cargador perdida. Reconectando…** | El Wi-Fi es débil o el cargador está apagado | Acércate a tu router y comprueba la corriente |
| **El cargador ha rechazado la conexión en directo.** | Hay demasiadas páginas o dispositivos abiertos | Cierra las otras páginas |
| **Carga apagada** | El modo es **Apagado** | Pulsa **Volver al modo Normal** |
| **En pausa. Pulsa Reanudar para cargar.** | Alguien pausó la carga, o el cargador ya estaba parado cuando Nova se reinició | Pulsa **Reanudar** |
| **Pulsa Iniciar para cargar.** | Elegiste [iniciar cada carga tú mismo](user-guide.md#iniciar-cada-carga-tú-mismo) | Pulsa **Iniciar**. ¿No hay botón? Comprueba que el coche está enchufado |
| La carga no empieza a la hora programada | El coche puede haberse dormido mientras esperaba | Revisa el [reloj del cargador y los días programados](scheduled-charging.md). Si ambos son correctos, comprueba si el coche está dormido |
| **Ajusta primero el reloj del cargador.** | El cargador no conoce la hora | Comprueba que tu Wi-Fi tiene acceso a internet |
| **El controlador de carga no responde** | Las dos partes del cargador ya no se comunican | Apaga el interruptor automático del cargador un minuto y vuelve a encenderlo. Esto cancela una pausa. Si sigue igual, llama a tu instalador |
| **Fallo del cargador** | El cargador ha detectado un problema eléctrico | Ver abajo |

**Fallo del cargador.** Abre **Detalles** y anota el nombre y el código del fallo. Apaga el interruptor automático del cargador y luego desenchufa el coche. No toques un cable dañado. Si nada parece quemado, vuelve a encenderlo una sola vez. Si el fallo vuelve, déjalo apagado y llama a un electricista.

Para cualquier otra cosa (otra red Wi-Fi, una contraseña perdida, una actualización), consulta la [guía de configuración](installation.md).

## Valores enviados por HTTP

El cargador responde a cada mensaje. `{"accepted":true}` significa que tiene los valores. Si no:

| Respuesta | Qué hacer |
|---|---|
| `401` | El token es incorrecto, ha sido sustituido o revocado. Revisa la línea `Bearer`, o [crea un token nuevo](home-meter.md#el-token) |
| `403` | Usa la dirección IP del cargador en la dirección del remitente |
| `409` `inputs_changed` | Se guardaron ajustes mientras llegaba el mensaje. Envíalo otra vez con un valor actualizado |
| `400` | El mensaje no es una lista sencilla de campos y números: ni unidad, ni comillas alrededor de un número, ni hora |
| `422` con el nombre de un campo | Ese valor no está en **HTTP** en la página, está fuera de rango (mA en lugar de A, por ejemplo), o la autonomía está en la otra unidad |
| `503` | El cargador está ocupado, por ejemplo durante un restablecimiento. El siguiente mensaje bastará |

**La fila dice «El emisor no ha enviado ningún valor»:** el emisor envió `null`. Revisa su sensor. **«Todavía no se ha recibido nada del emisor.»:** no ha llegado nada desde el último inicio o guardado. Prueba con el [ejemplo de `curl`](home-meter.md#enviar-los-valores-por-http).

## ¿Por qué está limitada o pausada la carga?

El límite más bajo siempre gana. El mensaje de la pantalla Carga lo indica.

| Mensaje | Qué significa |
|---|---|
| **Detenida tras …, como pediste.** | Se ha alcanzado [el límite de esta carga](user-guide.md#parar-esta-carga-tras-un-tiempo-o-una-energía) |
| **Detenida en …, como pediste.** | Se ha alcanzado [el nivel de batería o la autonomía que elegiste](vehicle.md#parar-con-un-nivel-de-batería-o-una-autonomía) |
| **Esperando un nuevo valor del coche.** | [Nova para con el próximo valor nuevo del coche](vehicle.md#cuando-un-límite-no-para-o-para-tarde) |
| **Tu límite fija el máximo.** | Tú elegiste este límite. Súbelo si lo deseas |
| **Límite de la instalación** | El máximo fijado por el instalador |
| **El cable limita la carga a …** | Tu cable de carga no puede con más: [detección del cable](charger-settings.md#detección-del-cable) |
| **Cargador caliente: intensidad bajada a …** | [El cargador se protege del calor](#el-cargador-está-caliente) |
| **Límite del controlador** | El [máximo del controlador](charger-settings.md#las-tres-intensidades-máximas) |
| **Límite por la comunicación con el controlador** | Un límite de seguridad cuando Nova pierde el contacto con el controlador |
| **Acerca tu tarjeta para cargar.** | El cargador [pide una tarjeta](badges.md) |
| Un mensaje sobre el **sol** | Modo **Solar**: consulta [Carga solar](solar-charging.md#mensajes-en-la-pantalla-carga) |
| Un mensaje sobre la **programación**, una franja o un **objetivo** | Modo **Programado**: consulta [Carga programada](scheduled-charging.md) |
| Un mensaje sobre tu **casa** o tu **contador** | El [límite de la casa](load-shedding.md) protege tu interruptor general |
| **Fallo del cargador** | El cargador se ha detenido por seguridad. Consulta [la tabla de arriba](#si-algo-va-mal) |

Un distintivo de **avisos** en la parte superior de la pantalla Carga indica que algo necesita tu atención. Pulsa sobre él para leer más.

## Una actualización no funciona

Abre **Ajustes** > **Firmware**. La versión en uso solo cambia si la actualización se completó.

| Lo que dice la página | Qué hacer |
|---|---|
| **No se pueden buscar actualizaciones.** | Comprueba que tu teléfono o tu ordenador tienen internet. O envía el archivo de actualización |
| **El cargador no puede llegar a GitHub, o su conexión es demasiado lenta** | Comprueba que tu router tiene internet y que el Wi-Fi llega bien al cargador. O envía el archivo de actualización |
| **Esta versión aún no está lista. Vuelve a intentarlo en diez minutos.** | Espera diez minutos y vuelve a comprobarlo |
| **Hay una carga en curso** | Pulsa **Pausar** en la pantalla **Carga** y vuelve a intentarlo |
| **No hay ninguna actualización en curso. Vuelve a intentarlo.** | La petición no llegó al cargador. Vuelve a intentarlo |
| **La actualización no se ha completado** o **La descarga ha fallado** | Vuelve a intentarlo más tarde, o envía el archivo de actualización |

[Cómo actualizar](user-guide.md#actualizar-nova) · [Enviar un archivo](installation.md#actualizar-el-firmware)

## Un idioma no llega

[Cómo funcionan los idiomas](user-guide.md#elegir-tu-idioma)

| Lo que ves | Qué hacer |
|---|---|
| No hay botón de idioma arriba | Los botones solo aparecen cuando el cargador está en el Wi-Fi de tu casa y su red propia `nova-` está apagada. Si alguna vez pulsaste **English**, elige en **Ajustes** > **Idioma** |
| **El cargador no puede acceder a internet.** | Comprueba que tu router tiene internet. Justo después de arrancar el cargador, espera un minuto. Sin internet, se queda en inglés |
| **Vuelve a intentarlo después de la carga.** | MQTT está activado y el coche está cargando. Espera a que termine la carga, o pulsa **Pausar** y elige el idioma otra vez |
| **Quita antes un idioma.** | Una placa Wi-Fi de 4 MB conserva tres. Quita uno en **Ajustes** |
| **Demasiados intentos. Inténtalo más tarde.** | Puede que tengas que esperar hasta una hora |
| **El cargador está ocupado. Inténtalo de nuevo.** o **La descarga ha fallado.** | Espera unos minutos, y a que termine la actualización si hay una en curso. Luego vuelve a intentarlo |
| Algunos textos siguen en inglés tras una actualización | Abre la página cuando no haya ninguna carga en curso, con internet en el cargador |

## El cargador está caliente

Por encima de unos 65 °C en el interior, el cargador baja la intensidad por sí mismo, hasta 6 A si hace falta. La carga sigue, pero más despacio. La intensidad normal vuelve cuando se ha enfriado hasta unos 60 °C. Si se calienta todavía más, la carga se detiene con un fallo.

- Con sol directo o dentro de una caja cerrada, dale sombra y ventilación.
- Elegir un [límite de intensidad](user-guide.md#fijar-un-límite-de-carga) más bajo también reduce el calor.
- Si ocurre con tiempo fresco, o si notas olor a quemado o una marca en el cable o el enchufe, apaga el interruptor automático y llama a un electricista. Un cable mal apretado se calienta.

## La salud del cargador

**Ajustes** > **Estado del cargador** muestra **Salud del cargador**: cuántos fallos ha contado el cargador desde que se fabricó, y qué comprobaciones de seguridad están activadas.

| Contador | Qué cuenta |
|---|---|
| **Fugas de corriente detectadas** | La electricidad se ha escapado por un camino distinto del coche, y el cargador cortó la corriente |
| **Fallos de tierra** | El cargador no ha encontrado la conexión a tierra de la casa |
| **Fallos de relé pegado** | El interruptor interno del cargador no se abrió cuando debía |

Estos contadores nunca bajan por sí solos, y se detienen hacia 250. Un número antiguo no es un problema en sí: en algunos cargadores, un simple corte de luz añade un fallo de tierra. Fíjate en si un número **sube**. Si sube, llama a un electricista. En caso de relé pegado, apaga antes el interruptor automático.

**Una comprobación de seguridad está desactivada.** Una de las protecciones del cargador se desactivó en sus ajustes. Pregunta a tu instalador por qué, y pide que se vuelva a activar ([qué hace cada comprobación](charger-settings.md#seguridad)). El autotest del GFCI puede estar desactivado sin aviso: no hace falta cuando el circuito ya tiene su propio GFCI.

**Sin informar** significa que el cargador no tiene esta comprobación, o que Nova no puede saberlo.

## Límites de sesión y cortes de luz

**Para seguir cargando**, espera 30 segundos y luego pulsa **Reanudar sin límite** o pulsa brevemente el botón del cargador. También puedes fijar un límite nuevo. La carga se reanuda entonces, salvo que la hayas pausado.

Desenchufar, o elegir **Límite de carga** > **Esta carga** > **Quitar el límite**, quita el límite. Quitar un límite ya alcanzado puede reiniciar la carga. **Reanudar**, **Boost** o salir de **Apagado** también quitan un límite alcanzado.

Una pausa, un cambio de modo o un fallo dejan un límite activo hasta que se alcance.

**Tras un corte de luz o un reinicio**

- El límite sigue ahí. Un límite alcanzado se guarda al momento, y la carga se queda parada.
- Un límite que aún no se ha alcanzado puede volver a contar hasta 5 minutos de carga: el coche recibe entonces un poco más.
- Un límite fijado o quitado en los 30 segundos anteriores al corte puede perderse, o volver.
- Si cambiaste de coche durante el corte, el cargador no siempre puede saberlo.

**Cuando el siguiente coche no carga.** Normalmente basta con desenchufar. Tras un corte de luz o un reinicio, el cargador puede no haber visto salir el coche, por ejemplo cuando hay un temporizador de retardo en el propio cargador. Pulsa **Reanudar sin límite** o **Reanudar**.

## Programación tras un corte de luz

La carga puede superar el objetivo en hasta cinco minutos de carga. Si cambiaste de coche durante el corte y la carga siguió retenida, Nova puede seguir contando la energía del coche anterior. Comprueba el objetivo antes de subirlo o de iniciar un **Boost**.
