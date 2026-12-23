# Feeding grid measurements to Nova over MQTT

The recipes below are **not yet verified on hardware**. Treat the YAML as a starting point, not a tested configuration.

Nova, the software in your charger, reads your meter through MQTT, a common way for devices at home to share values. A **broker** is the server on your network that passes the messages on. A **topic** is the name under which one value is sent, for example `nova/meter/grid_power`.

Set things up in this order: **Settings, MQTT** (the connection), then **Settings, Measurements** (the topics), then **Settings, Load shedding** if you want it. Load shedding saved first pauses the charge or drops it to 6 A until its values arrive.

Nova reads up to six values and keeps the latest of each in memory. **Settings, Measurements** shows them. With [load shedding](load-shedding.md) on, the power, current and received power limit lower, pause or restore the charge. The [voltage](#6-voltage) is used for energy figures and, with load shedding, for the power limit.

## 1. The contract: one raw number per topic

Nova does not know or care what produces the numbers. Any source works if it publishes **one raw number per topic**: a meter that publishes raw topics natively (for example Shelly Gen1, `shellies/<id>/emeter/<n>/power`), Home Assistant, Node-RED, zigbee2mqtt attribute topics, a script.

Leave a topic empty and Nova does not subscribe to it. Which ones you need depends on [load shedding](load-shedding.md):

- **Power limit (W or VA)** set in load shedding: the grid power is required.
- **Current limit per phase (A)** set: the grid current is required, L1 alone on a single-phase charger, L1, L2 and L3 on a three-phase charger.
- Everything else is optional.

| Row on **Settings, Measurements** | Unit | What to send |
|---|---|---|
| **Grid power** | W or VA | the power of the whole house, car included. Positive when the house takes power from the grid, negative when it sends power to it |
| **Voltage** | V | the voltage of one phase at the charger (see [Voltage](#6-voltage)) |
| **Grid current L1**; on a single-phase charger it is named **Current of the phase the charger is on** | A | the current on phase 1, or on the phase the charger is on |
| **Grid current L2** | A | three-phase only |
| **Grid current L3** | A | three-phase only |
| **Power limit received** (optional) | W or VA | the most the whole house may draw, car included (see [section 5](#5-power-limit-topic-optional)) |

Each row has one box, **MQTT topic**. Some rows are folded under **Other measurements**.

**W or VA.** Some meters, such as the French Linky, give VA (apparent power) instead of W. Send that value as it is: Nova counts 1 VA as 1 W and shows it in W. The VA figure is never lower than the W figure, so load shedding can only be a little more careful.

**Watts, not kilowatts.** Nova reads watts. If your meter sends kW, multiply by 1000 before you send the value. Example: a house takes 1.24 kW, so send `1240`. If you send `1.24`, Nova reads about 1 W, and load shedding never slows the charge.

**Wrong direction.** **Settings, Measurements** says `The house takes 1,240 W from the grid` or `The house sends 800 W to the grid`. If it says the opposite of the truth, change the sign where the value is sent. In [recipe A](#2-recipe-a-home-assistant-automation-recommended-for-json-only-sources), set `factor: -1` on the grid power.

**kW to W.** In the same place, set `factor: 1000`. If the direction is wrong too, set `factor: -1000`. If your meter's topics go straight to Nova, use recipe A for the grid power instead.

Change only the grid power this way, never the voltage or the currents.

### Payload

- A decimal number: optional spaces, tabs, CR or LF, an optional `+` or `-`, digits, an optional `.` and up to 3 decimals, optional whitespace again. Examples: `12`, `-1234.5`, ` 230.1 `.
- Extra decimals are truncated toward zero, not rounded.
- At most 32 bytes. The value must fit a 32-bit signed integer in thousandths (about 2,147,483 in the unit).
- Anything else is an error, not a value: `unavailable`, `unknown`, an empty payload, `NaN`, exponents (`1e3`), a decimal comma (`12,5`), and **JSON** (`{"current":12}`). JSON is refused on purpose; publish the bare number.
- An error replaces the previous value at once. Nova never keeps showing an older number after a bad payload.

### Topics

- At most 52 bytes each, no `+` or `#` (no wildcards: Nova matches the exact topic), no leading or trailing `/`, not starting with `$`.
- The topics must all differ, and must not be under Nova's own base topic (`nova/<device id>` by default). Nova publishes its own state there.
- Examples: `nova/meter/grid_current_l1` (26 bytes), `shellies/shellyem3-AABBCCDDEEFF/emeter/0/voltage` (48 bytes), `zigbee2mqtt/ZLinky_TIC/rms_current_ph_b` (39 bytes).

### Retained measurements

**Leave Use retained values off.** It is off by default, and most setups need nothing else.

A broker keeps the last **retained** message of a topic and sends it again each time a client subscribes. After a restart or a reconnect of Nova, this is an old measurement, possibly hours old if the source has stopped. A message that arrives later, while Nova stays connected, is live, even when the publisher set the retain flag. **Use retained values** chooses what Nova does with the old message:

- **Off.** Nova ignores every message delivered with the retain flag set. The **Settings, MQTT** page counts it under **Ignored messages**, as `retained`. A source that only publishes retained values and then stops never gives a value. For Nova, publishing with `retain: false` or `retain: true` is then the same.
- **On.** Nova uses the old message as a value and marks it `retained, measurement age unknown`. The age shown is the time since Nova received it, not since it was measured. You get a value right after a connection, without waiting for the next publication (up to 30 s for a ZLinky, see below). The next live message replaces it and removes the mark. A retained message never replaces a live value received since the last connection; it is ignored and counted.

A retained value is a starting value, not a measurement. For load shedding, a retained power or current can only lower the current. It never raises it, never ends a pause and does not count as a fresh value. Publish live values either way. The power limit topic is the exception: see [section 5](#5-power-limit-topic-optional).

Saving **Settings, MQTT** or **Settings, Measurements** clears every value and reconnects. With the option on, the broker's retained messages come back at once, marked retained.

### Broker

- Give the host as an IPv4 address or a DNS name. Names ending in `.local` (mDNS) are refused: use the broker's IP or a DNS name your router resolves.
- The connection is plain TCP, without TLS: it is not encrypted.
- Protocol: MQTT 5 by default. Choose **MQTT 3.1.1** under **Protocol** if the broker does not accept version 5 (**Last error** then shows `The broker’s answer could not be read.`).

### Update period

Nova shows each value with its **age** (for a retained value, the time since Nova received it). Load shedding stops trusting a power or current value older than **Meter value is too old after (seconds)**, a setting on the **Settings, Load shedding** page. Set it to about three times the time between two messages: 90 for one every 30 s.

So **publish every value at a fixed interval, even when it has not changed**. A steady value that is not sent again looks exactly like a dead meter, and the charge pauses or drops to 6 A.

**Never use a timer that republishes the last known value.** It would make a dead meter look alive, and Nova would keep charging on old numbers. Send a value only when the meter sent one.

## 2. Recipe A: Home Assistant automation (recommended for JSON-only sources)

Use this when your source is a Home Assistant entity, for example the ZLinky (Linky TIC to Zigbee) integrated through zigbee2mqtt. Home Assistant republishes only what Nova needs, as raw numbers.

ZLinky update rates seen on one installation (single-phase Linky in standard mode, reporting configured for fast refresh): apparent power (SINSTS) and RMS current (IRMS1) are reported within 2 s when the value changes by more than 100 VA, and otherwise every 30 s (the periodic interval set there; it differs between setups); RMS voltage (URMS1) about once a minute. Some ZLinky attributes are polled only every 600 s by default (`measurement_poll_interval`); check yours, it differs between setups.

A Home Assistant `state` trigger does not fire when a sensor reports the same value again. So this automation listens to the meter's own MQTT message instead. It runs each time zigbee2mqtt publishes, changed or not. When the meter is silent, nothing is sent.

Replace `zigbee2mqtt/zlinky` with your device's topic. Check the value names on the device page in zigbee2mqtt:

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
        - key: apparent_power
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

Notes:

- **Old values inside a new message.** With zigbee2mqtt's `cache_state` option (on by default), each message holds all the device's values, not only the changed ones. So a voltage report also sends the last power and current again, and Nova sees them as new. If one value stops updating while the others continue, Nova cannot tell.
- **Missing values.** A message without a value publishes nothing for it. The age of that value then keeps growing.
- **Keep the z2m device's `retain` option off** (the default). A retained message would be an old value, processed again when Home Assistant restarts.
- **Another source than zigbee2mqtt.** If your sensors are MQTT sensors that you define yourself, set [`force_update: true`](https://www.home-assistant.io/integrations/sensor.mqtt/) on them and use a `state` trigger. Home Assistant then sends an update even when the value is the same. For other integrations, check that the sensor really updates at a fixed interval, even when the value stays the same. If it does not, this automation does not suit that sensor: use the meter's own MQTT messages if it has some.
- **Power on a Linky.** The Linky reports VA, which you can send as it is (see [W or VA](#1-the-contract-one-raw-number-per-topic)). On a site without solar the grid power is always import. With solar production, compute import minus export in the automation and publish the result: positive when the house takes power from the grid, negative when it sends power to it.
- **Three-phase.** Uncomment the `_ph_b` and `_ph_c` lines and fill the **MQTT topic** boxes of **Grid current L2** and **Grid current L3** on **Settings, Measurements**. **Grid power** stays a single total.
- **Retain.** Keep `retain: false` on the published values.
- **Check it.** Run `mosquitto_sub -h <broker> -t 'nova/meter/#' -v` and keep the appliances steady. Each topic must appear again and again at a steady pace. **Meter value is too old after (seconds)** should be about three times the time between two messages.

## 3. Recipe B: zigbee2mqtt raw attribute topics

zigbee2mqtt can publish every attribute on its own raw topic `<base_topic>/<device>/<attribute>`, with no Home Assistant in the path. Nova can subscribe to them directly, for example `zigbee2mqtt/zlinky/apparent_power` or `zigbee2mqtt/zlinky/rms_current`.

In `configuration.yaml`:

```yaml
advanced:
  output: attribute_and_json
```

- Use **`attribute_and_json`**, not `attribute` alone. With `attribute` only, zigbee2mqtt stops publishing the JSON message on `<base_topic>/<device>`, which its Home Assistant integration needs, so the Home Assistant entities stop updating.
- The setting is global: it applies to every zigbee2mqtt device and roughly doubles z2m's MQTT traffic (each state change gives one JSON message plus one message per attribute). Check that your broker and network handle it.
- Names and units are the device's own: the ZLinky exposes `apparent_power` (VA), `rms_current`, `rms_current_ph_b`, `rms_current_ph_c` (A) and `rms_voltage` (V). Check the device page of your adapter for the exact names and the polling rates. Voltage and current come from the same Linky registers as in recipe A, with the same update rates.
- zigbee2mqtt does not set the retain flag on attribute topics by default. Leave it so unless you turn on Nova's **Use retained values** and want a value at once after a connection (section 1); the retained replay of a device that has dropped off the network is old.
- The default z2m device name is the IEEE address (`zigbee2mqtt/0x00158d0001234567/rms_current` is 47 bytes). Rename the device in z2m to keep the topic well under the 52-byte limit.
- Attribute topics carry no sign convention beyond the device's. A Linky gives import only.
- With `cache_state` on (the default), each publication holds all the values, so the old ones are sent again too (see the notes of recipe A). Check the interval as in recipe A.

## 4. Configure and check Nova

Both pages ask for the installer password. Do them in this order, then load shedding: its limits need the values first.

### Connect

In the web interface, open **Settings, MQTT**:

1. Tick **Enable MQTT**. Fill **Broker host (IP address or DNS name, not .local)**, for example `192.168.1.10`, and **Broker port** (1883 by default). Fill **User** and **Password** if the broker needs them. The stored password is never shown. Saving without a user also removes the password.
2. **Protocol**: leave **MQTT 5 (default)**, or pick **MQTT 3.1.1** (see [Broker](#broker)).
3. Leave **Client id** and **Base topic for published values** empty for the defaults (`nova-<device id>` and `nova/<device id>`), or set your own. Nova publishes `online`/`offline` (retained) on `<base>/availability`.
4. Press **Save**.

Then read **Connection**, below the form:

- `Connected` once the broker accepts. `Paused for a firmware update` only during a firmware upload, and until the next restart. `Waiting to retry`: **Last error** says why, for example `The broker refused the user or password.` or `The broker name was not found.`
- **Ignored messages**: `retained` (retained messages that did not become a value), `unknown topic` (the broker sent a topic Nova did not ask for), `too large` (a message above 512 bytes).

### Choose the measurements

Open **Settings, Measurements**:

1. In each row you need, type the topic in **MQTT topic**, exactly as your source sends it. For example, `nova/meter/grid_power` in **Grid power**. Leave the other rows empty. A refused topic is marked and nothing is saved.
2. Leave **Use retained values** off (see [Retained measurements](#retained-measurements)).
3. Press **Save**. Nova reconnects and clears every value. With load shedding on, charging pauses or drops to 6 A until new values arrive. This can take more than a minute. They appear at the next message on each topic.

Each row then shows the last value and its age, for example `The house takes 1,240 W from the grid · 0:04 ago`. It can also show:

- `Not set up`: the row has no topic.
- `Nothing arrived yet.`: no message since the last connection.
- A sentence such as `The topic receives a value that is not a number`.
- `retained, measurement age unknown`: this is the broker's old message. The measurement may be much older than the age shown. The next live message replaces it.

### Quick test

Without any source, from any machine with `mosquitto_pub`:

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

With `nova/meter/grid_current_l1` in the **Grid current L1** row, **Settings, Measurements** shows `12.5 A` with an age of a few seconds. After publishing `unavailable`, it shows `The topic receives a value that is not a number`.

To check the retain option, publish with `-r` and then force a reconnect by saving **Settings, Measurements** again (a session that is already connected receives its own `-r` publication as a live message, without the flag):

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_current_l1 -m 12.5
```

- Option **off**: after the save, there is no value, and the `retained` count under **Ignored messages** on **Settings, MQTT** grew by one (one per retained topic). The next live publication gives a value.
- Option **on**: after the save, the value `12.5` shows at once, marked retained, and the `retained` count did not grow. A plain `mosquitto_pub -t nova/meter/grid_current_l1 -m 12.6` then replaces it, and the mark goes.

### If the settings were lost

If Nova shows the warning `MQTT settings unreadable`, the broker settings and all the topics are gone. MQTT is off.

1. Open **Settings, MQTT**, enter the connection again and save.
2. Open **Settings, Measurements**, enter every topic again and save. Do not forget **Power limit received**: for example, you had 4000 W sent there and a **Power limit (W or VA)** of 9000. Without its topic, Nova allows 9000 W, and no message tells you.

## 5. Power limit topic (optional)

Use this to lower the power limit of load shedding from your home automation, for example at peak hours. On **Settings, Measurements**, open **Other measurements** and find **Power limit received**. Type in its **MQTT topic** box the name of the topic your home automation uses, not a number. Leave it empty if you do not need it.

- Publish a number in W or VA. Nova uses the lower of this number and **Power limit (W or VA)** of load shedding. It can only lower the limit, never raise it. `0` pauses charging.
- **Publish it retained.** "Retained" means the broker keeps the last message and hands it to Nova again when Nova reconnects. Nova forgets the received limit at each restart and each time you save **Settings, MQTT** or **Settings, Measurements**. Until it arrives again, only **Power limit (W or VA)** applies. Nova accepts this retained value even with **Use retained values** off.
- The limit never expires. To go back to your normal limit, publish your normal limit again. A text such as `unavailable` keeps the last limit.

To check it, open **Settings, Load shedding**. Under **What Nova sees**, **Power limit in use** shows the limit Nova applies now.

Example: your **Power limit (W or VA)** is 9000 and you want 4000 W at peak hours. Put `nova/meter/grid_power_limit` in the box, then publish:

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

**Power limit in use** then shows `4,000 W`.

## 6. Voltage

The **Voltage** row makes Nova's energy count more accurate. Load shedding also uses this voltage for the power limit, to turn watts into amps. Without it, Nova counts energy with the voltage set in **Settings, Installer**: **Voltage per phase (V, line to neutral in three-phase)**. With it, Nova uses the real voltage of your supply.

- Publish the voltage the charger itself is supplied with: about 230 V in Europe, 240 V on a US 240 V charger. In the US, do not publish the 120 V of a wall socket. In Europe, do not publish the 400 V between two phases.
- Check this value if you use load shedding. If it is much too low, the charger can take more than your power limit allows. If it is much too high, the charge also slows down too little: when the house goes over the limit, coming back under it takes several steps.
  Example: the power limit is 9000 W and the house uses 3000 W without the car, on one phase. At 230 V, Nova allows the car 26 A. If the topic wrongly sends 120, Nova allows 50 A (or the charger's maximum, if lower), far more than your limit.
- Nova keeps the last value it received, even if your meter stops sending.
- Nova goes back to the configured voltage after a restart, after you save **Settings, MQTT** or **Settings, Measurements**, and until the first value arrives.
- The voltage changes the energy figures, in Nova and on the charger's display. With load shedding, it also changes how many amps your power limit allows.

## 7. Late values

Some meters send their amps later than their watts. Old amps slow load shedding down and can pause the charge for no reason. To check yours, without the car charging:

1. Watch the power (W) and the current (A) on **Settings, Measurements**.
2. Switch on a large appliance, such as a kettle. Switch it off a minute later.
3. After each switch, multiply the amps by the volts (about 230) and compare the result with the watts. With three phases, do this for each phase and add the results. The result may be a little above the watts, but both must go up and down together.

Example: you switch the kettle off and the power drops to 500 W, but several seconds later the current still shows 7 A (about 1,600 W). The amps are late. In that case, leave **Current limit per phase (A)** empty in load shedding and use only **Power limit (W or VA)**. With three phases, no single phase is then protected.
