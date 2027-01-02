[Français](../fr/home-meter.md) · [All guides](README.md)

# Connect your electricity meter to Nova

This guide is for the person setting up home automation. To understand charging without changing settings, see [Load shedding](load-shedding.md) or [Solar charging](solar-charging.md).

> Check readings before enabling load shedding or solar charging.

Your home automation can send readings in two ways: over **MQTT**, or over **HTTP** (without a broker). In **Settings**, use the installer password to [connect MQTT](#connect-to-the-broker) or [create a token for HTTP](#send-the-values-over-http), then [choose measurements](#choose-the-measurements). Check that readings arrive regularly before moving on to **Load shedding** or **Solar**.

## Which example fits your setup?

- [Meters that already publish numbers over MQTT](#meters-that-send-by-themselves)
- [Linky with Home Assistant](#home-assistant-automation) and [changes for solar panels](#linky-with-solar-panels)
- [Home battery or solar panels with Home Assistant](#send-battery-and-panel-values-from-home-assistant)
- [Solar with zero export](#zero-export)
- [Send over HTTP, without MQTT](#send-the-values-over-http)
- [A meter that says "limit exceeded"](#send-the-limit-exceeded-signal)

**MQTT** lets devices exchange messages. The **broker** forwards them. Each reading has a name, its **topic**, such as `nova/meter/grid_power`. The broker stores **retained** messages and sends them again on connection.

## Connect to the broker

1. Open **Settings** > **MQTT** and tick **Enable MQTT**.
2. Type the **Broker host (IP address or DNS name, not .local)**, for example `192.168.1.10`, and the **Broker port** (`1883` in most homes). With the Mosquitto add-on, the host is the address of Home Assistant.
3. Fill in **User** and **Password** if the broker asks for them.
4. Leave the other fields as they are and press **Save**. Later, if you change the broker address or port, type the password again (or clear it): Nova does not send it to a new address by itself.

**Connection** should show `Connected`. If **Last error** says `The broker’s answer could not be read.`, choose **MQTT 3.1.1** under **Protocol**.

## Encrypt the connection

Without encryption, someone on your network can read the broker password and your readings. Turn encryption on if other people use your network, or if the broker is not in your home. In a home network that you trust, you can do without it. The broker must offer **TLS 1.3**. The Mosquitto add-on of Home Assistant does, once it has a certificate.

Nova checks the broker’s certificate before it connects. What you give Nova depends on where that certificate comes from:

| The broker’s certificate | File to choose in Nova |
|---|---|
| Let’s Encrypt | none |
| Another public authority (ZeroSSL, Sectigo, DigiCert…) | the **root** certificate of that authority |
| Made by you | the certificate of your own authority, `ca.crt` below |

Once you give a certificate, Nova accepts nothing else: Let’s Encrypt certificates are then refused, until you remove it.

**If your broker already has a Let’s Encrypt certificate** (for example the one of your Home Assistant address): in Nova, type that name as the broker host, tick **Encrypted connection (TLS)**, type the MQTT password again if you have one (the port changes), and press **Save**. There is no file to choose. That name must also lead to your broker from your home network.

**If its certificate comes from another public authority**: download the root certificate from the website of that authority. It sometimes comes with your certificate, under a name like `root` or `CA`. In Nova, do as for Let’s Encrypt, and choose this file too before you press **Save**. It must hold one certificate only: `fullchain.pem`, for example, holds several and is refused. When you renew the broker’s certificate, nothing changes in Nova as long as the root stays the same.

**If not, make your own certificate.** You need a computer with OpenSSL 3, for example a Linux computer. On Windows, use Git Bash, installed with Git for Windows, and type `export MSYS_NO_PATHCONV=1` first. On macOS, install `openssl@3` with Homebrew and write `$(brew --prefix openssl@3)/bin/openssl` instead of `openssl`. In this example the broker is at `192.168.1.10`: put your own address. For a name, write `DNS:` and the name instead of `IP:` and the address.

1. In an empty folder, run these two commands. The first makes your own **authority**, the second the broker’s certificate, signed by it. Both last ten years.

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My home authority" -keyout ca.key -out ca.crt
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My broker" -addext "subjectAltName=IP:192.168.1.10" -addext "basicConstraints=critical,CA:FALSE" -CA ca.crt -CAkey ca.key -keyout mqtt-key.pem -out mqtt-cert.pem
```

2. Copy `mqtt-cert.pem` and `mqtt-key.pem` into the `ssl` folder of Home Assistant.
3. In the settings of the Mosquitto add-on, set **certfile** to `mqtt-cert.pem` and **keyfile** to `mqtt-key.pem`, then restart the add-on. Do not replace other files of the `ssl` folder: Home Assistant may use them.
4. In Nova, open **Settings** > **MQTT**. The broker host must be exactly the address or name of step 1. Tick **Encrypted connection (TLS)**: the port changes to `8883`. Because of that, type the MQTT password again if you have one. Choose the file `ca.crt`, then press **Save**.

Keep `ca.key` in a safe place, and do not copy it anywhere: whoever has it can imitate your broker. The files whose name contains `key` stay secret, and Nova never asks for them.

**Give Nova the authority (`ca.crt`), not the broker’s certificate.** You can then renew the broker’s certificate without touching Nova. If all you have is a broker certificate that signed itself, Nova accepts that file too, until it is renewed.

Good to know:

- Nova accepts **ECDSA P-256 or P-384** keys and **RSA** keys of 2048 to 4096 bits. It takes one certificate per file, in PEM or DER.
- The broker must send a short chain: its certificate and one or two authorities, about 4,000 bytes in all. Nova refuses a longer chain.
- To check dates, Nova needs the time. Without Internet, see the time server on the **Network** page.
- Changing or removing the certificate needs the installer password, even if the MQTT page is open. To turn encryption off, type the MQTT password again.
- If you let everyone open the MQTT page (**Access**), anyone on your network can change the broker settings.
- If Nova restarts again and again after you turn encryption on, stop the broker, then turn encryption off in Nova.

## What to send

**One plain number per topic** (except the [limit exceeded signal](#send-the-limit-exceeded-signal)): `1240` or `230.5`. No unit, no text, no JSON, no decimal comma. Anything else is shown as an error.

| Row in **Measurements** | Value |
|---|---|
| **Grid power** | power of the whole house, car included, in W or VA. Positive when you take power from the grid, negative when you send it |
| **Grid current L1** (with one phase: **Current of the phase the charger is on**) | amps on that phase, car included |
| **Grid current L2**, **Grid current L3** | three phases only |
| **Battery power** (solar charging with a home battery) | see [Battery power](#battery-power) |
| **Solar power for the car** (solar charging) | see [Solar power for the car](#solar-power-for-the-car) |
| **Voltage** (optional) | volts, see [Voltage](#voltage) |
| **Power limit received** (optional) | see [Power limit received](#power-limit-received) |
| **Limit exceeded signal** (optional) | `ON` or `OFF`, not a number: see [Send the limit exceeded signal](#send-the-limit-exceeded-signal) |

A power limit needs **Grid power**. A current limit needs the current of each phase the charger uses. Leave the other rows empty.

**Watts, not kilowatts.** For 1.24 kW, send `1240`. If you send `1.24`, load shedding never slows the charge.

**W or VA.** Some meters, such as the French Linky, give VA. Send it as it is: Nova counts 1 VA as 1 W. For load shedding, this is on the careful side. For solar charging it is not always: what you send to the grid can look bigger than it is. Without a battery, or with **Car first**, this is fine. With **Battery first**, Nova needs a value in W, or [the correction](#linky-with-solar-panels). If you have a meter in W, prefer it.

**Send at a fixed interval**, even when the value does not change, for example every 30 seconds. Otherwise Nova thinks the meter has stopped.

**Never use a timer that sends the last value again.** A dead meter would look alive, and Nova would keep charging on old numbers. A timer is safe only if it first checks that the sensor still reports, as [here](#send-battery-and-panel-values-from-home-assistant).

## Choose the measurements

1. Open **Settings** > **Measurements**.
2. In each row you need, choose **Source**: **MQTT**, then type the topic in **MQTT topic**, exactly as it is sent; or [**HTTP**](#send-the-values-over-http). Leave the others **Disabled**. Some rows are under **Other measurements**. You can mix both.
3. Press **Save**. Nova forgets the values and waits for new ones. With load shedding on, charging pauses or drops to 6 A meanwhile.

Each row then shows the last value and its age, for example `The house takes 1,240 W from the grid`. Check it: switch a kettle on, and the power should rise by about 2,000 W. If the direction is reversed, change the sign where the value is sent.

**Ignored messages** includes retained readings, unknown topics and oversized messages. A few retained messages on connection are normal.

## Home Assistant automation

Home Assistant does not send values by itself: it needs an automation. This one is for a Linky meter read by a ZLinky through zigbee2mqtt. It runs each time the meter sends a message, and only then.

Replace `zigbee2mqtt/zlinky` with your device's topic, and check the value names on its page in zigbee2mqtt:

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

- **Sign and unit**: change `factor` on the grid power only, never on voltage or current. Use `-1000` for both kW and a reversed direction.
- **Three-phase Linky in standard mode**: `apparent_power` is phase 1 only. Replace it with `total_apparent_power`, or load shedding will see about a third of what the house uses.
- **Solar panels**: a Linky's apparent power only shows what you take. See [Linky with solar panels](#linky-with-solar-panels).
- **Keep `retain: false`**, and keep the zigbee2mqtt device's `retain` option off.
- **Old values**: with zigbee2mqtt's `cache_state` option (on by default), each message repeats all values. If one stops updating while others go on, Nova cannot tell.
- **Sensors of your own**: set [`force_update: true`](https://www.home-assistant.io/integrations/sensor.mqtt/) and use a `state` trigger, so that the same value is sent again.

## Meters that send by themselves

A meter that sends plain numbers over MQTT needs no home automation: type its topic in Nova. Example for a Shelly Gen1: `shellies/<id>/emeter/0/power`.

zigbee2mqtt can also send each value on its own topic. In its `configuration.yaml`:

```yaml
advanced:
  output: attribute_and_json
```

Then use topics such as `zigbee2mqtt/zlinky/apparent_power` (three-phase in standard mode: `total_apparent_power`) or `zigbee2mqtt/zlinky/rms_current`. A ZLinky reads some values only every 600 seconds unless you change its `measurement_poll_interval`: check that each value you use arrives about every 30 seconds. Do not use `attribute` alone: Home Assistant would stop updating. This setting applies to all your Zigbee devices and about doubles their messages. Keep topics short (52 characters at most): rename the device if needed.

## Linky with solar panels

For solar charging, **Grid power** needs one value with a sign: what you take **minus** what you send. Never send the two on two topics.

With a ZLinky in zigbee2mqtt, what you take is `apparent_power` and what you send is `injected_v_a`. In the [automation above](#home-assistant-automation), delete the three lines of `apparent_power` (`key`, `topic`, `factor`), so that only one automation sends **Grid power**. Then add this one:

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

- Check on the device page that both values exist. They exist only with the Linky in standard mode. Both must arrive about every 30 seconds: see `measurement_poll_interval` [in the meter settings](#meters-that-send-by-themselves).
- **Three-phase Linky**: use `total_apparent_power` for what you take. `apparent_power` is phase 1 only.
- **Battery first, with no meter in W**: take 300 off what you send. Replace the `payload` lines with:

```yaml
          payload: >
            {{ trigger.payload_json.apparent_power
               - ([trigger.payload_json.injected_v_a - 300, 0] | max) }}
```

  If the battery system has its own grid reading, in W with a sign, send that one as **Grid power** instead.

## Battery power

One value in W: **positive** when the battery supplies the house, **negative** when it charges. This is also the sign Home Assistant uses for its energy dashboard. If your sensor does the opposite, change the sign. For kW, multiply by 1000.

If your battery or inverter sends a plain number over MQTT itself, just type its topic in Nova. If not, use the automation below.

## Solar power for the car

Used when **What Nova follows** is **Solar power for the car**. Nova uses the value as it is: it does not subtract the house or the battery.

- **The power of your panels** is enough if you send power to the grid but your meter does not show it. Nova does not deduct household use, so you may draw more grid power.
- **With a limited or zero export**, do not send the panels' power: see [Zero export](#zero-export).

## Send battery and panel values from Home Assistant

Replace `sensor.battery_power` and `sensor.solar_power` with your sensors, and delete the part you do not need.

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

The automation sends every 30 seconds, but **only while the sensor itself is still reporting**. Do not remove this check: without it, a dead sensor looks alive, and the car charges from the grid.

Test it: unplug the source, wait 3 minutes, and check in **Measurements** that the value stops arriving. Some integrations go on giving an old value as new; do not use such a sensor. A sensor that reports only when its value changes stops being sent when it is steady, and charging pauses.

An inverter that switches off at night sends nothing then. Nova says that it has no recent value: this is normal.

## Zero export

With zero export, the unused sun shows on no meter. Home Assistant must work out the power the car may use, and send it as **Solar power for the car**:

**what the panels could give now − the house without the car − what the battery needs first − a margin**

- **What the panels could give**: the potential power that your inverter reports, a solar forecast for this moment, or a light sensor on the roof converted to watts. The power your panels produce now is **not** it.
- **The house without the car**: your meter counts the car. Take it off, or charging stops by itself again and again.
- **The battery**: take off what it should get first. Take off nothing to let the car go first. Nova ignores its own **Home battery** setting here.
- **Accepted grid power**: do not add it. Nova does.
- **Two chargers**: share the power between them.

Nova publishes the car's power. Add it to Home Assistant in `configuration.yaml`, then restart Home Assistant. Replace `nova/<device id>` with the **Base topic for published values** of the **MQTT** page:

```yaml
mqtt:
  sensor:
    - name: "Nova charge power"
      state_topic: "nova/<device id>/power_w"
      unit_of_measurement: "W"
      device_class: power
      force_update: true
```

Keep `force_update: true`: without it, Home Assistant does not record a value that stays the same, and the automation below stops sending. The same applies to your own MQTT sensors.

Then this automation. Replace `sensor.solar_possible_power` and `sensor.house_power` with your own sensors, and `sensor.nova_charge_power` if the car's sensor has another name. All three must be in W.

`sensor.house_power` is **not** the value of the grid meter. It is all that the appliances of the house use, wherever it comes from (panels, battery or grid), car included, **without** what charges the battery.

If a name is wrong, nothing is sent, with no error message. Check that **Solar power for the car** shows a value in **Measurements**. If it does not, look up each name in the list of states of Home Assistant.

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

For a battery that should be charged first, the `battery` line can look like this (2,000 W until it is 95 % full):

```yaml
        {% set battery = 2000 if states('sensor.battery_level') | float(0) < 95 else 0 %}
```

**A forecast** changes less often than every 90 seconds. Give its line its own limit, a little more than the time between two of its updates (for hourly updates, `timedelta(minutes=70)`), and take a bigger margin. It remains an estimate.

## Send the limit exceeded signal

Optional. Use it if your meter says when your subscribed power is exceeded. It only acts while load shedding is on. What Nova does with it: [The limit exceeded signal](load-shedding.md#the-limit-exceeded-signal).

1. In **Settings** > **Measurements**, open **Other measurements**. Under **Limit exceeded signal**, choose the **Source**. For MQTT, enter the **MQTT topic**, for example `nova/meter/grid_overrun`. Then **Save**.
2. Over MQTT send `ON` or `OFF` (`true`/`false` and `1`/`0` work too). Over HTTP send `true`, `false`, or `null` if the value is lost.
3. Check that the row shows **Yes** or **No**, with a recent age.

Rules:

- Take it **from the same message** as the meter values, and send it **with each one**, on and off alike.
- **Never from a timer** that repeats the last state: a dead meter would look alive.
- **Not retained.** Nova ignores a retained signal.
- **One sender only.** With two, the last message wins.

With Home Assistant, add this at the end of the `actions` of the [meter automation](#home-assistant-automation). It suits a Linky in standard mode read by a ZLinky (`status_register_breakout`, `depassement_ref_pow`). For another meter, replace `(trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow')`, in both places, with `trigger.payload_json.get('name')`, where `name` is the name of the "limit exceeded" value in your meter's messages. That value must be in every message:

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

**Over HTTP**, send the signal **in a request of its own**: if it cannot be read, the power value still arrives. With the [token](#the-token) and `secrets.yaml` of [From Home Assistant](#from-home-assistant), add this command under `rest_command:` in `configuration.yaml`, then restart Home Assistant:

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

Then this automation, which runs on each message of the meter:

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

## Voltage

Optional. It makes the energy figures more accurate, and load shedding uses it to turn your power limit into amps. Without it, Nova uses **Voltage per phase** from **Settings** > **Electrical installation**.

Send the voltage of **one phase at the charger**: about 230 V in Europe, 240 V in the US. Not the 400 V between two phases, not the 120 V of a US wall socket.

A wrong value is dangerous for your main breaker. With a limit of 9000 and 3000 W used by the house, on one phase, 230 V allows the car 26 A. If the topic sends `120`, Nova allows up to 50 A.

Nova keeps the last voltage received, even if the meter stops.

## Power limit received

Optional. Your home automation can lower the load shedding limit, for example at peak hours. Type in **Power limit received** the **topic** it uses, not a number.

- Nova uses the lower of this value and your own limit. It can never raise it. `0` pauses charging.
- **Over MQTT, send it retained.** Nova forgets it at each restart and each save of **MQTT** or **Measurements**, and gets a retained one back at once.
- **Over HTTP, send it once per change** (`grid_power_limit_w`). After a restart or a save, only your own limit applies until it is sent again. You may send it again from time to time to get it back sooner.
- It never expires: to go back to normal, send your normal limit.

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

Under **What Nova sees** in **Load shedding**, **Power limit in use** then shows `4,000 W`.

## Send the values over HTTP

Use this if you have no MQTT broker, or if your sender prefers HTTP. The values, units and signs are the same as over MQTT.

1. [Create a token](#the-token).
2. In **Settings** > **Measurements**, choose **HTTP** as **Source** for each value you send, then **Save**. Each row then shows the address and the name of the value (the *field*).
3. Send the values, as below.
4. Check the row: it shows the value and its age. Switch a kettle on: the grid power should rise by about 2,000 W.

```sh
curl -X POST http://<charger address>/api/v1/inputs/measurements \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"grid_power_w": 2300}'
```

`<charger address>` is the address you type to open the Nova page, preferably its IP address. The charger answers `{"accepted":true}`.

| Field | Value |
|---|---|
| `grid_power_w` | house power in W or VA: positive taken from the grid, negative sent to it |
| `grid_current_l1_a`, `grid_current_l2_a`, `grid_current_l3_a` | amps on each phase |
| `grid_voltage_v` | volts, see [Voltage](#voltage) |
| `grid_power_limit_w` | see [Power limit received](#power-limit-received) |
| `battery_power_w` | positive: the battery supplies the house; negative: it charges |
| `solar_power_w` | [solar power for the car](#solar-power-for-the-car) |
| `grid_overrun` | `true` or `false`: the [limit exceeded signal](#send-the-limit-exceeded-signal) |

- **Decimals are fine**: `2300.5`. A plain number, with a dot, no quotes and no unit.
- **W, never kW.** For 2.3 kW send `2300`. If you send `2.3`, Nova believes the house uses 2 W: load shedding no longer protects your main breaker.
- **Several values** can go in one message: `{"grid_power_w": 2300, "grid_voltage_v": 231}`. If one is refused, none is taken.
- **A lost value**: send `null`, for example `{"grid_power_w": null}`. Nova then reacts at once, as if the meter had stopped. The last voltage and received power limit stay in use.
- **How often**: as over MQTT, at a fixed interval, for example every 30 seconds, and only fresh values. If the values stop, Nova applies what you chose for a stopped meter, after the delay set in **Load shedding**.
- **During a firmware update** of the charger, a message can be refused. Send the next one with a fresh value. Never keep an old value to send it later.

### The token

The token is a long secret that lets a sender give values to the charger.

1. Open **Settings** > **Access**. Under **HTTP token**, press **Create a token**.
2. Type the installer password and confirm.
3. Press **Copy** at once: the token is shown only once.

- There is **one token** for all senders, and it does not expire. It stays after a restart or a password change. A factory reset removes it.
- It can **only send values**. It cannot change a setting or control the charge.
- **Replace the token** if you lost it or think someone saw it. The old one stops at once: give the new one to every sender.
- **Revoke the token** when you no longer use HTTP. Values already received grow old as if the sender had stopped. The last voltage and the last received power limit stay in use until a restart or a save of the settings.

HTTP is **not encrypted**: someone on your local network can read the token, send it again, or send false values. Use it only on a network you trust, and never open it to the Internet.

### From Home Assistant

This sends one sensor every 30 seconds, unchanged. Put the token in `secrets.yaml`, after the word `Bearer`:

```yaml
nova_authorization: "Bearer <token>"
```

In `configuration.yaml`, then restart Home Assistant:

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

Then this automation:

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

- The command sends `sensor.grid_power` as it is: it must be **in W**, with the sign of the table. If it is not, replace the **whole last line** of `payload` with the one line that fits:
  - in kW: `{"grid_power_w": {{ (value | float * 1000) | round(1) if is_number(value) else 'null' }}}`
  - in W, sign the other way round: `{"grid_power_w": {{ (value | float * -1) | round(1) if is_number(value) else 'null' }}}`
  - in kW **and** sign the other way round: `{"grid_power_w": {{ (value | float * -1000) | round(1) if is_number(value) else 'null' }}}`
- A sensor that is `unavailable` or `unknown` is sent as `null`.
- A sensor that no longer reports is **not sent**: an old value never looks fresh. Do not remove this check.
- `mode: single` never starts a second message while one is still on its way, and `timeout: 5` gives up after 5 seconds.
- **For another value**, make a second command and a second automation the same way, so that each sensor has its own check. Not for the power limit: it is sent once per change, not every 30 seconds.

Home Assistant shows no error when the charger refuses a message: look at **Settings** > **System** > **Logs** for `Status code`, and see [Troubleshooting](troubleshooting.md#values-sent-over-http).

## Late values

Some meters send their amps later than their watts, which slows or pauses charging for no reason. To check, while the car is not charging:

1. Watch power and current in **Measurements**.
2. Switch a kettle on, then off a minute later.
3. Amps times about 230 should move together with the watts (on three phases, add the three).

If the amps lag behind, leave **Current limit per phase (A)** empty and use the power limit only. With three phases, no single phase is then protected.

## If the settings were lost

If Nova shows **MQTT settings unreadable**, MQTT is off and the settings are gone. Enter **MQTT** again and save, then every topic in **Measurements**. Do not forget **Power limit received**: without it, only your own limit applies, and nothing tells you.

## More details

**Retained values.** Leave **Use retained values** off. A retained message can be hours old. When off, Nova ignores it and counts it under **Ignored messages**. When on, Nova shows it as `retained, measurement age unknown`; for load shedding it can only lower the current. **Power limit received** is accepted either way.

**Topics.** No `+` or `#`, no `/` at either end, no `$` at the start, each used once. They must not be under Nova's own **Base topic for published values** (`nova/<device id>` unless you change it). Nova publishes `online` or `offline` on `<base>/availability`.

**Test without a meter.** With `nova/meter/grid_current_l1` in the L1 row, this shows `12.5 A`:

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

If the broker asks for a password, add `-u <user> -P <password>` to the test commands.
