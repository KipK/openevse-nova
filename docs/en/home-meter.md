[Français](../fr/home-meter.md) · [All guides](README.md)

# Send your home's electricity meter to Nova

Nova does not measure your house: your electricity meter does. Nova receives its values over your home network using **MQTT**, a common way for devices at home to share values. This page is for whoever sets up your home automation. You need it for [load shedding](load-shedding.md). It also makes energy figures more accurate.

> The examples below are **not yet tested on real hardware**. Take them as a starting point and check the values.

Four words:

- **home automation**: the system that connects the devices of a house, such as Home Assistant;
- **broker**: the program on your network that passes messages on, often part of the home automation;
- **topic**: the name under which one value is sent, for example `nova/meter/grid_power`;
- **retained**: a message the broker keeps and sends again to whoever connects.

Set things up in this order: **MQTT**, then **Measurements**, then **Load shedding**. All are in **Settings** and ask for the installer password.

## Connect to the broker

1. Open **Settings** > **MQTT** and tick **Enable MQTT**.
2. Type the **Broker host (IP address or DNS name, not .local)**, for example `192.168.1.10`, and the **Broker port** (`1883` in most homes). With the Mosquitto add-on, the host is the address of Home Assistant.
3. Fill in **User** and **Password** if the broker asks for them.
4. Leave the other fields as they are and press **Save**.

**Connection** should show `Connected`. If **Last error** says `The broker’s answer could not be read.`, choose **MQTT 3.1.1** under **Protocol**. The connection is not encrypted: keep it on your home network.

## What to send

**One plain number per topic**: `1240` or `230.5`. No unit, no text, no JSON, no decimal comma. Anything else is shown as an error.

| Row in **Measurements** | Value |
|---|---|
| **Grid power** | power of the whole house, car included, in W or VA. Positive when you take power from the grid, negative when you send it |
| **Grid current L1** (with one phase: **Current of the phase the charger is on**) | amps on that phase, car included |
| **Grid current L2**, **Grid current L3** | three phases only |
| **Voltage** (optional) | volts, see [Voltage](#voltage) |
| **Power limit received** (optional) | see [Power limit received](#power-limit-received) |

A power limit needs **Grid power**. A current limit needs the current of each phase the charger uses. Leave the other rows empty.

**Watts, not kilowatts.** For 1.24 kW, send `1240`. If you send `1.24`, load shedding never slows the charge.

**W or VA.** Some meters, such as the French Linky, give VA. Send it as it is: Nova counts 1 VA as 1 W.

**Send at a fixed interval**, even when the value does not change, for example every 30 seconds. Otherwise Nova thinks the meter has stopped.

**Never use a timer that sends the last value again.** A dead meter would look alive, and Nova would keep charging on old numbers.

## Choose the measurements

1. Open **Settings** > **Measurements**.
2. In each row you need, type the topic in **MQTT topic**, exactly as it is sent. Some rows are under **Other measurements**.
3. Press **Save**. Nova forgets the values and waits for new ones. With load shedding on, charging pauses or drops to 6 A meanwhile.

Each row then shows the last value and its age, for example `The house takes 1,240 W from the grid`. Check it: switch a kettle on, and the power should rise by about 2,000 W. If the direction is reversed, change the sign where the value is sent.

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
- **Solar panels**: a Linky's apparent power only shows what you take. Send import minus export instead.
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

## Voltage

Optional. It makes the energy figures more accurate, and load shedding uses it to turn your power limit into amps. Without it, Nova uses **Voltage per phase** from the installer's **System settings**.

Send the voltage of **one phase at the charger**: about 230 V in Europe, 240 V in the US. Not the 400 V between two phases, not the 120 V of a US wall socket.

A wrong value is dangerous for your main breaker. With a limit of 9000 and 3000 W used by the house, on one phase, 230 V allows the car 26 A. If the topic sends `120`, Nova allows up to 50 A.

Nova keeps the last voltage received, even if the meter stops.

## Power limit received

Optional. Your home automation can lower the load shedding limit, for example at peak hours. Type in **Power limit received** the **topic** it uses, not a number.

- Nova uses the lower of this value and your own limit. It can never raise it. `0` pauses charging.
- **Send it retained.** Nova forgets it at each restart and each save of **MQTT** or **Measurements**, and gets a retained one back at once.
- It never expires: to go back to normal, send your normal limit.

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

Under **What Nova sees** in **Load shedding**, **Power limit in use** then shows `4,000 W`.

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
