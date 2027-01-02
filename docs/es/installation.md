[English](../en/installation.md) · [Todas las guías](README.md)

# Configurar y mantener tu cargador

[Antes de instalar](#antes-de-instalar-nova) · [Primera configuración](#primera-configuración) · [Actualizaciones](#actualizar-el-firmware) · [Contraseña perdida](#perdiste-la-contraseña-de-instalador) · [Botón de la placa Wi-Fi](#el-botón-de-la-placa-wi-fi)

> Un electricista cualificado hace la instalación eléctrica. La **intensidad máxima** fijada en Nova debe coincidir con el circuito: un valor demasiado alto puede calentar el cableado.

## Antes de instalar Nova

¿Tu cargador sigue con el firmware original? Sigue [Cambiar a Nova](switch-to-nova.md).

¿Una placa nueva, o un cargador que ya no responde? Sigue [Instalar Nova por USB](install-usb.md): una página del sitio de Nova lo instala desde tu navegador, sin descargar ningún archivo.

Tu cargador tiene dos programas: Nova, y el del **controlador**, la placa que se encarga de la seguridad eléctrica. Nova necesita un controlador de **versión 8.2.3 o posterior**. Si el tuyo es más antiguo, pide que lo actualicen antes: Nova no puede hacerlo. Una vez que Nova funciona, la versión aparece en **Firmware del controlador**, en **Ajustes** > **Estado del cargador**, con un aviso si es demasiado antigua.

Con una versión anterior, la carga puede quedar bloqueada. O, tras un corte de corriente, puede empezar antes de que Nova aplique tus ajustes: tarjeta, programación, límite de intensidad.

Si un cargador antiguo arranca la carga sola con un temporizador configurado en su propia pantalla, desactiva ese temporizador. Usa en su lugar la [programación](scheduled-charging.md) de Nova.

## Primera configuración

Necesitas el cargador con corriente, un teléfono o un ordenador, y el nombre y la contraseña del Wi-Fi de casa.

Un cargador nuevo muestra la configuración **en inglés**. Los pasos de abajo dan los textos que aparecen, con su significado entre paréntesis. Una vez que el cargador está en el Wi-Fi de casa, la primera página que abras allí ofrece [tu idioma](user-guide.md#elegir-tu-idioma).

1. En la lista de redes Wi-Fi de tu teléfono, elige la red llamada `nova-` seguida de seis caracteres, por ejemplo `nova-a1b2c3`. Su contraseña es `openevse`. Es el Wi-Fi propio del cargador, llamado **punto de acceso**.
2. A menudo se abre una página sola. Pulsa **Open in browser** (abrir en el navegador) o **Continue here** (continuar aquí). Si no se abre nada, escribe `http://192.168.4.1` en tu navegador.
3. Pulsa **Start setup** (empezar la configuración).
4. **Create the installer password** (crear la contraseña de instalador): de 6 a 32 caracteres, sin tildes. Anótala: [una contraseña perdida es difícil de recuperar](#perdiste-la-contraseña-de-instalador).
5. **Access-point password** (contraseña del punto de acceso): para sustituir `openevse`, escribe tu propia contraseña de al menos 8 caracteres y pulsa **Confirm password change** (confirmar el cambio de contraseña). O pulsa **Skip this step** (saltar este paso).
6. **Installer maximum** (máximo de instalador): fija **Maximum current of the circuit** (intensidad máxima del circuito), por ejemplo 16 A. Elige **Single-phase** (monofásico) o **Three-phase** (trifásico) en **Phase count** (número de fases). Si tienes dudas, pregunta al electricista. Marca **I confirm commissioning.** (confirmo la puesta en servicio) y pulsa **Save** (guardar).

   Si hay un coche enchufado, la carga puede empezar unos 60 segundos después.

7. **Connect to Wi-Fi** (conectar al Wi-Fi): pulsa **Scan** (buscar redes), elige la red de casa, escribe su contraseña y pulsa **Connect** (conectar). Para usar el cargador sin el Wi-Fi de casa, pulsa **Skip this step** (saltar este paso): entonces solo llegas a él por su propio Wi-Fi.
8. Anota las dos direcciones que aparecen. Luego pulsa **Finish: switch off the setup network and open Nova on my network** (terminar: apagar la red de configuración y abrir Nova en mi red).
9. Si la página no vuelve sola, conecta tu teléfono al Wi-Fi de casa y abre una de las dos direcciones.

![El paso en que se fija la intensidad máxima y se elige el número de fases](../images/en/setup.png)

## La contraseña de instalador

Protege los ajustes. Escríbela y pulsa **Desbloquear**. Recargar la página te mantiene desbloqueado; una pestaña nueva la vuelve a pedir. Las páginas se bloquean solas tras 10 minutos sin uso, y tras una hora en cualquier caso. Toca el candado de arriba de la página (**Bloquear**) cuando termines, sobre todo en un dispositivo compartido. Tras 5 contraseñas incorrectas, debes esperar, cada vez más.

## Elegir qué páginas piden la contraseña

Al principio, todas las páginas de ajustes piden la contraseña, salvo **Programación**. Para cambiarlo, abre **Ajustes** > **Acceso**, desmarca la página en **Páginas protegidas**, escribe la contraseña de instalador y pulsa **Guardar**. **Acceso**, **Instalación eléctrica** y **Seguridad** piden siempre la contraseña.

Por ejemplo, deja **Solar** sin contraseña para que todos en casa puedan activar la función solar y cambiar sus ajustes sin contraseña. Elegir el modo **Solar** en la pantalla **Carga** nunca la necesita.

**Cualquiera puede usar una página sin contraseña**: cada dispositivo de tu Wi-Fi de casa o del Wi-Fi propio del cargador, y cualquiera de internet si hiciste Nova accesible desde allí. Antes de quitar la contraseña a una página:

- **Límite de la casa**, **Solar**, **Medidas**, **MQTT**: valores incorrectos pueden impedir que el límite de la casa proteja tu interruptor general.
- **Contador de energía**: cualquiera puede poner el total a cero, para siempre, o cambiar el [calibrado de la intensidad](charger-settings.md#calibrado-de-la-intensidad), y valores incorrectos pueden impedir que el límite de la casa y la comprobación de sobreintensidad protejan.
- **Red**: alguien puede conectar el cargador a otra red. Una máquina allí que tenga la dirección de tu broker MQTT recibe entonces su contraseña.
- **Firmware**: cualquiera puede [reiniciar el controlador](charger-settings.md#reiniciar-el-controlador), y se puede instalar cualquier firmware. Puede cambiarlo todo, incluidos los límites eléctricos y las comprobaciones de seguridad, leer tus contraseñas de Wi-Fi y MQTT, y quedarse aunque vuelvas a proteger la página.
- **El Wi-Fi propio del cargador también cuenta.** Arranca solo cuando se corta el Wi-Fi de casa, y cualquiera puede encontrar su contraseña de fábrica, `openevse`. Cámbiala primero, en **Red**.

Un restablecimiento de fábrica desde la página siempre pide la contraseña.

Un contador o una domótica que envía valores por HTTP no necesita contraseña, pero sí un [token](home-meter.md#el-token), creado en **Ajustes** > **Acceso**.

## Actualizar el firmware

El firmware es el propio Nova. La forma más sencilla es dejar que [el cargador lo descargue](user-guide.md#actualizar-nova) (**Actualización en línea**). Para enviarlo tú (**Actualización manual**), necesitas el **archivo de actualización** de la placa Wi-Fi de tu cargador. Las versiones publicadas están en la [página de versiones](https://github.com/KipK/openevse-nova/releases) del proyecto: toma `nova-esp32-vX.Y.Z.bin`, donde `vX.Y.Z` es la versión. Es el mismo archivo para todas las placas. Los archivos con `usb` en su nombre no son para esta página. **Instala solo archivos de Nova, de una fuente en la que confíes.** Nova comprueba el archivo, pero no verifica la firma de quien lo publica. Otro firmware puede ignorar tu intensidad máxima.

1. Si el coche está cargando, pulsa **Pausar**.
2. Abre **Ajustes** > **Firmware**. Desbloquea la página si está protegida.
3. En **Actualización manual**, elige el archivo en **Imagen del firmware**.
4. Pulsa **Revisar la instalación**. En la ventana que se abre, escribe de nuevo la contraseña de instalador si la página está protegida, y luego pulsa **Instalar firmware**.
5. Espera a que Nova se reinicie. No cortes la corriente.

Tus ajustes se conservan. Si la nueva versión no arranca bien, el cargador vuelve a la anterior y muestra **Actualización fallida. Sigue funcionando la versión anterior.**

Para volver al firmware original del cargador, consulta [Volver al firmware original](switch-to-nova.md#volver-al-firmware-original).

## Guardar y restaurar los ajustes

En **Ajustes** > **Firmware**, **Archivo de ajustes**, puedes guardar tus ajustes en un archivo de tu teléfono o ordenador, por ejemplo antes de cambiar la placa Wi-Fi.

**En el archivo**: la programación, el límite de la casa, la solar, las medidas, el coche, la luz, el texto de la pantalla, las opciones de despertar y tu límite de intensidad. **No está en él**: las contraseñas, el token, la red, el broker MQTT, las tarjetas, las páginas abiertas sin contraseña, los ajustes del controlador, el total de energía y el historial. Guarda el archivo solo para ti de todos modos: describe tu casa.

**Para guardar**, pulsa **Descargar los ajustes**.

**Para restaurar**:

1. En una placa nueva, haz primero [la primera configuración](#primera-configuración), con la misma intensidad máxima, las mismas fases y la misma tensión. Si cambiaste la tensión, reinicia Nova. Si usas MQTT, configura también el broker.
2. Elige **Apagado** en la pantalla **Carga**.
3. En **Ajustes** > **Firmware**, elige el archivo. Todavía no se cambia nada: la página lista lo que cambiaría, por ejemplo `power_limit_w: 9000 → 6000`. Si no hay diferencias, lo indica y no hay botón **Restaurar**.
4. Lee la lista, sobre todo el límite de la casa y las medidas, y luego pulsa **Restaurar**. Quédate en la página hasta que diga que los ajustes están restaurados.
5. Si tu contador envía sus valores por HTTP, crea un token en **Ajustes** > **Acceso** y dáselo al emisor. Mira **Ajustes** > **Medidas**: los valores deben llegar y ser correctos. Si usas un [límite de potencia recibido](home-meter.md#límite-de-potencia-recibido), envíalo de nuevo: hasta entonces, solo se aplica tu propio límite. **Límite de potencia aplicado**, bajo **Límite de la casa**, lo muestra.
6. Elige el modo de nuevo en la pantalla **Carga**.

**Si la restauración se detiene a mitad**, la página indica en qué ajuste. Lo enviado antes se conserva, y el resto queda como estaba. Comprueba que el cargador sigue en **Apagado**, corrige lo que diga el mensaje y luego elige el archivo de nuevo: solo se envía lo que falta.

## Empezar de nuevo

Si conoces la contraseña, **Restablecer de fábrica**, en la página **Firmware** bajo **Reinicio y restablecimiento**, borra todos los ajustes, contraseñas y tarjetas, el total de energía y el [historial](user-guide.md#historial). Te piden la contraseña y escribir `factory-reset`. Los idiomas añadidos se mantienen. Luego haz [la primera configuración](#primera-configuración) de nuevo. Si la pantalla **Carga** muestra entonces una pausa, pulsa **Reanudar**.

## Perdiste la contraseña de instalador

No hay forma de leerla ni cambiarla desde la página, y las páginas sin contraseña no ayudan: **Acceso** sigue pidiendo la contraseña. Tienes que borrar el cargador con [el botón de su placa Wi-Fi](#el-botón-de-la-placa-wi-fi), y luego hacer [la primera configuración](#primera-configuración) de nuevo. Se pierden todos los ajustes.

El mismo botón sirve si Nova dice que las credenciales de instalador son ilegibles. Pero si Nova muestra además **Almacenamiento de solo lectura**, no abras el cargador para ello: el botón no puede borrar nada. En ese caso, o si el botón no funciona, la placa Wi-Fi debe conectarse a un ordenador por USB, borrarse, y [volver a instalar Nova](install-usb.md).

## El botón de la placa Wi-Fi

La placa Wi-Fi tiene su propio botón pequeño, a menudo marcado `BOOT` o `GPIO0`. No es el botón de la parte delantera del cargador.

> **Peligro: tensión de red.** Este botón está dentro del cargador, que hay que abrir: déjaselo a un electricista cualificado. Solo funciona con el cargador encendido, así que las partes con tensión están al alcance.

La luz de color de la placa parpadea para guiarte. Si [Nova escribe en la pantalla del cargador](user-guide.md#la-pantalla-del-cargador), también indica qué hacer.

### Activar el Wi-Fi propio del cargador

Por ejemplo, cambiaste de router y el cargador ya no está en tu red.

1. Mantén pulsado el botón unos 3 segundos: la luz da **un parpadeo** cada 2 segundos.
2. Suéltalo. La red `nova-` aparece en unos segundos y se mantiene 5 minutos. El Wi-Fi de casa puede cortarse un momento.
3. Conéctate a ella, abre `http://192.168.4.1`, y luego **Ajustes** > **Red**.

No se borra nada, y las contraseñas siguen iguales. Durante estos 5 minutos, cualquiera cerca que conozca la contraseña de este Wi-Fi puede usar las [páginas sin contraseña](#elegir-qué-páginas-piden-la-contraseña).

### Borrar todo

Esto borra para siempre todos los ajustes, contraseñas y tarjetas, el total de energía y el historial. El cargador no necesita su contraseña para esto. También funciona con una placa sacada del cargador, alimentada sin su controlador.

1. Desenchufa el coche.
2. Mantén pulsado el botón unos 12 segundos, hasta que la luz dé **dos parpadeos** cada 2 segundos, y suéltalo. Todavía no se borra nada.
3. La luz da **tres parpadeos**. En 10 segundos, mantén pulsado el botón de nuevo 3 segundos, y suéltalo. Para cancelar, no hagas nada.
4. No vuelvas a tocar el botón hasta que el cargador se haya reiniciado.
5. Haz [la primera configuración](#primera-configuración) **enseguida**: hasta entonces, el Wi-Fi del cargador tiene su contraseña de fábrica, `openevse`, y cualquiera cerca puede elegir la contraseña de instalador.
6. Si la pantalla **Carga** muestra entonces una pausa, pulsa **Reanudar** antes de la primera carga.

Si el cargador no se ha reiniciado tras 2 minutos, apágalo y enciéndelo en su interruptor automático. Si entonces pide la primera configuración, se borró. Si no, lo ha rechazado: había un coche enchufado, se mostraba un fallo, una actualización estaba en marcha, el almacenamiento era de solo lectura, o el controlador no respondió. Puede quedar entonces en **Apagado**: elige el modo de nuevo, y empieza de nuevo sin coche. Si sigue rechazándolo, solo queda el método USB de arriba.

## Si algo va mal

| Lo que ves | Causa probable | Qué hacer |
|---|---|---|
| La red Wi-Fi `nova-` vuelve a aparecer | El cargador no llega al Wi-Fi de casa durante más de un minuto | Revisa el router. Para cambiar de red, conéctate a `nova-`, abre `http://192.168.4.1`, y luego **Ajustes** > **Red** |
| El cargador no está en tu red y `nova-` no aparece | El cargador está en otra red, o no se encuentra | Activa su propio Wi-Fi con [el botón de la placa Wi-Fi](#activar-el-wi-fi-propio-del-cargador) |
| Solo un error con `origin_rejected` | Usas un nombre que Nova no conoce | Abre Nova con su dirección IP, añade el nombre en **Ajustes** > **Red** > **Nombres de host adicionales**, y reinicia |
| **Ajustes de instalador ilegibles** | Los ajustes guardados están dañados | Vuelve a fijar la intensidad máxima del circuito |

Para los problemas del día a día, consulta la [guía de solución de problemas](troubleshooting.md).

## Ajustes

![La pantalla Ajustes](../images/en/settings.png)

| En la pantalla Ajustes | Lo que hay allí | Pide la contraseña |
|---|---|---|
| **Estado del cargador** | energía total, temperatura, [estado del cargador](troubleshooting.md#la-salud-del-cargador), red, versiones, avisos | no |
| **Preferencias** (en la propia pantalla) | **Idioma** ([añadir o quitar uno](user-guide.md#elegir-tu-idioma)) y **Tema**: **Automático**, **Claro** u **Oscuro** | no |
| **Carga** > **Programación** | [cargar a las horas que elijas](scheduled-charging.md) | no, al principio |
| **Carga** > **Solar** | [cargar con tu excedente solar](solar-charging.md) | sí, al principio |
| **Carga** > **Límite de la casa** | [proteger tu interruptor general](load-shedding.md) | sí, al principio |
| **Carga** > **Coche** | [la batería y la autonomía de tu coche](vehicle.md) | sí, al principio |
| **Conexiones** > **Red** | Wi-Fi de casa, contraseña del punto de acceso, nombre del cargador (**Nombre de host**), **Servidor de hora (SNTP)**; **Nombres de host adicionales** | sí, al principio; siempre para los nombres adicionales |
| **Conexiones** > **MQTT** y **Medidas** | [el contador de tu casa](home-meter.md) | sí, al principio |
| **Cargador** > **Instalación eléctrica** | [las tres intensidades máximas, nivel de tensión, detección del cable](charger-settings.md), **Número de fases**, **Tensión por fase** (230 V en Europa, 240 V en Estados Unidos) | siempre |
| **Cargador** > **Seguridad** | [las comprobaciones de seguridad del cargador y los contadores de fallos](charger-settings.md#seguridad) | siempre |
| **Cargador** > **Contador de energía** | total de energía; **Importar el total del controlador** toma lo que el cargador había contado antes; **Poner el contador a cero** lo pone a cero, para siempre; [calibrado de la intensidad](charger-settings.md#calibrado-de-la-intensidad) | sí, al principio |
| **Cargador** > **Luz y pantalla** | [brillo de la luz del cargador](user-guide.md#la-luz-del-cargador) y su reposo, [texto de la pantalla](user-guide.md#la-pantalla-del-cargador) y [su tipo](charger-settings.md#tipo-de-pantalla) | sí, al principio |
| **Cargador** > **Firmware** | versiones, [actualización](#actualizar-el-firmware), [reiniciar el controlador](charger-settings.md#reiniciar-el-controlador), **Reiniciar Nova**, **Restablecer de fábrica**, [archivo de ajustes](#guardar-y-restaurar-los-ajustes) (siempre pide la contraseña) | sí, al principio |
| **Cargador** > **Acceso** | contraseña de instalador, [qué páginas la piden](#elegir-qué-páginas-piden-la-contraseña) | siempre |

La tensión, los nombres y el servidor de hora se aplican tras un reinicio: **Reiniciar Nova** está en la misma página.

**Desarrollador** no hace falta para usar el cargador. La contraseña es la [contraseña de instalador](#la-contraseña-de-instalador).
