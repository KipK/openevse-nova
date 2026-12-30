[Français](../fr/vehicle.md) · [All guides](README.md)

# My car’s battery

[Charging does not resume after a pause?](#charging-does-not-resume) The two options for this work without MQTT.

Nova can show your car’s battery level or range, and stop a charge at 80 % or at 300 km.

Nova does not talk to the car. Something in your home must already know these values, for example the Home Assistant integration of your car, or TeslaMate, and send them over MQTT or [over HTTP](#send-the-values-over-http).

## What you need

- Nova [connected to your MQTT broker](home-meter.md#connect-to-the-broker), or a [token for HTTP](home-meter.md#the-token).
- Over MQTT, one **topic** (a message name) for each value you have. Each message holds only a number.

| Value | Send | Example |
|---|---|---|
| Battery level | percent, 0 to 100 | `62` |
| Range | km or miles, 0 to 2000 | `312.5` |
| Charge time left | **seconds** | `5400` for 1 h 30 |
| The car’s own charge limit | percent, 0 to 100 | `90` |

All four are optional. Do not send text, a unit or JSON: `62 %` and `{"level": 62}` are not read.

## Set the topics

1. In Nova, open **Settings** > **Vehicle** with the installer password.
2. For each value you have, choose **Source** > **MQTT** and enter its topic, for example `car/soc` and `car/range`. For HTTP, choose **HTTP** and see [below](#send-the-values-over-http).
3. For the range, choose **km** or **mi**, the unit your sender uses. Nova does not convert.
4. Press **Save**.

With MQTT on, saving makes Nova reconnect to the broker. With load shedding on and the meter over MQTT, charging can pause for a moment.

## Send the values from Home Assistant

Create a new automation, open it as YAML and paste this. Replace the two sensor names with those of your car.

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

- It sends a value when it changes, and skips `unavailable` and `unknown`.
- `retain: true` lets the broker keep the last value, so that Nova shows it after a restart.

### Time left

Nova shows it only **during a charge**, as soon as your car sends a new value. The rest of the time it is unknown in Home Assistant, even if the broker keeps an old value: it would no longer be right.

Nova expects **seconds**. If your car gives **hours**, create a **second** automation for the time left only, and do not change the first one:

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

Then enter `car/time_left` in Nova.

### With TeslaMate

TeslaMate already sends `battery_level`, `est_battery_range_km` and `charge_limit_soc` as numbers: enter its topics in Nova. Its `time_to_full_charge` is in hours. Convert it with this automation, then enter `car/time_left` in Nova:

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

## Send the values over HTTP

First [create a token](home-meter.md#the-token), then choose **HTTP** for each value in **Settings** > **Vehicle** and press **Save**. Read the warning about HTTP with the token.

```sh
curl -X POST http://<charger address>/api/v1/inputs/vehicle \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"soc_pct": 62}'
```

The fields are `soc_pct` (battery, %), `range_km` or `range_mi` (the unit chosen on the page), `charge_time_left_s` (**seconds**) and `charge_limit_pct` (%). Decimals are accepted. Send `null` when the car no longer gives a value: Nova stops showing it at once.

**Send a value only when it changes.** A repeated old value looks new and can stop a charge too early. Check the value and its age on the page.

### From Home Assistant

Put the token in `secrets.yaml` as [for the meter](home-meter.md#from-home-assistant), and add this to `configuration.yaml`:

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

If you already have a `rest_command:` line, add only what is under it. Restart Home Assistant, then create this automation with your two sensors:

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

It sends a value when it changes, `null` when it becomes `unavailable` or `unknown`, and one message after the other. In miles, write `range_mi`.

After a restart of the charger or a save of its settings, a value comes back at its next change.

## What you see

While a car is plugged in, the **Charging** screen shows its battery level, or else its range. **Details** shows every value and when it arrived.

A greyed value is more than an hour old, or of unknown age. After 24 hours without news, Nova stops showing it. Unplugging does not erase the values.

**One car per charger.** Nova cannot tell which car is plugged in. With two cars, the topics must be about the one that charges.

## Stop at a battery level or a range

1. Open **Charging limit** > **This charge**.
2. Choose **Battery** or **Range**. They appear only while Nova has the value.
3. Set the amount and tap **Apply limit**.

The screen shows for example **62 / 80 %**. Unplugging removes the limit. If the car’s own limit is lower, the car stops first.

If the car goes silent, **the charge goes on**. A limit is a comfort: your car still protects its battery.

## When a limit does not stop, or stops late

Nova stops only on a **new** value sent after you plug in.

- **The car reports rarely**, or sleeps. The charge stops at the next report, possibly well above your limit.
- **The car repeats the value from before.** Plugged in at 85 % with a limit of 80 %, the charge stops only when the car reports another number, such as 86 %. The screen says **Waiting for a new value from the car**.
- **Nova has just reconnected to the broker.** The value that the broker gives back then (kept thanks to `retain: true`) is shown, but never stops a charge. New messages do.
- **The unit of the range was changed.** Remove the limit and set it again.

After **Resume without limit**, no limit is left. If an automation of yours sets the limit again and again, it will stop the charge again.

An automation should repeat **one limit only**. If it repeats both 80 % and 300 km, each replaces the other: a stopped charge starts again, then stops again.

## When the broker refuses

If your broker has access rules, allow Nova to **read** each vehicle topic. For a Mosquitto access file:

```text
user nova
topic read car/soc
topic read car/range
```

A refused topic is marked on its row in **Settings** > **Vehicle**.

With MQTT 3.1.1, a message over 512 bytes cuts the connection, and load shedding then slows or pauses charging. If the message was retained, delete it on the broker, or empty the topic in Nova.

## Charging does not resume

The third switch there, **Wait for Start**, is something else: see [Start each charge yourself](user-guide.md#start-each-charge-yourself).

If charging resumes normally, leave both options off. Otherwise, check the car’s own timer and charge limit first. If the car only starts again when you unlock it or plug it back in, it may have fallen asleep.

In **Settings** > **Vehicle**, try one option at a time. Press **Save** just below the switches. Changes apply immediately, without MQTT.

- **Wake the car**. When Nova resumes charging and the car asks for no current for a minute, Nova pauses, briefly interrupts the signal to the car and offers power again. The interruption lasts 10 seconds on the first try and 30 seconds on the second. The charger may display “Disabled” during each interruption. In Solar mode, each try waits for enough sun again.
- **Short charge at plug-in**. If the car would have to wait for sun or a scheduled slot, Nova offers up to 8 A for 30 seconds of charging before it waits. **This may draw power from the grid**, even outside your usual hours. Try this option the next time you plug in. A manual pause and load shedding still apply.

Results depend on the car. After two failed tries, the **Charging** screen says the car is asking for no current. It may be fully charged, waiting for its own timer or asleep.

Please [report your results on GitHub](https://github.com/KipK/openevse-nova/issues), even if neither option helped. Include the car’s model and year, the charging mode, what paused the charge and for how long, the options you enabled and whether charging resumed on the first try, on the second or never.
