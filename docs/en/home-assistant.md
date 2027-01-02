[Français](../fr/home-assistant.md) · [All guides](README.md)

# Nova in Home Assistant

Home Assistant can show your charger, and control it if you allow it. Nothing is added until you turn it on.

This page is about showing the charger in Home Assistant. To only send it meter or car values without MQTT, see [Send the values over HTTP](home-meter.md#send-the-values-over-http).

## Turn it on

You need Home Assistant with its **MQTT** integration, and Nova [connected to the same broker](home-meter.md#connect-to-the-broker).

1. In Nova, open **Settings** > **MQTT** with the installer password.
2. Tick **Home Assistant** and press **Save**.
3. Within 30 seconds, Home Assistant shows one new device under **Settings** > **Devices & services** > **MQTT**. It has the name of your charger.

To control the charger from Home Assistant, also tick **Accept commands**. **Anyone who can publish on the broker can then control charging.** Keep the broker on your home network, with a password. You can also [encrypt the connection](home-meter.md#encrypt-the-connection).

With load shedding or solar charging on, read [this](#before-you-change-an-option) before you save.

## The card for your dashboard

[**OpenEVSE Nova Card**](https://github.com/KipK/openevse-nova-card) shows your charger and controls it from a dashboard: state, power, current limit, mode, Boost, charge limit. You choose the charger, the card finds the rest.

<img src="../images/home-assistant-card.png" alt="The card: solar charging at 2.5 kW, battery at 64% with a limit of 80%, current slider, mode, pause and Boost" width="320">

You need Home Assistant 2026.11 or later, and an administrator account to install it.

1. In Home Assistant, open **Settings** > **Marketplace** > **Add from link**.
2. Paste `https://github.com/KipK/openevse-nova-card`, add it, then install **OpenEVSE Nova Card**.
3. Reload the page. On your dashboard, add the card **OpenEVSE Nova** and choose your charger.

Without **Accept commands**, the card only displays. To read it, or if something goes wrong, see [the guide of the card](https://github.com/KipK/openevse-nova-card/blob/main/docs/en/guide.md).

## What appears

The names are in English, whatever the language of Home Assistant. When the charger has no power or no network, they all show as unavailable.

- **Charge**: Charge enabled, Status, Charging, Problem, Vehicle connected, Pause reason, Resumes in, Closed gates, Fault code, Controller link, Warnings, Current, Power, Voltage, Temperature, Session energy, Session charging time, Total energy, Wi-Fi signal.
- **Limits and modes**: Charging mode, Current limit, Temporary limit, Temporary limit left, Permitted current, Limited by, Installer maximum, Boost, Boost time, Session limit, Session energy limit, Session energy limit used, Session time limit, Session time limit used, Session limit reached.
- **With solar charging on**: Solar state, Solar reason, Solar hold left, Solar current, Solar power for the car, Battery power.
- **With load shedding on**: Load shedding state, Load shedding reason, Load shedding current, Load shedding power limit.
- **With either of the two**: Grid power.
- **With [vehicle topics](vehicle.md)**: Vehicle battery, Vehicle range, Vehicle charge time left, Vehicle charge limit, and the two settings Session battery limit and Session range limit.
- **When [a badge is required](badges.md)**: Badge access, Start without badge allowed. Never the name or the number of a badge.
- **With the schedule on**: In a schedule slot, Schedule goal reached, Schedule goal, Next schedule change, Schedule slots. Slots are changed in Nova, not in Home Assistant.

**Charge enabled** is off when charging is stopped until you act: mode Off, a pause, a stop by something else, a session limit that was reached, or a car [waiting for Start](user-guide.md#start-each-charge-yourself). It stays on while Nova only waits, for example for the schedule or the sun.

**Current limit** is what you chose. **Permitted current** is what Nova allows now, and **Limited by** says why. **Current** is what the car really takes.

**Total energy** can be added to the Energy dashboard.

## An example: be told when charging stops

Create a new automation, open it as YAML and paste this. Replace the two entity IDs with yours: on the device page, click **Charging**, then the gear, and copy the **Entity ID**. Do the same for **Session energy**. Replace `notify.mobile_app_my_phone` with your phone.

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

## Accept commands

With **Accept commands** ticked you also get:

- **Charge enabled** becomes a switch: off pauses, on resumes. If Nova refuses to resume, the switch stays off and **Command refused** says why. Do not use an automation that keeps turning it on: it would drop a session limit that was reached, and charging would start again. If the charger has a fault, trust **Status**, not this switch. If the charger requires a badge, it starts charging only if [start without a badge](badges.md#start-without-a-badge) is allowed.
- Buttons: **Boost until unplugged**, **Stop Boost**, **Clear session limit**.
- **Temporary limit command**: a current in mA, a space, a duration in seconds (1 minute to 24 hours). `8000 7200` means 8 A for 2 hours. `0` removes it. The charger’s clock must be set. This field can show the last command sent, even if it was refused: read the result in **Temporary limit** and **Temporary limit left**.
- **Command refused**: an event that says why a command was not applied.

Five values become settings you can change: **Charging mode** (a list), **Current limit** (from 6 A to the installer maximum), **Boost time**, **Session energy limit** and **Session time limit**. For the last three, `0` means none. Otherwise use at least 15 minutes for Boost, 1 kWh for energy and 5 minutes for time. If the installer maximum is below 6 A, **Current limit** cannot be changed.

With [vehicle topics](vehicle.md), **Session battery limit** (%) and **Session range limit** (km or mi) stop the charge at that value. `0` means none. A limit is refused while Nova does not have the car’s value. Ticking or unticking **Accept commands** replaces these two as well.

The limits of Nova and of your installer still apply. No installer setting can be changed.

**When you tick or untick Accept commands**, these five and **Charge enabled** are replaced by new entities. The names you gave them and the automations that use them are lost: check your automations afterwards. So decide early.

### A temporary limit with two sliders

Create a script, open it in YAML and paste this. Replace the ID with the one of your **Temporary limit command** entity, and `16` with your maximum.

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

When you run it, Home Assistant asks for the current and the duration.

## Good habits

- **A command can be lost**, with no message, for example while the **MQTT** settings are being saved. Check **Status** after an important command. On a bad network, a command can also arrive up to 45 seconds late.
- **[Adding a language](user-guide.md#choose-your-language) stops MQTT** for 30 seconds at most. The charger shows as unavailable, and a command sent then is lost.
- **Do not send the same session limit again and again.** Each time, the count starts from zero, so the limit may never be reached.
- **Do not change the mode or the current limit all the time** (every few seconds or minutes, all day). Each change may be written to the memory of the charger, which wears out.
- **If a stop is refused** (**Command refused** says `busy` or `outcome_unknown`), check **Status**. If the car still charges, send it again.
- If you publish commands yourself, never set `retain`. Nova ignores retained commands, but with MQTT 3.1.1 an old one can come back as new, for example when two brokers are linked together.

## Before you change an option

Saving **MQTT** settings, including these two boxes, makes Nova forget the meter values and reconnect. With load shedding on, charging pauses or drops to 6 A, as your settings say, until new values arrive. This can take over a minute. The same happens to a solar charge. Choose a moment when that does not matter.

## If your broker has access rules

Skip this with the Mosquitto add-on and its default settings.

Replace `nova/garage` with the **Base topic for published values** of the **MQTT** page. Nova needs to:

- write to `nova/garage/#` and `homeassistant/#`;
- read `nova/garage/set/+` (commands) and `homeassistant/status`;
- read your [measurement topics](home-meter.md#choose-the-measurements) and [vehicle topics](vehicle.md#when-the-broker-refuses), if you use them.

For a Mosquitto access file:

```text
user nova
topic write nova/garage/#
topic read nova/garage/set/+
topic write homeassistant/#
topic read homeassistant/status
topic read nova/meter/#
```

If commands do nothing, check that reading `set/+` is allowed. Mosquitto gives no message for this; some other brokers make the Nova page say `The broker does not let commands through`. Measurements still work. If the connection keeps dropping instead, untick the two boxes or correct the rules.

With MQTT 3.1.1, a message over 512 bytes on a command topic cuts the connection. If it was retained, delete it on the broker.

The command topics, under `nova/garage/set/`, are `mode`, `current_limit_ma`, `temporary_limit`, `boost_s`, `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct`, `session_limit_range`, `charge_enabled` (send `ON` to resume, `OFF` to pause), and `boost`, `stop_boost`, `clear_session_limit` (send `PRESS`). `mode` takes `normal`, `off`, `solar` or `scheduled`. The others take a whole number in the unit their name ends with (mA, s, Wh, %), and `session_limit_range` in the unit chosen for the range (km or miles); `temporary_limit` takes mA, a space, seconds.

## Remove everything

1. Keep MQTT enabled. In **Settings** > **MQTT**, untick **Home Assistant** (and **Accept commands**) and press **Save**.
2. Wait 30 seconds: the device leaves Home Assistant.

If it stays (the charger restarted meanwhile), tick **Home Assistant**, save, then untick it and save again.

If you turned MQTT off first, changed broker, replaced the charger or reset it, delete the device in Home Assistant: **Settings** > **Devices & services** > **MQTT**, open the device, then **Delete** in its menu.
