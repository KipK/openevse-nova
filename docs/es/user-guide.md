[English](../en/user-guide.md) · [Todas las guías](README.md)

# Cargar tu coche

## Volver a encontrar tu cargador

1. Conecta tu teléfono o tu ordenador al Wi-Fi de tu casa.
2. En tu navegador, abre la dirección que aparece en la [primera configuración](installation.md), por ejemplo `http://nova-a1b2c3.local`.
3. Guarda la página en marcadores o [instala Nova en tu teléfono](https-access.md).

Si el nombre `.local` no funciona, busca la dirección IP del cargador en la lista de dispositivos de tu router. Abre esa dirección, por ejemplo `http://192.168.1.50`.

## Cargar tu coche

Enchufa el coche y elige **Normal** en la pantalla **Carga**. La carga empieza sola cuando las condiciones lo permiten, salvo que hayas elegido [iniciar cada carga tú mismo](#iniciar-cada-carga-tú-mismo). Si antes habías pausado la carga, pulsa **Reanudar**.

Busca **Cargando ahora**. Si la pantalla pide una tarjeta, consulta [Cargar con tarjeta](badges.md). Si el coche espera o carga despacio, abre **Detalles** o consulta [la solución de problemas](troubleshooting.md).

## Modos de carga

| Quiero… | Modo |
|---|---|
| Cargar lo antes posible | **Normal** |
| Aprovechar la energía solar sobrante | [**Solar**](solar-charging.md) |
| Cargar a horas concretas | [**Programado**](scheduled-charging.md) |
| Que la carga siga parada incluso tras un corte de luz | **Apagado** |

**Solar** y **Programado** aparecen cuando los activas. ¿Sales pronto? Usa [**Boost**](scheduled-charging.md#necesito-el-coche-ya) en cualquiera de los dos modos. Para salir de **Apagado**, elige **Normal**.

## Pausar y reanudar

Pulsa **Pausar** y luego **Reanudar** cuando quieras. Una pulsación corta del botón del cargador hace lo mismo, salvo que el modo sea **Apagado**. Cambiar a **Solar** o a **Programado** también termina la pausa.

El cargador espera al menos 30 segundos después de una pausa. Pulsa **Seguir en pausa** durante la cuenta atrás **Se reanuda en** para que la carga no se reanude.

**Un reinicio o un corte de luz cancela una pausa.** El coche puede volver a cargar solo o esperar a **Reanudar**. Elige **Apagado** para que siga parado.

## Iniciar cada carga tú mismo

¿Prefieres que el coche espere hasta que tú lo digas? Abre **Ajustes** > **Coche** (con la contraseña de instalador), marca **Inicio manual** y pulsa **Guardar** justo debajo. Al principio está desactivado.

Ejemplo: enchufas el coche a las 18:00. La pantalla dice **Pulsa Iniciar para cargar.** Pulsas **Iniciar** y el coche carga hasta que lo desenchufes. La vez siguiente, vuelve a esperar.

- También puedes activar el interruptor **Charge enabled** (carga permitida) en [Home Assistant](home-assistant.md#aceptar-comandos), o pulsar brevemente el botón del cargador, en los cargadores donde ese botón pausa la carga. Si la carga se para otra vez enseguida, usa la página.
- Solo se aplica en el modo **Normal**. **Solar**, **Programado** y **Boost** no esperan a **Iniciar**. Un coche que solo espera al sol o a una franja espera a **Iniciar** si luego eliges **Normal**.
- Basta con un solo **Iniciar** hasta que desenchufes. **Tras un corte de luz, una carga ya iniciada continúa sola.** Un coche que aún no se ha iniciado sigue esperando.
- Si el [límite de la casa](load-shedding.md) retiene la carga, puedes pulsar **Iniciar** igualmente: la carga empieza cuando haya margen.
- Si el cargador no ve el coche, por ejemplo justo después de un corte de luz, **Iniciar** dura un minuto. Si la pantalla vuelve a pedirlo, pulsa de nuevo.
- Activar la opción no para una carga en curso.
- Donde [se exige una tarjeta](badges.md), la tarjeta hace de inicio.
- **No impide que otros carguen**: cualquiera que esté en tu Wi-Fi puede pulsar **Iniciar**.

## Fijar un límite de carga

Para cargar más despacio, abre **Límite de carga** (a la derecha, en un ordenador).

1. Elige **Permanente** o **Temporal**.
2. Fija la intensidad entre 6 A y el máximo de la instalación.
3. Para un límite temporal, elige una duración de entre 5 minutos y 24 horas.
4. Pulsa **Aplicar límite**.

Un límite temporal necesita el [reloj del cargador](scheduled-charging.md#hora-y-zona-horaria). Cuando se acaba el tiempo o pulsas **Quitar el límite**, vuelve a aplicarse el límite permanente.

## Parar esta carga tras un tiempo o una energía

Para añadir 10 kWh o cargar dos horas solo esta vez, sigue estos pasos.

1. Abre **Límite de carga** > **Esta carga**.
2. Elige **Energía** (de 1 a 200 kWh) o **Duración** (de 5 minutos a 24 horas).
3. Fija la cantidad y pulsa **Aplicar límite**.

La cuenta empieza ahora o, si el coche está desenchufado, cuando lo vuelvas a enchufar. Las pausas no cuentan. El coche puede parar antes.

Cuando llegues al límite, espera 30 segundos antes de pulsar **Reanudar sin límite**. Normalmente, desenchufar quita el límite. [¿Qué pasa tras un corte de luz?](troubleshooting.md#límites-de-sesión-y-cortes-de-luz)

Si Nova recibe los valores de tu coche, también puedes elegir **Batería** o **Autonomía**, por ejemplo para parar al 80 %: consulta [La batería de mi coche](vehicle.md).

Cualquiera que esté en tu Wi-Fi puede iniciar la carga (salvo que [se exija una tarjeta](badges.md) para ello), pararla y cambiar este límite. Nunca confíes en él para la seguridad eléctrica.

## La pantalla Carga

![La pantalla Carga: potencia en un bloque verde lleno con la batería del coche, máximo permitido, batería, energía, tiempo, modo y el botón Pausar](../images/en/charging.png)

La parte de arriba de la pantalla indica lo que pasa, por ejemplo **Ningún coche conectado**, **Coche conectado**, **Cargando ahora** o **Carga en pausa**. En los demás casos, una etiqueta, **Conectado** o **Desconectado**, informa sobre el coche.

Durante una carga, este bloque se llena como un medidor: con la batería de tu coche, o si no, con lo que ya ha usado un límite de carga. La línea discontinua marca el nivel de batería en el que se detiene la carga. Sin ninguno de los dos, el bloque es de un solo color.

| En la pantalla | Qué significa |
|---|---|
| **kW** y **A** | a qué velocidad carga el coche, y la intensidad que toma |
| **Máximo permitido** | la intensidad más alta que el coche puede tomar ahora mismo |
| **Límite elegido** | el límite que has elegido |
| **Batería** o **Autonomía** | el valor de tu coche, si [Nova lo recibe](vehicle.md) |
| **Energía de esta carga** | la energía entregada desde que se enchufó el coche |
| **Tiempo de carga** | el tiempo cargando desde que se enchufó el coche |

**Detalles** muestra todos los límites y lo que bloquea la carga. Un valor en gris es antiguo. El controlador informa de la intensidad de un cable desmontable solo cuando es inferior a su propio máximo; si no, Nova muestra, por ejemplo, **32 A o más**.

## La luz del cargador

Algunos cargadores tienen una luz de color en su placa Wi-Fi; otros no. El color indica lo que hace el cargador.

| Color | Significado |
|---|---|
| **Verde** | ningún coche enchufado |
| **Amarillo** | coche enchufado, sin cargar |
| **Verde azulado** (turquesa) | cargando |
| **Violeta** | en pausa, en **Apagado**, o esperando tu confirmación: tarjeta, **Iniciar**, programación. Con o sin coche |
| **Rojo** | fallo: consulta [la solución de problemas](troubleshooting.md#si-algo-va-mal) |
| **Blanco** | estado aún desconocido, por ejemplo justo tras arrancar, o comunicación perdida dentro del cargador |

- **Fija**: el cargador está en el Wi-Fi de tu casa.
- **Parpadeo lento**: el Wi-Fi propio del cargador está encendido, por ejemplo durante la configuración.
- **Parpadeo rápido**: el cargador se está conectando al Wi-Fi de tu casa.
- **Uno, dos o tres destellos** cada 2 segundos: alguien usa [el botón de la placa Wi-Fi](installation.md#el-botón-de-la-placa-wi-fi).
- Un fallo siempre aparece en rojo fijo.

Al encender, la luz muestra rojo, verde y azul por turnos: es una prueba.

Cuando nada cambia, la luz descansa: tras 1 minuto se atenúa, salvo que hayas elegido otra cosa. Un cambio, un aviso, un fallo, o un coche que se enchufa o se desenchufa, la vuelven a encender; el rojo sigue encendido durante un fallo. Una pulsación corta del botón del cargador también puede despertarla, pero **también pausa o reanuda la carga** (salvo en **Apagado**).

Para cambiar el brillo y el tiempo antes del reposo, abre **Ajustes** > **Luz y pantalla**. Pide la [contraseña de instalador](installation.md#la-contraseña-de-instalador), salvo que la página ya esté desbloqueada.

**La luz no es una señal de seguridad.** Su color nunca te indica que un cable o un enchufe se puedan tocar sin riesgo.

## La pantalla del cargador

Si tu cargador tiene una pantalla de dos líneas, Nova puede escribir en ella, en inglés, francés, español, alemán, checo, neerlandés, italiano, portugués o húngaro, sin tildes. No se descarga nada. La pantalla no puede mostrar chino, japonés ni coreano. Hace falta un controlador de la versión 8.2.3 o posterior: consulta **Firmware del controlador** en **Ajustes** > **Estado del cargador**.

Abre **Ajustes** > **Luz y pantalla**, elige un idioma en **Texto de la pantalla**, por ejemplo **English**, y pulsa **Guardar** justo debajo. El idioma de tu página aparece primero en la lista, cuando la pantalla puede mostrarlo. Esta elección es solo para la pantalla. La opción **El propio cargador** devuelve la pantalla al cargador.

La primera línea indica lo que hace el cargador y la intensidad. La segunda muestra por turnos la energía de esta carga, el próximo inicio o fin programado, y la dirección de la página de Nova. Por ejemplo, durante una carga:

    Charging  15.8 A
    Session 12.4 kWh

- La pantalla toma el color de la luz, sin parpadear. Se apaga tras el tiempo de reposo, pero sigue encendida durante una carga. Para mantenerla siempre encendida, desmarca **Apagar la pantalla en reposo**.
- **Un fallo siempre lo muestra el propio cargador**, sea cual sea tu elección.
- Si Nova se detiene o pierde el contacto con el cargador, el último texto y el último color pueden quedarse en la pantalla. En ese caso no te fíes de ellos; apagar y volver a encender el cargador con su interruptor automático los borra.

Con el texto propio del cargador, una pausa con un coche enchufado aparece en blanco en la pantalla, mientras la luz es violeta.

## Energía

La pantalla Carga muestra la energía y el tiempo de carga desde que se enchufó el coche. Las cifras se mantienen tras desenchufar, hasta que se enchufe el siguiente coche.

El total desde que empezó a contar el contador está en **Ajustes** > **Estado del cargador**, en **Energía total**.

La energía es una estimación. Tu coche puede mostrar un poco menos por las pérdidas de la carga.

Para cambiar el tema, abre [Ajustes](installation.md#ajustes).

## Historial

La pestaña **Historial** muestra tus últimas 50 cargas, la más reciente primero: cuándo enchufaste el coche, la energía entregada y el tiempo de carga, sin las pausas. Una carga aparece al desenchufar. Por ejemplo:

    4/5/27, 01:30    12,4 kWh    2:05:10

El 4 de mayo de 2027 a la 1:30 de la madrugada enchufaste el coche; el coche tomó 12,4 kWh en 2 horas y 5 minutos de carga.

![La pestaña Historial: una línea por carga, con la fecha, la energía y el tiempo](../images/en/history.png)

- **Las cargas de menos de 0,1 kWh no se guardan**, para que un enchufe defectuoso que se conecta y desconecta no llene la lista.
- **Fecha desconocida**: Nova nunca supo la hora antes de que acabara la carga, por ejemplo porque tu router estuvo apagado tras un corte de luz. La carga en curso durante la actualización que trajo el Historial tampoco tiene fecha.
- **Tras un corte de luz**, se pierden como mucho los últimos 5 minutos de cómputo. Una carga que acabó justo antes del corte puede faltar en la lista o mostrar un poco menos de energía.
- **Cualquiera de tu red doméstica puede leer la lista**, sin contraseña.
- **Solo un restablecimiento de fábrica la borra.** Poner el contador de energía a cero no la borra.

## Elegir tu idioma

La página está en inglés. Puedes añadir francés, español, alemán, checo, neerlandés, italiano, portugués, húngaro, chino (simplificado), japonés o coreano.

**Desde la parte superior de la página.** Si el idioma de tu teléfono es uno de estos y el cargador aún no lo tiene, aparecen arriba dos botones, por ejemplo **Español** y **English**. Pulsa **Español**: el cargador descarga el español y luego la página cambia. Pulsa **English** para quedarte en inglés: los botones no vuelven a aparecer en este navegador.

**Desde Ajustes.** Abre **Ajustes** y elige en **Idioma**. Para quitar un idioma, pulsa **Quitar** seguido de su nombre, justo debajo, por ejemplo **Quitar Deutsch**.

- Basta una descarga para toda la casa. Cada teléfono u ordenador guarda su propia elección.
- Si la placa Wi-Fi tiene 4 MB de memoria, el cargador conserva **tres** idiomas añadidos. Para añadir un cuarto, quita antes uno. Con 16 MB, conserva **todos**.
- No hace falta contraseña: cualquiera que esté en tu Wi-Fi puede añadir o quitar un idioma.
- El cargador necesita internet, y también la hora, que obtiene de internet. Sin internet, de momento se queda en inglés.
- **Con MQTT activado**, añade un idioma entre dos cargas, no durante una. MQTT se detiene 30 segundos como máximo y vuelve solo.
- Tus idiomas se conservan tras una actualización. La primera página que abras en un idioma lo pone al día, cuando no hay ninguna carga en curso. Hasta entonces, los textos nuevos están en inglés.

**¿Tu página estaba en francés y ahora está en inglés?** Una versión de desarrollo anterior traía el francés incorporado. Pulsa una vez **Français** arriba.

Las ventanas de ayuda «?» y estas guías existen en todos estos idiomas. Las imágenes muestran la página en inglés. ¿Tienes un problema? Consulta [Un idioma no llega](troubleshooting.md#un-idioma-no-llega).

## Actualizar Nova

Tu cargador puede descargar por sí mismo una versión publicada de Nova: es la **Actualización en línea**. El cargador y tu teléfono u ordenador necesitan internet. (La **Actualización manual**, justo debajo en la página, sirve para [enviar el archivo tú mismo](installation.md#actualizar-el-firmware).)

1. Abre **Ajustes** > **Firmware** y desbloquea la página si te lo pide.
2. En **Actualización en línea**, en **Versiones**, deja el canal que aparece, o [elige otro](#qué-canal).
3. Pulsa **Buscar actualizaciones**. La página muestra **Versión** con un enlace **Novedades**, o dice **No hay otra versión en este canal.**
4. Pulsa **Instalar** (el botón muestra la versión). Una ventana te pide confirmar, con la contraseña de instalador otra vez, salvo que la página ya esté desbloqueada.

La descarga tarda unos minutos. **La carga espera durante la actualización**, así que planifícala para cuando el coche pueda esperar. Si el coche está cargando, pulsa antes **Pausar**.

Puedes cerrar la página: el cargador sigue solo. Vuelve a abrirla para ver el progreso. Al final, el cargador se reinicia y muestra la nueva versión en **Versión en uso**. Tus ajustes se conservan, y si la nueva versión no arranca bien, vuelve la anterior.

### ¿Qué canal?

| Canal | Qué recibes | Para quién |
|---|---|---|
| **Estable** | Las versiones terminadas, por ejemplo `v1.2.0` | Todos. **Si tienes dudas, elige este** |
| **Beta** | La próxima versión antes de terminarla, por ejemplo `v1.3.0-beta.2` | Quieres probarla pronto e informar de los problemas |
| **De desarrollo** | Los últimos cambios, identificados por 7 caracteres, por ejemplo `1a2b3c4`. Puede cambiar cada día | Ayudas a probar una corrección, por ejemplo |

Beta y De desarrollo son **versiones de prueba**, probadas poco o nada en un cargador real: la página lo indica. Una versión de desarrollo puede no haber superado ni siquiera todas las pruebas automáticas. Un canal puede estar vacío: la página dice entonces **No hay otra versión en este canal.**

La página no recuerda tu elección: empieza en el canal de la versión que está en uso. Tras instalar una versión estable, vuelve a **Estable**; para la próxima beta, elige **Beta** otra vez.

### Antes de instalar una versión anterior

La página indica **Esta versión puede ser más antigua** cuando no puede saber si la versión es más nueva. Siempre ocurre con una versión de desarrollo.

1. **Descarga primero los ajustes**: **Ajustes** > **Firmware**, **Archivo de ajustes**, [Descargar los ajustes](installation.md#guardar-y-restaurar-los-ajustes). Una versión anterior puede rechazar este archivo: solo es seguro que podrás usarlo cuando hayas vuelto a la versión más nueva.
2. Tras la instalación, **revisa tus límites y protecciones**. Una versión anterior ignora, sin avisar, los ajustes que no conoce.
3. **Si Nova se queda en Apagado o rechaza tu contraseña**, apaga el cargador y vuelve a encenderlo con su interruptor automático: vuelve la versión nueva. Regresa con su propio modo, por ejemplo **Normal**, y puede empezar a cargar. Para que siga parado, vuelve a pulsar **Apagado** antes de apagar el cargador, o desenchufa el coche. Si la versión nueva no vuelve, instálala de nuevo desde esta página. Nunca uses para eso el [botón de restablecimiento de la placa Wi-Fi](installation.md#el-botón-de-la-placa-wi-fi): borra tus ajustes.

**¿Sin internet o con una conexión lenta?** Usa la **Actualización manual**: puedes [enviar el archivo de actualización](installation.md#actualizar-el-firmware) desde tu teléfono u ordenador. Las versiones publicadas están en la [página de versiones](https://github.com/KipK/openevse-nova/releases) del proyecto. Por ejemplo, descarga el archivo en casa y luego envíalo a través del Wi-Fi propio del cargador.

## Si algo va mal

[Busca tu mensaje y lo que debes hacer](troubleshooting.md).
