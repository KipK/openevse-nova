[English](../en/home-meter.md) · [Todas las guías](README.md)

# Conecta tu contador de electricidad a Nova

Esta guía es para quien configura la domótica. Para entender la carga sin cambiar ajustes, consulta [Límite de la casa](load-shedding.md) o [Carga solar](solar-charging.md).

> Comprueba las lecturas antes de activar el límite de la casa o la carga solar.

Tu domótica puede enviar lecturas de dos maneras: por **MQTT**, o por **HTTP** (sin broker). En **Ajustes**, usa la contraseña de instalador para [conectar MQTT](#conectar-al-broker) o [crear un token para HTTP](#enviar-los-valores-por-http), y luego [elige las medidas](#elegir-las-medidas). Comprueba que las lecturas llegan con regularidad antes de pasar a **Límite de la casa** o **Solar**.

## ¿Qué ejemplo encaja con tu instalación?

- [Contadores que ya publican números por MQTT](#contadores-que-envían-solos)
- [Linky con Home Assistant](#automatización-de-home-assistant) y [cambios para paneles solares](#linky-con-paneles-solares)
- [Batería de casa o paneles solares con Home Assistant](#enviar-los-valores-de-batería-y-paneles-desde-home-assistant)
- [Solar con vertido cero](#vertido-cero)
- [Envío por HTTP, sin MQTT](#enviar-los-valores-por-http)
- [Un contador que indica "límite superado"](#enviar-la-señal-de-superación-del-límite)

**MQTT** permite a los dispositivos intercambiar mensajes. El **broker** los reenvía. Cada lectura tiene un nombre, su **topic**, como `nova/meter/grid_power`. El broker guarda los mensajes **retenidos** y los vuelve a enviar al conectarse.

## Conectar al broker

1. Abre **Ajustes** > **MQTT** y marca **Activar MQTT**.
2. Escribe el **Host del broker (dirección IP o nombre DNS, no .local)**, por ejemplo `192.168.1.10`, y el **Puerto del broker** (`1883` en la mayoría de las casas). Con el complemento Mosquitto, el host es la dirección de Home Assistant.
3. Rellena **Usuario** y **Contraseña** si el broker los pide.
4. Deja los demás campos como están y pulsa **Guardar**. Más adelante, si cambias la dirección o el puerto del broker, escribe de nuevo la contraseña (o bórrala): Nova no la envía sola a una dirección nueva.

**Conexión** debe mostrar `Conectado`. Si **Último error** dice `No se ha podido leer la respuesta del broker.`, elige **MQTT 3.1.1** en **Protocolo**.

## Cifrar la conexión

Sin cifrado, alguien de tu red puede leer la contraseña del broker y tus lecturas. Activa el cifrado si otras personas usan tu red, o si el broker no está en tu casa. En una red doméstica en la que confías, puedes prescindir de él. El broker debe ofrecer **TLS 1.3**. El complemento Mosquitto de Home Assistant lo ofrece, una vez que tiene un certificado.

Nova comprueba el certificado del broker antes de conectarse. Lo que le das a Nova depende de dónde viene ese certificado:

| Certificado del broker | Archivo que elegir en Nova |
|---|---|
| Let’s Encrypt | ninguno |
| Otra autoridad pública (ZeroSSL, Sectigo, DigiCert…) | el certificado **raíz** de esa autoridad |
| Hecho por ti | el certificado de tu propia autoridad, `ca.crt` más abajo |

Una vez que das un certificado, Nova no acepta ningún otro: los certificados de Let’s Encrypt se rechazan entonces, hasta que lo quites.

**Si tu broker ya tiene un certificado de Let’s Encrypt** (por ejemplo, el de tu dirección de Home Assistant): en Nova, escribe ese nombre como host del broker, marca **Conexión cifrada (TLS)**, escribe de nuevo la contraseña MQTT si tienes una (el puerto cambia), y pulsa **Guardar**. No hay ningún archivo que elegir. Ese nombre también debe llevar a tu broker desde tu red doméstica.

**Si su certificado viene de otra autoridad pública**: descarga el certificado raíz desde la web de esa autoridad. A veces viene con tu certificado, con un nombre como `root` o `CA`. En Nova, haz como con Let’s Encrypt, y elige también este archivo antes de pulsar **Guardar**. Debe contener un solo certificado: `fullchain.pem`, por ejemplo, contiene varios y se rechaza. Cuando renuevas el certificado del broker, no cambia nada en Nova mientras la raíz sea la misma.

**Si no, crea tu propio certificado.** Necesitas un ordenador con OpenSSL 3, por ejemplo un ordenador Linux. En Windows, usa Git Bash, instalado con Git para Windows, y escribe antes `export MSYS_NO_PATHCONV=1`. En macOS, instala `openssl@3` con Homebrew y escribe `$(brew --prefix openssl@3)/bin/openssl` en lugar de `openssl`. En este ejemplo, el broker está en `192.168.1.10`: pon tu propia dirección. Para un nombre, escribe `DNS:` y el nombre en lugar de `IP:` y la dirección.

1. En una carpeta vacía, ejecuta estos dos comandos. El primero crea tu propia **autoridad**, el segundo el certificado del broker, firmado por ella. Ambos duran diez años.

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My home authority" -keyout ca.key -out ca.crt
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My broker" -addext "subjectAltName=IP:192.168.1.10" -addext "basicConstraints=critical,CA:FALSE" -CA ca.crt -CAkey ca.key -keyout mqtt-key.pem -out mqtt-cert.pem
```

2. Copia `mqtt-cert.pem` y `mqtt-key.pem` en la carpeta `ssl` de Home Assistant.
3. En los ajustes del complemento Mosquitto, pon **certfile** en `mqtt-cert.pem` y **keyfile** en `mqtt-key.pem`, y reinicia el complemento. No reemplaces otros archivos de la carpeta `ssl`: Home Assistant puede usarlos.
4. En Nova, abre **Ajustes** > **MQTT**. El host del broker debe ser exactamente la dirección o el nombre del paso 1. Marca **Conexión cifrada (TLS)**: el puerto cambia a `8883`. Por eso, escribe de nuevo la contraseña MQTT si tienes una. Elige el archivo `ca.crt` y pulsa **Guardar**.

Guarda `ca.key` en un lugar seguro, y no lo copies en ningún sitio: quien lo tenga puede imitar tu broker. Los archivos cuyo nombre contiene `key` siguen siendo secretos, y Nova nunca los pide.

**Dale a Nova la autoridad (`ca.crt`), no el certificado del broker.** Así puedes renovar el certificado del broker sin tocar Nova. Si solo tienes un certificado del broker que se firmó a sí mismo, Nova acepta también ese archivo, hasta que se renueve.

Conviene saber:

- Nova acepta claves **ECDSA P-256 o P-384** y claves **RSA** de 2048 a 4096 bits. Admite un certificado por archivo, en PEM o DER.
- El broker debe enviar una cadena corta: su certificado y una o dos autoridades, unos 4000 bytes en total. Nova rechaza una cadena más larga.
- Para comprobar las fechas, Nova necesita la hora. Sin internet, consulta el servidor de hora de la página **Red**.
- Cambiar o quitar el certificado requiere la contraseña de instalador, aunque la página MQTT no pida contraseña. Para desactivar el cifrado, escribe de nuevo la contraseña MQTT.
- Si dejas la página MQTT sin contraseña (**Acceso**), cualquiera de tu red puede cambiar los ajustes del broker.
- Si Nova se reinicia una y otra vez tras activar el cifrado, detén el broker y luego desactiva el cifrado en Nova.

## Qué enviar

**Un número simple por topic** (salvo la [señal de superación del límite](#enviar-la-señal-de-superación-del-límite)): `1240` o `230.5`. Sin unidad, sin texto, sin JSON, y con punto como separador decimal. Cualquier otra cosa se muestra como error.

| Fila en **Medidas** | Valor |
|---|---|
| **Potencia de la red** | potencia de toda la casa, incluido el coche, en W o VA. Positiva cuando tomas potencia de la red, negativa cuando la envías |
| **Intensidad de la red L1** (con una fase: **Intensidad de la fase donde está enchufado el cargador**) | amperios en esa fase, incluido el coche |
| **Intensidad de la red L2**, **Intensidad de la red L3** | solo en trifásico |
| **Potencia de la batería** (carga solar con batería de casa) | consulta [Potencia de la batería](#potencia-de-la-batería) |
| **Potencia solar para el coche** (carga solar) | consulta [Potencia solar para el coche](#potencia-solar-para-el-coche) |
| **Tensión** (opcional) | voltios, consulta [Tensión](#tensión) |
| **Límite de potencia recibido** (opcional) | consulta [Límite de potencia recibido](#límite-de-potencia-recibido) |
| **Señal de superación del límite** (opcional) | `ON` u `OFF`, no un número: consulta [Enviar la señal de superación del límite](#enviar-la-señal-de-superación-del-límite) |

Un límite de potencia necesita **Potencia de la red**. Un límite de intensidad necesita la intensidad de cada fase que usa el cargador. Deja vacías las demás filas.

**Vatios, no kilovatios.** Para 1,24 kW, envía `1240`. Si envías `1.24`, el límite de la casa nunca ralentiza la carga.

**W o VA.** Algunos contadores, como el Linky francés, dan VA. Envíalo tal cual: Nova cuenta 1 VA como 1 W. Para el límite de la casa, esto va por el lado prudente. Para la carga solar no siempre: lo que envías a la red puede parecer mayor de lo que es. Sin batería, o con **Primero el coche**, es correcto. Con **Primero la batería**, Nova necesita un valor en W, o [la corrección](#linky-con-paneles-solares). Si tienes un contador en W, prefiérelo.

**Envía a intervalo fijo**, aunque el valor no cambie, por ejemplo cada 30 segundos. Si no, Nova cree que el contador se ha parado.

**Nunca uses un temporizador que vuelva a enviar el último valor.** Un contador muerto parecería vivo, y Nova seguiría cargando con números antiguos. Un temporizador solo es seguro si primero comprueba que el sensor sigue enviando datos, como [aquí](#enviar-los-valores-de-batería-y-paneles-desde-home-assistant).

## Elegir las medidas

1. Abre **Ajustes** > **Medidas**.
2. En cada fila que necesites, elige **Origen**: **MQTT**, y luego escribe el topic en **Topic MQTT**, exactamente como se envía; o [**HTTP**](#enviar-los-valores-por-http). Deja los demás en **Desactivado**. Algunas filas están en **Otras medidas**. Puedes mezclar ambos.
3. Pulsa **Guardar**. Nova olvida los valores y espera otros nuevos. Con el límite de la casa activado, la carga se pausa o baja a 6 A mientras tanto.

Cada fila muestra entonces el último valor y su antigüedad, por ejemplo `La casa consume 1240 W de la red`. Compruébalo: enciende un hervidor, y la potencia debería subir unos 2000 W. Si el sentido está invertido, cambia el signo donde se envía el valor.

**Mensajes ignorados** incluye las lecturas retenidas, los topics desconocidos y los mensajes demasiado grandes. Unos pocos mensajes retenidos al conectar son normales.

## Automatización de Home Assistant

Home Assistant no envía valores por sí solo: necesita una automatización. Esta es para un Linky leído por un ZLinky mediante zigbee2mqtt. Se ejecuta cada vez que el contador envía un mensaje, y solo entonces.

Sustituye `zigbee2mqtt/zlinky` por el topic de tu dispositivo, y comprueba los nombres de los valores en su página en zigbee2mqtt:

```yaml
alias: Nova meter feed
description: Republish the ZLinky values to Nova as raw numbers.
mode: queued
max: 10
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
actions:
  - repeat:
      for_each:
        - key: apparent_power # three-phase Linky in standard mode: total_apparent_power
          topic: nova/meter/grid_power
          factor: 1 # -1 if the direction is wrong, 1000 if your meter sends kW
        - key: rms_current
          topic: nova/meter/grid_current_l1
        - key: rms_voltage
          topic: nova/meter/grid_voltage
        # Three-phase Linky only:
        # - key: rms_current_ph_b
        #   topic: nova/meter/grid_current_l2
        # - key: rms_current_ph_c
        #   topic: nova/meter/grid_current_l3
      sequence:
        - if:
            - condition: template
              value_template: "{{ trigger.payload_json.get(repeat.item.key) is number }}"
          then:
            - action: mqtt.publish
              data:
                topic: "{{ repeat.item.topic }}"
                payload: "{{ (trigger.payload_json[repeat.item.key] * (repeat.item.factor | default(1))) | round(3) }}"
                qos: 0
                retain: false
```

- **Signo y unidad**: cambia `factor` solo en la potencia de la red, nunca en la tensión o la intensidad. Usa `-1000` si a la vez hay kW y el sentido está invertido.
- **Linky trifásico en modo estándar**: `apparent_power` es solo la fase 1. Sustitúyelo por `total_apparent_power`, o el límite de la casa verá cerca de un tercio de lo que consume la casa.
- **Paneles solares**: la potencia aparente de un Linky solo muestra lo que tomas. Consulta [Linky con paneles solares](#linky-con-paneles-solares).
- **Mantén `retain: false`**, y deja desactivada la opción `retain` del dispositivo zigbee2mqtt.
- **Valores antiguos**: con la opción `cache_state` de zigbee2mqtt (activa por defecto), cada mensaje repite todos los valores. Si uno deja de actualizarse mientras los demás siguen, Nova no puede saberlo.
- **Sensores propios**: configura [`force_update: true`](https://www.home-assistant.io/integrations/sensor.mqtt/) y usa un disparador de `state`, para que el mismo valor se vuelva a enviar.

## Contadores que envían solos

Un contador que envía números simples por MQTT no necesita domótica: escribe su topic en Nova. Ejemplo para un Shelly Gen1: `shellies/<id>/emeter/0/power`.

zigbee2mqtt también puede enviar cada valor en su propio topic. En su `configuration.yaml`:

```yaml
advanced:
  output: attribute_and_json
```

Luego usa topics como `zigbee2mqtt/zlinky/apparent_power` (trifásico en modo estándar: `total_apparent_power`) o `zigbee2mqtt/zlinky/rms_current`. Un ZLinky lee algunos valores solo cada 600 segundos, salvo que cambies su `measurement_poll_interval`: comprueba que cada valor que usas llega aproximadamente cada 30 segundos. No uses `attribute` solo: Home Assistant dejaría de actualizarse. Este ajuste se aplica a todos tus dispositivos Zigbee y casi duplica sus mensajes. Mantén los topics cortos (52 caracteres como máximo): renombra el dispositivo si hace falta.

## Linky con paneles solares

Para la carga solar, **Potencia de la red** necesita un solo valor con signo: lo que tomas **menos** lo que envías. Nunca envíes los dos en dos topics.

Con un ZLinky en zigbee2mqtt, lo que tomas es `apparent_power` y lo que envías es `injected_v_a`. En la [automatización de arriba](#automatización-de-home-assistant), borra las tres líneas de `apparent_power` (`key`, `topic`, `factor`), para que solo una automatización envíe **Potencia de la red**. Luego añade esta:

```yaml
alias: Nova solar meter feed
description: Send drawn minus sent power of a Linky to Nova.
mode: queued
max: 10
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
actions:
  - if:
      - condition: template
        value_template: >
          {{ trigger.payload_json.get('apparent_power') is number
             and trigger.payload_json.get('injected_v_a') is number }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/grid_power
          payload: "{{ trigger.payload_json.apparent_power - trigger.payload_json.injected_v_a }}"
          qos: 0
          retain: false
```

- Comprueba en la página del dispositivo que existen los dos valores. Existen solo con el Linky en modo estándar. Los dos deben llegar aproximadamente cada 30 segundos: consulta `measurement_poll_interval` [en los ajustes del contador](#contadores-que-envían-solos).
- **Linky trifásico**: usa `total_apparent_power` para lo que tomas. `apparent_power` es solo la fase 1.
- **Primero la batería, sin contador en W**: resta 300 a lo que envías. Sustituye las líneas de `payload` por:

```yaml
          payload: >
            {{ trigger.payload_json.apparent_power
               - ([trigger.payload_json.injected_v_a - 300, 0] | max) }}
```

  Si el sistema de batería tiene su propia lectura de la red, en W y con signo, envía esa como **Potencia de la red**.

## Potencia de la batería

Un valor en W: **positivo** cuando la batería alimenta la casa, **negativo** cuando se carga. Es también el signo que usa el panel de energía de Home Assistant. Si tu sensor hace lo contrario, cambia el signo. Para kW, multiplica por 1000.

Si tu batería o tu inversor envía un número simple por MQTT, basta con escribir su topic en Nova. Si no, usa la automatización de abajo.

## Potencia solar para el coche

Se usa cuando **Lo que sigue Nova** es **Potencia solar para el coche**. Nova usa el valor tal cual: no resta la casa ni la batería.

- **La potencia de tus paneles** basta si envías potencia a la red pero tu contador no la muestra. Nova no descuenta el consumo de la casa, así que puede que acabes tomando más potencia de la red.
- **Con una exportación limitada o nula**, no envíes la potencia de los paneles: consulta [Vertido cero](#vertido-cero).

## Enviar los valores de batería y paneles desde Home Assistant

Sustituye `sensor.battery_power` y `sensor.solar_power` por tus sensores, y borra la parte que no necesites.

```yaml
alias: Nova battery and solar feed
description: Send battery power and solar panel power to Nova.
mode: single
triggers:
  - trigger: time_pattern
    seconds: "/30"
actions:
  - if:
      - condition: template
        value_template: >
          {{ has_value('sensor.battery_power')
             and now() - states.sensor.battery_power.last_reported < timedelta(seconds=90) }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/battery_power
          payload: "{{ states('sensor.battery_power') | float | round(0) }}"
  - if:
      - condition: template
        value_template: >
          {{ has_value('sensor.solar_power')
             and now() - states.sensor.solar_power.last_reported < timedelta(seconds=90) }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/solar_power
          payload: "{{ states('sensor.solar_power') | float | round(0) }}"
```

La automatización envía cada 30 segundos, pero **solo mientras el propio sensor siga enviando datos**. No quites esta comprobación: sin ella, un sensor muerto parecería vivo, y el coche cargaría desde la red.

Pruébalo: desconecta la fuente, espera 3 minutos, y comprueba en **Medidas** que el valor deja de llegar. Algunas integraciones siguen dando un valor antiguo como si fuera nuevo; no uses un sensor así. Un sensor que solo informa cuando cambia su valor deja de enviarse cuando el valor se mantiene estable, y la carga se pausa.

Un inversor que se apaga por la noche no envía nada entonces. Nova indica que no tiene un valor reciente: es normal.

## Vertido cero

Con vertido cero, el sol que no se usa no aparece en ningún contador. Home Assistant debe calcular la potencia que el coche puede usar, y enviarla como **Potencia solar para el coche**:

**lo que podrían dar los paneles ahora − la casa sin el coche − lo que la batería necesita primero − un margen**

- **Lo que podrían dar los paneles**: la potencia potencial que indica tu inversor, una previsión solar para este momento, o un sensor de luz en el tejado convertido en vatios. La potencia que producen tus paneles ahora **no** es esa cifra.
- **La casa sin el coche**: tu contador cuenta el coche. Quítalo, o la carga se parará y volverá a empezar una y otra vez.
- **La batería**: resta lo que debe recibir primero. Si quieres que el coche vaya primero, no restes nada. Nova ignora aquí su propio ajuste de **Batería de la casa**.
- **Potencia de red aceptada**: no la sumes. Nova lo hace.
- **Dos cargadores**: reparte la potencia entre los dos.

Nova publica la potencia del coche. Añádela a Home Assistant en `configuration.yaml`, y luego reinicia Home Assistant. Sustituye `nova/<device id>` por el **Topic base de los valores publicados** de la página **MQTT**:

```yaml
mqtt:
  sensor:
    - name: "Nova charge power"
      state_topic: "nova/<device id>/power_w"
      unit_of_measurement: "W"
      device_class: power
      force_update: true
```

Mantén `force_update: true`: sin él, Home Assistant no registra un valor que se mantiene igual, y la automatización de abajo deja de enviar. Lo mismo vale para tus propios sensores MQTT.

Luego, esta automatización. Sustituye `sensor.solar_possible_power` y `sensor.house_power` por tus propios sensores, y `sensor.nova_charge_power` si el sensor del coche tiene otro nombre. Los tres deben estar en W.

`sensor.house_power` **no** es el valor del contador de la red. Es todo lo que consumen los aparatos de la casa, venga de donde venga (paneles, batería o red), incluido el coche, **sin** lo que carga la batería.

Si un nombre está mal, no se envía nada, y no aparece ningún mensaje de error. Comprueba que **Potencia solar para el coche** muestra un valor en **Medidas**. Si no lo muestra, busca cada nombre en la lista de estados de Home Assistant.

```yaml
alias: Nova spare solar power
description: Work out the power the car may use and send it to Nova.
mode: single
triggers:
  - trigger: time_pattern
    seconds: "/30"
conditions:
  - condition: template
    value_template: >
      {{ has_value('sensor.solar_possible_power')
         and has_value('sensor.house_power')
         and has_value('sensor.nova_charge_power')
         and now() - states.sensor.solar_possible_power.last_reported < timedelta(seconds=90)
         and now() - states.sensor.house_power.last_reported < timedelta(seconds=90)
         and now() - states.sensor.nova_charge_power.last_reported < timedelta(seconds=90) }}
actions:
  - action: mqtt.publish
    data:
      topic: nova/meter/solar_power
      payload: >
        {% set possible = states('sensor.solar_possible_power') | float %}
        {% set house = states('sensor.house_power') | float %}
        {% set car = states('sensor.nova_charge_power') | float %}
        {% set house_without_car = [house - car, 0] | max %}
        {# W the battery should get first. 0: no battery, or car first #}
        {% set battery = 0 %}
        {# Raise it if the house takes power from the grid while the car charges #}
        {% set margin = 300 %}
        {{ (possible - house_without_car - battery - margin) | round(0) }}
```

Para una batería que debe cargarse primero, la línea `battery` puede ser así (2000 W hasta que esté al 95 %):

```yaml
        {% set battery = 2000 if states('sensor.battery_level') | float(0) < 95 else 0 %}
```

**Una previsión** cambia con menos frecuencia que cada 90 segundos. Da a su línea su propio límite de tiempo, un poco más que el tiempo entre dos de sus actualizaciones (para actualizaciones cada hora, `timedelta(minutes=70)`), y toma un margen mayor. Sigue siendo una estimación.

## Enviar la señal de superación del límite

Opcional. Úsala si tu contador indica cuándo se supera la potencia contratada. Solo actúa con el límite de la casa activado. Lo que hace Nova con ella: [La señal de superación del límite](load-shedding.md#la-señal-de-superación-del-límite).

1. En **Ajustes** > **Medidas**, abre **Otras medidas**. En **Señal de superación del límite**, elige el **Origen**. Para MQTT, escribe el **Topic MQTT**, por ejemplo `nova/meter/grid_overrun`. Luego **Guardar**.
2. Por MQTT envía `ON` u `OFF` (`true`/`false` y `1`/`0` también sirven). Por HTTP envía `true`, `false`, o `null` si se pierde el valor.
3. Comprueba que la fila muestra **Sí** o **No**, con una antigüedad reciente.

Reglas:

- Toma la señal del **mismo mensaje** que los valores del contador, y envíala **con cada uno**, tanto si es `ON` como si es `OFF`.
- **Nunca con un temporizador** que repita el último estado: un contador muerto parecería vivo.
- **No retenida.** Nova ignora una señal retenida.
- **Un solo emisor.** Si hay dos, gana el último mensaje.

Con Home Assistant, añade esto al final de las `actions` de la [automatización del contador](#automatización-de-home-assistant). Encaja con un Linky en modo estándar leído por un ZLinky (`status_register_breakout`, `depassement_ref_pow`). Para otro contador, sustituye `(trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow')`, en ambos sitios, por `trigger.payload_json.get('name')`, donde `name` es el nombre del valor "superación del límite" en los mensajes de tu contador. Ese valor debe estar en cada mensaje:

```yaml
  - if:
      - condition: template
        value_template: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') is not none }}"
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/grid_overrun
          payload: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') }}"
          qos: 0
          retain: false
```

**Por HTTP**, envía la señal **en una petición propia**: si no se puede leer, el valor de potencia sigue llegando. Con el [token](#el-token) y el `secrets.yaml` de [Desde Home Assistant](#desde-home-assistant), añade este comando bajo `rest_command:` en `configuration.yaml`, y luego reinicia Home Assistant:

```yaml
  nova_grid_overrun:
    url: "http://<charger address>/api/v1/inputs/measurements"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: '{"grid_overrun": {{ value }}}'
```

Después, esta automatización, que se ejecuta con cada mensaje del contador:

```yaml
alias: Nova limit exceeded signal over HTTP
mode: queued
max: 5
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
conditions:
  - condition: template
    value_template: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') is not none }}"
actions:
  - action: rest_command.nova_grid_overrun
    data:
      value: >-
        {{ {'on': 'true', 'true': 'true', '1': 'true', 'off': 'false', 'false': 'false', '0': 'false'}
           .get((trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') | string | lower, 'null') }}
```

## Tensión

Opcional. Hace más precisas las cifras de energía, y el límite de la casa la usa para convertir tu límite de potencia en amperios. Sin ella, Nova usa **Tensión por fase** de **Ajustes** > **Instalación eléctrica**.

Envía la tensión de **una fase en el cargador**: unos 230 V en Europa, 240 V en Estados Unidos. No los 400 V entre dos fases, ni los 120 V de una toma de pared en Estados Unidos.

Un valor incorrecto es peligroso para tu interruptor general. Con un límite de 9000 y 3000 W usados por la casa, en una fase, 230 V permite al coche 26 A. Si el topic envía `120`, Nova permite hasta 50 A.

Nova conserva la última tensión recibida, aunque el contador se pare.

## Límite de potencia recibido

Opcional. Tu domótica puede bajar el límite de potencia del límite de la casa, por ejemplo en las horas punta. Escribe en **Límite de potencia recibido** el **topic** que usa, no un número.

- Nova usa el menor de este valor y de tu propio límite. Nunca puede subirlo. `0` pausa la carga.
- **Por MQTT, envíalo retenido.** Nova lo olvida en cada reinicio y en cada guardado de **MQTT** o **Medidas**, y recupera uno retenido de inmediato.
- **Por HTTP, envíalo una vez por cada cambio** (`grid_power_limit_w`). Tras un reinicio o un guardado, solo se aplica tu propio límite hasta que se vuelva a enviar. Puedes enviarlo de nuevo de vez en cuando para recuperarlo antes.
- Nunca caduca: para volver a lo normal, envía tu límite normal.

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

Bajo **Lo que ve Nova** en **Límite de la casa**, **Límite de potencia aplicado** muestra entonces `4000 W`.

## Enviar los valores por HTTP

Úsalo si no tienes broker MQTT, o si tu emisor prefiere HTTP. Los valores, unidades y signos son los mismos que por MQTT.

1. [Crea un token](#el-token).
2. En **Ajustes** > **Medidas**, elige **HTTP** como **Origen** para cada valor que envíes, y luego **Guardar**. Cada fila muestra entonces la dirección y el nombre del valor (el *campo*).
3. Envía los valores, como abajo.
4. Comprueba la fila: muestra el valor y su antigüedad. Enciende un hervidor: la potencia de la red debería subir unos 2000 W.

```sh
curl -X POST http://<charger address>/api/v1/inputs/measurements \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"grid_power_w": 2300}'
```

`<charger address>` es la dirección que escribes para abrir la página de Nova, preferiblemente su dirección IP. El cargador responde `{"accepted":true}`.

| Campo | Valor |
|---|---|
| `grid_power_w` | potencia de la casa en W o VA: positiva tomada de la red, negativa enviada a ella |
| `grid_current_l1_a`, `grid_current_l2_a`, `grid_current_l3_a` | amperios en cada fase |
| `grid_voltage_v` | voltios, consulta [Tensión](#tensión) |
| `grid_power_limit_w` | consulta [Límite de potencia recibido](#límite-de-potencia-recibido) |
| `battery_power_w` | positivo: la batería alimenta la casa; negativo: se carga |
| `solar_power_w` | [potencia solar para el coche](#potencia-solar-para-el-coche) |
| `grid_overrun` | `true` o `false`: la [señal de superación del límite](#enviar-la-señal-de-superación-del-límite) |

- **Los decimales están bien**: `2300.5`. Un número simple, con punto, sin comillas y sin unidad.
- **W, nunca kW.** Para 2,3 kW envía `2300`. Si envías `2.3`, Nova cree que la casa consume 2 W: el límite de la casa ya no protege tu interruptor general.
- **Varios valores** pueden ir en un mensaje: `{"grid_power_w": 2300, "grid_voltage_v": 231}`. Si uno se rechaza, no se toma ninguno.
- **Un valor perdido**: envía `null`, por ejemplo `{"grid_power_w": null}`. Nova reacciona entonces al momento, como si el contador se hubiera parado. La última tensión y el último límite de potencia recibido siguen en uso.
- **Con qué frecuencia**: igual que por MQTT, a intervalo fijo, por ejemplo cada 30 segundos, y solo valores recientes. Si los valores dejan de llegar, Nova aplica lo que elegiste para un contador parado, tras el retraso fijado en **Límite de la casa**.
- **Durante una actualización del firmware** del cargador, un mensaje puede rechazarse. Envía el siguiente con un valor reciente. Nunca guardes un valor antiguo para enviarlo después.

### El token

El token es un secreto largo que permite a un emisor enviar valores al cargador.

1. Abre **Ajustes** > **Acceso**. En **Token HTTP**, pulsa **Crear un token**.
2. Escribe la contraseña de instalador y confirma.
3. Pulsa **Copiar** enseguida: el token solo se muestra una vez.

- Hay **un solo token** para todos los emisores, y no caduca. Sigue tras un reinicio o un cambio de contraseña. Un restablecimiento de fábrica lo borra.
- Solo **puede enviar valores**. No puede cambiar un ajuste ni controlar la carga.
- **Sustituir el token**: úsalo si lo perdiste o crees que alguien lo vio. El antiguo deja de funcionar de inmediato: entrega el nuevo a cada emisor.
- **Revocar el token**: úsalo cuando ya no uses HTTP. Los valores ya recibidos envejecen como si el emisor se hubiera parado. La última tensión y el último límite de potencia recibido siguen en uso hasta un reinicio o un guardado de los ajustes.

HTTP **no está cifrado**: alguien de tu red local puede leer el token, volver a enviarlo, o enviar valores falsos. Úsalo solo en una red de confianza, y nunca lo abras a internet.

### Desde Home Assistant

Esto envía un sensor cada 30 segundos, sin cambios. Pon el token en `secrets.yaml`, después de la palabra `Bearer`:

```yaml
nova_authorization: "Bearer <token>"
```

En `configuration.yaml`, y luego reinicia Home Assistant:

```yaml
rest_command:
  nova_grid_power:
    url: "http://<charger address>/api/v1/inputs/measurements"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: >-
      {% set value = states('sensor.grid_power') %}
      {"grid_power_w": {{ value if is_number(value) else 'null' }}}
```

Luego esta automatización:

```yaml
alias: Nova grid power over HTTP
triggers:
  - trigger: time_pattern
    seconds: "/30"
conditions:
  - condition: template
    value_template: >
      {{ not has_value('sensor.grid_power')
         or now() - states.sensor.grid_power.last_reported < timedelta(seconds=90) }}
actions:
  - action: rest_command.nova_grid_power
mode: single
```

- El comando envía `sensor.grid_power` tal cual: debe estar **en W**, con el signo de la tabla. Si no lo está, sustituye **la última línea completa** de `payload` por la que corresponda:
  - en kW: `{"grid_power_w": {{ (value | float * 1000) | round(1) if is_number(value) else 'null' }}}`
  - en W, con el signo al revés: `{"grid_power_w": {{ (value | float * -1) | round(1) if is_number(value) else 'null' }}}`
  - en kW **y** con el signo al revés: `{"grid_power_w": {{ (value | float * -1000) | round(1) if is_number(value) else 'null' }}}`
- Un sensor que está `unavailable` o `unknown` se envía como `null`.
- Un sensor que ya no informa **no se envía**: un valor antiguo nunca parece reciente. No quites esta comprobación.
- `mode: single` nunca inicia un segundo mensaje mientras otro sigue en camino, y `timeout: 5` se rinde tras 5 segundos.
- **Para otro valor**, crea un segundo comando y una segunda automatización del mismo modo, de forma que cada sensor tenga su propia comprobación. No para el límite de potencia: se envía una vez por cada cambio, no cada 30 segundos.

Home Assistant no muestra ningún error cuando el cargador rechaza un mensaje: mira en **Configuración** > **Sistema** > **Registros** el `Status code`, y consulta [Solución de problemas](troubleshooting.md#valores-enviados-por-http).

## Valores tardíos

Algunos contadores envían sus amperios más tarde que sus vatios, lo que ralentiza o pausa la carga sin motivo. Para comprobarlo, mientras el coche no carga:

1. Mira la potencia y la intensidad en **Medidas**.
2. Enciende un hervidor, y apágalo un minuto después.
3. Los amperios multiplicados por unos 230 deben variar a la vez que los vatios (en trifásico, suma las tres fases).

Si los amperios van por detrás, deja **Límite de intensidad por fase (A)** vacío y usa solo el límite de potencia. En trifásico, entonces ninguna fase concreta queda protegida.

## Si se perdieron los ajustes

Si Nova muestra **Ajustes de MQTT ilegibles**, MQTT está desactivado y los ajustes se han perdido. Vuelve a configurar **MQTT** y guarda, y luego cada topic en **Medidas**. No olvides **Límite de potencia recibido**: sin él, solo se aplica tu propio límite, y nada te avisa.

## Más detalles

**Valores retenidos.** Deja desactivado **Usar los valores retenidos**. Un mensaje retenido puede tener horas. Desactivado, Nova lo ignora y lo cuenta en **Mensajes ignorados**. Activado, Nova lo muestra como `retenida, antigüedad de la medida desconocida`; para el límite de la casa, solo puede bajar la intensidad. **Límite de potencia recibido** se acepta en cualquier caso.

**Topics.** Sin `+` ni `#`, sin `/` en los extremos, sin `$` al principio, cada uno usado una vez. No deben estar bajo el **Topic base de los valores publicados** de Nova (`nova/<device id>` salvo que lo cambies). Nova publica `online` u `offline` en `<base>/availability`.

**Prueba sin contador.** Con `nova/meter/grid_current_l1` en la fila L1, esto muestra `12,5 A`:

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

Si el broker pide contraseña, añade `-u <user> -P <password>` a los comandos de prueba.
