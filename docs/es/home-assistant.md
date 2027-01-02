[English](../en/home-assistant.md) · [Todas las guías](README.md)

# Nova en Home Assistant

Home Assistant puede mostrar tu cargador, y controlarlo si lo permites. No se añade nada hasta que lo actives.

Esta página trata de mostrar el cargador en Home Assistant. Para enviarle solo valores del contador o del coche sin MQTT, consulta [Enviar los valores por HTTP](home-meter.md#enviar-los-valores-por-http).

## Activarlo

Necesitas Home Assistant con su integración **MQTT**, y Nova [conectado al mismo broker](home-meter.md#conectar-al-broker).

1. En Nova, abre **Ajustes** > **MQTT** con la contraseña de instalador.
2. Marca **Home Assistant** y pulsa **Guardar**.
3. En 30 segundos, Home Assistant muestra un dispositivo nuevo en **Configuración** > **Dispositivos y servicios** > **MQTT**. Tiene el nombre de tu cargador.

Para controlar el cargador desde Home Assistant, marca también **Aceptar comandos**. **Cualquiera que pueda publicar en el broker puede entonces controlar la carga.** Mantén el broker en tu red doméstica, con contraseña. También puedes [cifrar la conexión](home-meter.md#cifrar-la-conexión).

Con el límite de la casa o la carga solar activados, lee [esto](#antes-de-cambiar-una-opción) antes de guardar.

## La tarjeta para tu panel

[**OpenEVSE Nova Card**](https://github.com/KipK/openevse-nova-card) muestra tu cargador y lo controla desde un panel: estado, potencia, límite de intensidad, modo, Boost, límite de carga. Eliges el cargador, y la tarjeta encuentra el resto.

<img src="../images/home-assistant-card.png" alt="La tarjeta: carga solar a 2,5 kW, batería al 64 % con un límite del 80 %, control deslizante de intensidad, modo, pausa y Boost" width="320">

Necesitas Home Assistant 2026.11 o posterior, y una cuenta de administrador para instalarla.

1. En Home Assistant, abre **Configuración** > **Marketplace** > **Añadir desde enlace**.
2. Pega `https://github.com/KipK/openevse-nova-card`, añádela y luego instala **OpenEVSE Nova Card**.
3. Recarga la página. En tu panel, añade la tarjeta **OpenEVSE Nova** y elige tu cargador.

Sin **Aceptar comandos**, la tarjeta solo muestra datos. Para leerla, o si algo falla, consulta [la guía de la tarjeta](https://github.com/KipK/openevse-nova-card/blob/main/docs/en/guide.md).

## Qué aparece

Los nombres están en inglés, sea cual sea el idioma de Home Assistant. Cuando el cargador no tiene corriente o red, todos aparecen como no disponibles.

- **Carga**: Charge enabled, Status, Charging, Problem, Vehicle connected, Pause reason, Resumes in, Closed gates, Fault code, Controller link, Warnings, Current, Power, Voltage, Temperature, Session energy, Session charging time, Total energy, Wi-Fi signal.
- **Límites y modos**: Charging mode, Current limit, Temporary limit, Temporary limit left, Permitted current, Limited by, Installer maximum, Boost, Boost time, Session limit, Session energy limit, Session energy limit used, Session time limit, Session time limit used, Session limit reached.
- **Con la carga solar activada**: Solar state, Solar reason, Solar hold left, Solar current, Solar power for the car, Battery power.
- **Con el límite de la casa activado**: Load shedding state, Load shedding reason, Load shedding current, Load shedding power limit.
- **Con cualquiera de los dos**: Grid power.
- **Con [topics del coche](vehicle.md)**: Vehicle battery, Vehicle range, Vehicle charge time left, Vehicle charge limit, y los dos ajustes Session battery limit y Session range limit.
- **Cuando [se exige una tarjeta](badges.md)**: Badge access, Start without badge allowed. Nunca el nombre ni el número de una tarjeta.
- **Con la programación activada**: In a schedule slot, Schedule goal reached, Schedule goal, Next schedule change, Schedule slots. Las franjas se cambian en Nova, no en Home Assistant.

**Charge enabled** está desactivado cuando la carga está parada hasta que actúes: modo Apagado, una pausa, una parada por otra causa, un límite de esta carga ya alcanzado, o un coche [que espera Iniciar](user-guide.md#start-each-charge-yourself). Sigue activado mientras Nova solo espera, por ejemplo la programación o el sol.

**Current limit** es lo que elegiste. **Permitted current** es lo que Nova permite ahora, y **Limited by** indica el motivo. **Current** es lo que toma realmente el coche.

**Total energy** se puede añadir al panel de Energía.

## Un ejemplo: avisarte cuando para la carga

Crea una automatización nueva, ábrela como YAML y pega esto. Sustituye los dos ID de entidad por los tuyos: en la página del dispositivo, pulsa **Charging**, luego el engranaje, y copia el **ID de la entidad**. Haz lo mismo para **Session energy**. Sustituye `notify.mobile_app_my_phone` por tu teléfono.

```yaml
alias: Car stopped charging
triggers:
  - trigger: state
    entity_id: binary_sensor.nova_a1b2c3_charging
    from: "on"
    to: "off"
actions:
  - action: notify.mobile_app_my_phone
    data:
      message: >
        Charging stopped: {{ states('sensor.nova_a1b2c3_session_energy') }} kWh added.
```

## Aceptar comandos

Con **Aceptar comandos** marcado, también obtienes:

- **Charge enabled** pasa a ser un interruptor: apagado pausa, encendido reanuda. Si Nova se niega a reanudar, el interruptor queda apagado y **Command refused** indica el motivo. No uses una automatización que lo vuelva a encender una y otra vez: quitaría un límite de esta carga ya alcanzado, y la carga volvería a empezar. Si el cargador tiene un fallo, fíate de **Status**, no de este interruptor. Si el cargador exige una tarjeta, solo empieza a cargar si [iniciar sin tarjeta](badges.md#iniciar-sin-tarjeta) está permitido.
- Botones: **Boost until unplugged**, **Stop Boost**, **Clear session limit**.
- **Temporary limit command**: una intensidad en mA, un espacio, una duración en segundos (de 1 minuto a 24 horas). `8000 7200` significa 8 A durante 2 horas. `0` lo quita. El reloj del cargador debe estar ajustado. Este campo puede mostrar el último comando enviado, aunque se haya rechazado: lee el resultado en **Temporary limit** y **Temporary limit left**.
- **Command refused**: un evento que indica por qué no se aplicó un comando.

Cinco valores se convierten en ajustes que puedes cambiar: **Charging mode** (una lista), **Current limit** (de 6 A al máximo del instalador), **Boost time**, **Session energy limit** y **Session time limit**. Para los tres últimos, `0` significa ninguno. Si no, usa al menos 15 minutos para Boost, 1 kWh para la energía y 5 minutos para el tiempo. Si el máximo del instalador está por debajo de 6 A, **Current limit** no se puede cambiar.

Con los [topics del coche](vehicle.md), **Session battery limit** (%) y **Session range limit** (km o mi) paran la carga en ese valor. `0` significa ninguno. Un límite se rechaza mientras Nova no tenga el valor del coche. Marcar o desmarcar **Aceptar comandos** sustituye también estos dos.

Los límites de Nova y del instalador siguen aplicándose. Ningún ajuste del instalador se puede cambiar.

**Al marcar o desmarcar Aceptar comandos**, estos cinco y **Charge enabled** se sustituyen por entidades nuevas. Se pierden los nombres que les diste y las automatizaciones que los usan: revisa después tus automatizaciones. Así que decide pronto.

### Un límite temporal con dos deslizadores

Crea un script, ábrelo en YAML y pega esto. Sustituye el ID por el de tu entidad **Temporary limit command**, y `16` por tu máximo.

```yaml
alias: Nova temporary limit
fields:
  current:
    name: Current
    required: true
    default: 8
    selector:
      number: {min: 6, max: 16, step: 1, unit_of_measurement: A}
  duration:
    name: Duration
    required: true
    default: 60
    selector:
      number: {min: 5, max: 1440, step: 5, unit_of_measurement: min}
sequence:
  - action: text.set_value
    target:
      entity_id: text.nova_a1b2c3_temporary_limit_command
    data:
      value: "{{ (current | float * 1000) | int }} {{ (duration | float * 60) | int }}"
```

Al ejecutarlo, Home Assistant pide la intensidad y la duración.

## Buenas costumbres

- **Un comando puede perderse**, sin ningún mensaje, por ejemplo mientras se guardan los ajustes de **MQTT**. Comprueba **Status** tras un comando importante. Con una red mala, un comando también puede llegar hasta 45 segundos tarde.
- **[Añadir un idioma](user-guide.md#choose-your-language) detiene MQTT** 30 segundos como mucho. El cargador aparece como no disponible, y un comando enviado entonces se pierde.
- **No envíes el mismo límite de carga una y otra vez.** Cada vez, el recuento empieza de cero, así que el límite puede no alcanzarse nunca.
- **No cambies el modo ni el límite de intensidad todo el tiempo** (cada pocos segundos o minutos, todo el día). Cada cambio puede escribirse en la memoria del cargador, que se desgasta.
- **Si una parada se rechaza** (**Command refused** dice `busy` o `outcome_unknown`), comprueba **Status**. Si el coche sigue cargando, envíala de nuevo.
- Si publicas comandos tú mismo, no actives nunca `retain`. Nova ignora los comandos retenidos, pero con MQTT 3.1.1 uno antiguo puede volver como nuevo, por ejemplo al enlazar dos brokers.

## Antes de cambiar una opción

Guardar los ajustes de **MQTT**, incluidas estas dos casillas, hace que Nova olvide los valores del contador y se reconecte. Con el límite de la casa activado, la carga se pausa o baja a 6 A, según tus ajustes, hasta que lleguen valores nuevos. Puede tardar más de un minuto. Lo mismo pasa con una carga solar. Elige un momento en que eso no importe.

## Si tu broker tiene reglas de acceso

Sáltate esto con el complemento Mosquitto y sus ajustes por defecto.

Sustituye `nova/garage` por el **Topic base de los valores publicados** de la página **MQTT**. Nova necesita:

- escribir en `nova/garage/#` y `homeassistant/#`;
- leer `nova/garage/set/+` (comandos) y `homeassistant/status`;
- leer tus [topics de medidas](home-meter.md#elegir-las-medidas) y [topics del coche](vehicle.md#cuando-el-broker-rechaza), si los usas.

Para un archivo de acceso de Mosquitto:

```text
user nova
topic write nova/garage/#
topic read nova/garage/set/+
topic write homeassistant/#
topic read homeassistant/status
topic read nova/meter/#
```

Si los comandos no hacen nada, comprueba que leer `set/+` está permitido. Mosquitto no da ningún mensaje por esto; algunos otros brokers hacen que la página de Nova muestre `El broker no deja pasar los comandos.`. Las medidas siguen funcionando. Si la conexión se corta sin parar, desmarca las dos casillas o corrige las reglas.

Con MQTT 3.1.1, un mensaje de más de 512 bytes en un topic de comandos corta la conexión. Si estaba retenido, bórralo en el broker.

Los topics de comandos, bajo `nova/garage/set/`, son `mode`, `current_limit_ma`, `temporary_limit`, `boost_s`, `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct`, `session_limit_range`, `charge_enabled` (envía `ON` para reanudar, `OFF` para pausar), y `boost`, `stop_boost`, `clear_session_limit` (envía `PRESS`). `mode` acepta `normal`, `off`, `solar` o `scheduled`. Los demás aceptan un número entero en la unidad con la que termina su nombre (mA, s, Wh, %), y `session_limit_range` en la unidad elegida para la autonomía (km o millas); `temporary_limit` acepta mA, un espacio y segundos.

## Quitar todo

1. Deja MQTT activado. En **Ajustes** > **MQTT**, desmarca **Home Assistant** (y **Aceptar comandos**) y pulsa **Guardar**.
2. Espera 30 segundos: el dispositivo sale de Home Assistant.

Si permanece (el cargador se ha reiniciado entretanto), marca **Home Assistant**, guarda, y luego desmárcalo y guarda de nuevo.

Si antes desactivaste MQTT, cambiaste de broker, sustituiste el cargador o lo restableciste, borra el dispositivo en Home Assistant: **Configuración** > **Dispositivos y servicios** > **MQTT**, abre el dispositivo, y luego **Eliminar** en su menú.
