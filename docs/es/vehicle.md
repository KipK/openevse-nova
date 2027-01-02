[English](../en/vehicle.md) · [Todas las guías](README.md)

# La batería de mi coche

[¿La carga no se reanuda tras una pausa?](#la-carga-no-se-reanuda) Las dos opciones pensadas para ello funcionan sin MQTT.

Nova puede mostrar el nivel de batería o la autonomía de tu coche, y parar una carga al 80 % o a 300 km.

Nova no se comunica con el coche. Algo en tu casa debe conocer ya estos valores, por ejemplo la integración de Home Assistant de tu coche, o TeslaMate, y enviarlos por MQTT o [por HTTP](#enviar-los-valores-por-http).

## Lo que necesitas

- Nova [conectado a tu broker MQTT](home-meter.md#conectar-al-broker), o un [token para HTTP](home-meter.md#el-token).
- Por MQTT, un **topic** (nombre de mensaje) para cada valor que tengas. Cada mensaje contiene solo un número.

| Valor | Envía | Ejemplo |
|---|---|---|
| Nivel de batería | porcentaje, de 0 a 100 | `62` |
| Autonomía | km o millas, de 0 a 2000 | `312.5` |
| Tiempo de carga restante | **segundos** | `5400` para 1 h 30 |
| Límite de carga propio del coche | porcentaje, de 0 a 100 | `90` |

Todos son opcionales. No envíes texto, una unidad ni JSON: `62 %` y `{"level": 62}` no se leen.

## Indicar los topics

1. En Nova, abre **Ajustes** > **Coche** con la contraseña de instalador.
2. Para cada valor que tengas, elige **Origen** > **MQTT** e indica su topic, por ejemplo `car/soc` y `car/range`. Para HTTP, elige **HTTP** y consulta [más abajo](#enviar-los-valores-por-http).
3. Para la autonomía, elige **km** o **mi**, la unidad que usa tu emisor. Nova no convierte.
4. Pulsa **Guardar**.

Con MQTT activado, al guardar Nova vuelve a conectarse al broker. Con el límite de la casa activado y el contador por MQTT, la carga puede pausarse un momento.

## Enviar los valores desde Home Assistant

Crea una automatización nueva, ábrela como YAML y pega esto. Sustituye los dos nombres de sensor por los de tu coche.

```yaml
alias: Send my car to Nova
triggers:
  - trigger: state
    entity_id:
      - sensor.my_car_battery
      - sensor.my_car_range
    to:
conditions:
  - condition: template
    value_template: "{{ trigger.to_state.state not in ['unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: "{{ 'car/soc' if trigger.entity_id == 'sensor.my_car_battery' else 'car/range' }}"
      payload: "{{ trigger.to_state.state }}"
      retain: true
mode: queued
```

- Envía un valor cuando cambia, y omite `unavailable` y `unknown`.
- `retain: true` permite al broker guardar el último valor, para que Nova lo muestre tras un reinicio.

### Tiempo restante

Nova lo muestra solo **durante una carga**, en cuanto tu coche envía un valor nuevo. El resto del tiempo aparece como desconocido en Home Assistant, aunque el broker conserve un valor antiguo: ya no sería correcto.

Nova espera **segundos**. Si tu coche da **horas**, crea una **segunda** automatización solo para el tiempo restante, y no cambies la primera:

```yaml
alias: Send my car’s time left to Nova
triggers:
  - trigger: state
    entity_id: sensor.my_car_time_to_full
    to:
conditions:
  - condition: template
    value_template: "{{ trigger.to_state.state not in ['unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: car/time_left
      payload: "{{ (trigger.to_state.state | float * 3600) | round | int }}"
      retain: true
mode: queued
```

Luego escribe `car/time_left` en Nova.

### Con TeslaMate

TeslaMate ya envía `battery_level`, `est_battery_range_km` y `charge_limit_soc` como números: indica sus topics en Nova. Su `time_to_full_charge` va en horas. Conviértelo con esta automatización y luego escribe `car/time_left` en Nova:

```yaml
alias: Send TeslaMate time left to Nova
triggers:
  - trigger: mqtt
    topic: teslamate/cars/1/time_to_full_charge
conditions:
  - condition: template
    value_template: "{{ trigger.payload not in ['', 'unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: car/time_left
      payload: "{{ (trigger.payload | float * 3600) | round | int }}"
      retain: true
mode: queued
```

## Enviar los valores por HTTP

Primero [crea un token](home-meter.md#el-token), luego elige **HTTP** para cada valor en **Ajustes** > **Coche** y pulsa **Guardar**. Lee la advertencia sobre HTTP con el token.

```sh
curl -X POST http://<charger address>/api/v1/inputs/vehicle \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"soc_pct": 62}'
```

Los campos son `soc_pct` (batería, %), `range_km` o `range_mi` (la unidad elegida en la página), `charge_time_left_s` (**segundos**) y `charge_limit_pct` (%). Se aceptan decimales. Envía `null` cuando el coche ya no dé un valor: Nova deja de mostrarlo al momento.

**Envía un valor solo cuando cambie.** Un valor antiguo repetido parece nuevo y puede parar una carga demasiado pronto. Comprueba el valor y su antigüedad en la página.

### Desde Home Assistant

Pon el token en `secrets.yaml` como [para el contador](home-meter.md#desde-home-assistant), y añade esto a `configuration.yaml`:

```yaml
rest_command:
  nova_car:
    url: "http://<charger address>/api/v1/inputs/vehicle"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: >-
      {% set value = states(entity) %}
      {"{{ field }}": {{ value if is_number(value) else 'null' }}}
```

Si ya tienes una línea `rest_command:`, añade solo lo que está debajo de ella. Reinicia Home Assistant y luego crea esta automatización con tus dos sensores:

```yaml
alias: Send my car to Nova over HTTP
triggers:
  - trigger: state
    entity_id:
      - sensor.my_car_battery
      - sensor.my_car_range
    to:
actions:
  - action: rest_command.nova_car
    data:
      entity: "{{ trigger.entity_id }}"
      field: "{{ 'soc_pct' if trigger.entity_id == 'sensor.my_car_battery' else 'range_km' }}"
mode: queued
```

Envía un valor cuando cambia, `null` cuando pasa a `unavailable` o `unknown`, y los mensajes uno tras otro. En millas, escribe `range_mi`.

Tras un reinicio del cargador o al guardar sus ajustes, un valor vuelve en su próximo cambio.

## Lo que ves

Mientras un coche está enchufado, la pantalla **Carga** muestra su nivel de batería, o si no, su autonomía. **Detalles** muestra todos los valores y cuándo llegaron.

Un valor en gris tiene más de una hora o su antigüedad es desconocida. Tras 24 horas sin noticias, Nova deja de mostrarlo. Desenchufar no borra los valores.

**Un coche por cargador.** Nova no puede saber qué coche está enchufado. Con dos coches, los topics deben corresponder al que carga.

## Parar con un nivel de batería o una autonomía

1. Abre **Límite de carga** > **Esta carga**.
2. Elige **Batería** o **Autonomía**. Solo aparecen mientras Nova tenga el valor.
3. Fija la cantidad y pulsa **Aplicar límite**.

La pantalla muestra, por ejemplo, **62 / 80 %**. Desenchufar quita el límite. Si el límite propio del coche es más bajo, el coche para antes.

Si el coche deja de enviar datos, **la carga sigue**. Un límite es una comodidad: tu coche sigue protegiendo su batería.

## Cuando un límite no para, o para tarde

Nova para solo con un valor **nuevo** enviado tras enchufar.

- **El coche informa poco**, o está dormido. La carga para en el siguiente informe, quizá bastante por encima de tu límite.
- **El coche repite el valor de antes.** Enchufado al 85 % con un límite del 80 %, la carga solo para cuando el coche informe otro número, como el 86 %. La pantalla dice **Esperando un nuevo valor del coche**.
- **Nova acaba de reconectarse al broker.** El valor que devuelve entonces el broker (conservado gracias a `retain: true`) se muestra, pero nunca para una carga. Solo los mensajes nuevos lo hacen.
- **Se cambió la unidad de la autonomía.** Quita el límite y vuelve a fijarlo.

Tras **Reanudar sin límite**, no queda ningún límite. Si una automatización tuya vuelve a fijar el límite una y otra vez, parará la carga cada vez.

Una automatización debe repetir **un solo límite**. Si repite el 80 % y los 300 km, cada uno sustituye al otro: una carga parada vuelve a empezar y luego se para otra vez.

## Cuando el broker rechaza

Si tu broker tiene reglas de acceso, permite a Nova **leer** cada topic del vehículo. Para un archivo de acceso de Mosquitto:

```text
user nova
topic read car/soc
topic read car/range
```

Un topic rechazado se marca en su fila de **Ajustes** > **Coche**.

Con MQTT 3.1.1, un mensaje de más de 512 bytes corta la conexión, y el límite de la casa entonces reduce o pausa la carga. Si el mensaje estaba retenido, bórralo en el broker, o vacía el topic en Nova.

## La carga no se reanuda

El tercer interruptor, **Inicio manual**, es otra cosa: consulta [Iniciar cada carga tú mismo](user-guide.md#iniciar-cada-carga-tú-mismo).

Si la carga se reanuda con normalidad, deja ambas opciones desactivadas. Si no, comprueba antes el temporizador y el límite de carga del propio coche. Si el coche solo vuelve a cargar cuando lo desbloqueas o lo vuelves a enchufar, puede que se haya dormido.

En **Ajustes** > **Coche**, prueba una opción cada vez. Pulsa **Guardar** justo debajo de los interruptores. Los cambios se aplican al momento, sin MQTT.

- **Despertar el coche**. Cuando Nova reanuda la carga y el coche no pide intensidad durante un minuto, Nova pausa, interrumpe brevemente la señal hacia el coche y vuelve a ofrecer potencia. La interrupción dura 10 segundos la primera vez y 30 segundos la segunda. El cargador puede mostrar "Disabled" o "Desactivado" durante cada interrupción. En modo Solar, cada intento espera de nuevo a que haya sol suficiente.
- **Carga corta al enchufar**. Si el coche tendría que esperar al sol o a una franja programada, Nova ofrece hasta 8 A durante 30 segundos de carga antes de esperar. **Esto puede tomar energía de la red**, incluso fuera de tus horas habituales. Prueba esta opción la próxima vez que enchufes. Una pausa manual y el límite de la casa siguen aplicándose.

Los resultados dependen del coche. Tras dos intentos fallidos, la pantalla **Carga** indica que el coche no pide intensidad. Puede estar completamente cargado, esperando su propio temporizador o dormido.

Por favor, [comunica tus resultados en GitHub](https://github.com/KipK/openevse-nova/issues), aunque ninguna de las dos opciones haya ayudado. Indica el modelo y el año del coche, el modo de carga, qué paró la carga y durante cuánto tiempo, las opciones que activaste, y si la carga se reanudó al primer intento, al segundo o nunca.
