# Feeding grid measurements to Nova over MQTT

Status: written for change `m2-mqtt-client` (task 8.1). The recipes below are **not yet verified on hardware**. The owner checks them at L3 in task 9.1; until then treat the YAML as a starting point, not a tested configuration.

Nova subscribes to up to five MQTT topics and keeps the latest value of each in RAM. Apart from the voltage (see [Voltage](#5-voltage)), the readings are only displayed in the installer MQTT status. They do not change any current limit, mode or charge (a later change, `m2-meter-input`, will use them).

## 1. The contract: one raw number per topic

Nova does not know or care what produces the numbers. Any source works if it publishes **one raw number per topic**: a meter that publishes raw topics natively (for example Shelly Gen1, `shellies/<id>/emeter/<n>/power`), Home Assistant, Node-RED, zigbee2mqtt attribute topics, a script.

Every quantity is optional. Leave a topic empty and Nova does not subscribe to it.

| Quantity | Installer field | Unit | Sign and meaning |
|---|---|---|---|
| Grid power | grid power topic | W | positive = import from the grid, negative = export |
| Grid current L1 | grid current L1 topic | A | RMS current on phase 1 |
| Grid current L2 | grid current L2 topic | A | three-phase only |
| Grid current L3 | grid current L3 topic | A | three-phase only |
| Grid voltage | grid voltage topic | V | line to neutral (not line to line) |

### Payload

- A decimal number: optional spaces, tabs, CR or LF, an optional `+` or `-`, digits, an optional `.` and up to 3 decimals, optional whitespace again. Examples: `12`, `-1234.5`, ` 230.1 `.
- Extra decimals are truncated toward zero, not rounded.
- At most 32 bytes. The value must fit a 32-bit signed integer in thousandths (about 2,147,483 in the unit).
- Anything else is an error, not a value: `unavailable`, `unknown`, an empty payload, `NaN`, exponents (`1e3`), a decimal comma (`12,5`), and **JSON** (`{"current":12}`). JSON is refused on purpose; publish the bare number.
- An error replaces the previous value at once. Nova never keeps showing an older number after a bad payload.

### Topics

- At most 52 bytes each, no `+` or `#` (no wildcards: Nova matches the exact topic), no leading or trailing `/`, not starting with `$`.
- The five topics must differ, and must not be under Nova's own base topic (`nova/<device id>` by default). Nova publishes its own state there.
- Examples: `nova/meter/grid_current_l1` (26 bytes), `shellies/shellyem3-AABBCCDDEEFF/emeter/0/voltage` (48 bytes), `zigbee2mqtt/ZLinky_TIC/rms_current_ph_b` (39 bytes).

### Retained measurements

A broker keeps the last **retained** message of a topic and sends it again at every subscription, so after a Nova restart or a reconnect it is a replay of an old measurement, possibly hours old if the source has stopped. A message that arrives later on an established subscription is live, even when the publisher set the retain flag. The installer chooses what Nova does with the replay, with the option **Use retained values** (off by default):

- **Off.** Nova drops every message delivered with the retain flag set and counts it (`dropped.retained`). A source that only publishes retained values and then falls silent never produces a reading. Publishing with `retain: false` or `retain: true` is then equivalent for Nova; retaining only fills the counter.
- **On.** Nova uses the replay as a reading, **marked retained**: its age is the time since Nova received it, not since the value was measured, and the page says the measurement age is unknown. The value is there at once after a connect, instead of after the source's next publication (up to 30 s for a ZLinky, see below). The next live message replaces it and clears the mark. Within one session a retained message never replaces a live reading of that session; it is dropped and counted.

A retained reading is meant to be a starting value, not a measurement: once Nova acts on these readings (a later change), a reading marked retained will only be able to lower the current, never raise it or end a pause, and it will not count as fresh for the staleness limit. Publish live values either way.

Saving the MQTT settings (this option included) clears every reading and starts a new session. With the option on, the broker's replays come back immediately, marked retained.

### Broker

- Give the host as an IPv4 address or a DNS name. Names ending in `.local` (mDNS) are refused: use the broker's IP or a DNS name your router resolves.
- Plain TCP, no TLS in this change (TLS is planned for a later milestone).
- Protocol: MQTT 5 by default. Choose 3.1.1 in the installer page if the broker or the connection refuses version 5 (the status then shows the error `protocol`).

### Update period

Nova does not time out a reading in this change: it shows each reading with its **age** (for a reading marked retained, the age since Nova received it). Before relying on a topic, look at how often the source publishes it. Slow sources make a stale input look current in the broker but old in Nova's age.

## 2. Recipe A: Home Assistant automation (recommended for JSON-only sources)

Use this when your source is a Home Assistant entity, for example the ZLinky (Linky TIC to Zigbee) integrated through zigbee2mqtt. Home Assistant republishes only what Nova needs, as raw numbers.

ZLinky update rates seen on the owner's unit (single-phase Linky in standard mode, reporting configured for fast refresh, probe 0.5): apparent power (SINSTS) and RMS current (IRMS1) are reported within 2 s when the value changes by more than 100 VA, and otherwise every 30 s (the periodic interval this owner set; it differs between setups); RMS voltage (URMS1) about once a minute. Some ZLinky attributes are polled only every 600 s by default (`measurement_poll_interval`); check yours, it differs between setups.

Replace the entity ids with your own (check Developer tools, States). The names below are the zigbee2mqtt defaults for a device named `zlinky`:

```yaml
alias: Nova meter feed
description: Republish the ZLinky sensors to Nova as raw numbers.
mode: queued
max: 10
triggers:
  - trigger: state
    entity_id:
      - sensor.zlinky_apparent_power
      - sensor.zlinky_rms_current
      - sensor.zlinky_rms_voltage
      # Three-phase Linky only:
      # - sensor.zlinky_rms_current_ph_b
      # - sensor.zlinky_rms_current_ph_c
variables:
  topics:
    sensor.zlinky_apparent_power: nova/meter/grid_power
    sensor.zlinky_rms_current: nova/meter/grid_current_l1
    sensor.zlinky_rms_voltage: nova/meter/grid_voltage
    # sensor.zlinky_rms_current_ph_b: nova/meter/grid_current_l2
    # sensor.zlinky_rms_current_ph_c: nova/meter/grid_current_l3
actions:
  - action: mqtt.publish
    data:
      topic: "{{ topics[trigger.entity_id] }}"
      payload: >-
        {{ trigger.to_state.state
           if trigger.to_state.state | is_number else 'unavailable' }}
      qos: 0
      retain: false
```

Notes:

- **`unavailable` and `unknown`.** Home Assistant sets these states when a sensor loses its source. The template publishes the literal text `unavailable` in that case. Nova counts it as the error `not_a_number` and drops the old value at once, which is safer than leaving the last number in place. If you prefer to publish nothing, add a `condition` with `{{ trigger.to_state.state | is_number }}`; the reading then stays and only its age grows.
- **Power on a Linky without production.** The Linky reports apparent power (VA), not active power. On a site without solar the grid power is always import, and VA is at least W, so it is a safe stand-in for W: the topic `nova/meter/grid_power` then carries VA as a positive number. With production, you need a signed value (import minus export) and the automation has to compute it yourself; Nova only reads the sign.
- **Voltage.** The Linky's URMS1 is phase-to-neutral. About one update a minute is plenty, since it barely moves.
- **Three-phase.** Uncomment the `_ph_b` and `_ph_c` lines and fill the grid current L2 and L3 topics in Nova. The grid power topic stays a single total.
- **Retain.** `retain: false` suits the option **Use retained values** off (the default): a retained message is dropped and counted, so retaining only fills the counter. With the option on, set `retain: true` if you want Nova to have a value at once after it connects (section 1): the broker keeps the last number and replays it, marked retained, until the next live one. A retained number outlives its source: if Home Assistant stops, the broker still replays the last value at every Nova reconnect. The `mqtt.publish` action sends no retained message unless asked; keep the line explicit.
- `mode: queued` keeps two quick state changes in order. Each run publishes one message, so the cost is small.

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
- zigbee2mqtt does not set the retain flag on attribute topics by default. Leave it so unless you turn on Nova's option **Use retained values** and want a value at once after a connect (section 1); the retained replay of a device that has dropped off the network is old.
- The default z2m device name is the IEEE address (`zigbee2mqtt/0x00158d0001234567/rms_current` is 47 bytes). Rename the device in z2m to keep the topic well under the 52-byte limit.
- Attribute topics carry no sign convention beyond the device's. A Linky gives import only.

## 4. Configure and check Nova

In the web interface, open the installer settings, section MQTT (installer login required):

1. Tick **Enabled**. Set **Host** (IP or DNS name), **Port** (1883 by default), and **User** and **Password** if the broker needs them. The password field is never filled in from the device. Clearing the user also clears the password.
2. Set the **Protocol**: leave MQTT 5, or pick 3.1.1 if the status shows the error `protocol`.
3. Leave **Client id** and **Base topic** empty for the defaults (`nova-<device id>` and `nova/<device id>`), or set your own. Nova publishes `online`/`offline` (retained) on `<base>/availability`.
4. Fill only the measurement topics you have, with the exact topic strings from your source. A refused field is marked and nothing is saved.
5. Tick **Use retained values** only if you want Nova to take the broker's last retained message of each topic as a reading right after it connects (section 1). Leave it off otherwise. Saving without the tick turns it off.
6. Save. Saving restarts the MQTT session and clears every reading: with the option off the values appear again at the next message on each topic, with it on the broker's retained messages come back at once, marked retained.

Then read the **MQTT status**:

- **State**: `connected` once the broker accepts. `yielded` ("paused for a firmware update") only while a firmware upload runs and until the next restart. `backoff` with an error means the broker is unreachable or refuses (`refused_auth`: wrong user or password; `dns`, `tcp`, `timeout`: network).
- **Readings**: for each quantity, the last value with its **age**, or the error (`not_a_number`, `too_long`, `out_of_range`), or empty if nothing has arrived since the session started. A reading **marked retained** (`retained` true in the API) came from the broker's replay: its age is the time since Nova received it, and the measurement may be much older. The next live message replaces it and the mark goes.
- **Dropped counters**: `retained` (messages with the retain flag that did not become a reading: all of them with the option off, and with it on only a retained message that arrived after a live one on the same topic in the same session), `unknown_topic` (the broker sent a topic Nova did not ask for), `oversized` (a packet above 512 bytes).

Quick test without any source, from any machine with `mosquitto_pub`:

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

The grid current L1 reading shows `12.5` with an age of a few seconds. Publishing `unavailable` shows the error `not_a_number`.

To check the retain option, publish with `-r` and then force a reconnect by saving the MQTT settings again (a session that is already connected receives its own `-r` publication as a live message, without the flag):

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_current_l1 -m 12.5
```

- Option **off**: after the save, the reading is empty and `retained` under the dropped counters grew by one (one per retained topic). The next live publication gives a reading.
- Option **on**: after the save, the reading shows `12.5` at once, marked retained, and `retained` under the dropped counters did not grow. A plain `mosquitto_pub -t nova/meter/grid_current_l1 -m 12.6` then replaces it, and the mark goes.

Not verified yet: the exact labels in the page, the behaviour on the owner's broker, and the YAML above on a live Home Assistant. Task 9.1 covers these at L3.

## 5. Voltage

The voltage topic makes Nova's energy count more accurate. Without it, Nova counts energy with the voltage set in the installer system page. With it, Nova uses the real voltage of your supply.

- Publish the voltage of one phase, about 230 V. Do not publish the voltage between two phases (about 400 V): Nova would count far too much energy.
- Nova keeps the last value it received, even if your meter stops sending.
- Nova goes back to the configured voltage after a restart, after you change the MQTT settings, and until the first value arrives.
- The voltage changes only the energy figures, in Nova and on the charger's display. It never changes the charging current.
