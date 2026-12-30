[Français](../fr/solar-charging.md) · [All guides](README.md)

# Charge with solar power

Plug in and choose **Solar** on the **Charging** screen. Nova adjusts charging to use the power left over after your home’s needs are met. Can’t see **Solar**? Check [setup](#quick-setup).

## Why is my car waiting?

Charging starts after about one to two minutes of steady surplus. With typical settings, the minimum of 6 A requires about **1,400 W on one phase** or **4,100 W on three phases**. Giving your home battery priority raises this threshold.

Even after you tap **Resume**, the car waits for enough sun.

## Will I use grid electricity?

You might. When a cloud passes, Nova keeps charging at 6 A for five minutes by default. The grid can supply the difference. If the cloud stays, charging pauses and resumes automatically when there’s enough spare power.

Your settings can also [allow extra grid power](#accepted-grid-power), even at night.

## Leaving early?

- To charge now, tap [**Boost**](scheduled-charging.md#i-need-the-car-now).
- To top up overnight, [schedule off-peak charging](scheduled-charging.md#sun-by-day-top-up-at-night).
- To keep charging off after a power cut, choose **Off**.

## Messages on the Charging screen

| What you see | What it means |
|---|---|
| `Following the sun: up to …` | The car charges with the surplus |
| `Not enough sun: 6 A for … more, then a pause.` | A cloud |
| `Not charging. Starts by itself with enough sun. Boost charges now.` | Waiting. To charge now, press **Boost**, or choose **Normal** |
| `At 6 A, pause in …` or `Charging paused:`, followed by a reason | No usable value arrives. Check your meter or home automation, and **Settings** > **Measurements** |
| `Solar charging is turned off: choose Normal or Off.` | The **Solar** setting is off |

---

## Solar setup for installers

### Quick setup

The settings pages ask for the installer password, unless you [left them open](installation.md#choose-which-pages-ask-for-the-password).

1. [Connect your electricity meter to Nova](home-meter.md), by MQTT or [over HTTP](home-meter.md#send-the-values-over-http). To track surplus, the reading must show both imports and exports.
2. **Check the charger's limits.** In **Settings** > **Electrical installation**, check **Maximum current of the circuit** and **Phase count**, then **Save**.
3. Open **Settings** > **Solar** and turn on **Enable solar charging**.
4. Choose **What Nova follows**: see [Which choice for your home](#which-choice-for-your-home).
5. With a home battery, set **Home battery**: see [Home battery](#home-battery). Leave the other settings as they are, and press **Save**.
6. **Check the direction.** The page shows a line such as `Right now: 1,200 W go to the grid`. Compare it with your meter.
7. **Check that the meter sees the car.** Plug the car in and charge in mode **Normal**. In steady sun, wait for a new value on the **Solar** page: less must go to the grid, or more must come from it.
   - It moves the other way: the sign is wrong. Change it where the value is sent. With the [Linky solar automation](home-meter.md#linky-with-solar-panels), swap `apparent_power` and `injected_v_a` in the `payload`.
   - If the reading stays the same, check whether the home battery is supplying the car. Otherwise the meter may be missing the car’s consumption. Resolve this before using **Solar**.
8. On the **Charging** screen, choose the mode **Solar**.

With **Solar power for the car**, there is no grid figure. Check instead that the value on the **Solar** page matches its source. If your home automation works it out, the value must not drop just because the car charges.

### Which choice for your home

Some homes may send little or nothing to the grid: the solar system then turns the panels down. Ask your solar installer if you do not know.

| Your home | **What Nova follows** |
|---|---|
| Your meter shows the surplus going to the grid | **Power sent to the grid** (the usual choice) |
| You send power to the grid, but the meter you send to Nova does not show it | **Solar power for the car**, with the power of your panels. Nova does not subtract what the house uses |
| Your export is limited to less than 1,380 W (4,140 W on three phases) | **Power sent to the grid**, with enough [accepted grid power](#accepted-grid-power) to fill the gap. Example on one phase: export limited to 1,000 W, accept 400 W. Not with **Battery first** |
| Nothing is ever sent to the grid (zero export), no battery | **Solar power for the car**, [worked out by your home automation](home-meter.md#zero-export) |
| Zero export with a home battery | The same. Take off what the battery must get first |

With **Battery first**, the export limit that is too low is 1,580 W (4,340 W on three phases).

With a limited or zero export, do not send Nova the power your panels produce: the panels are turned down, so this figure does not show what they could give.

### Home battery

This setting exists with **Power sent to the grid** only.

- **None**: you have no battery.
- **Battery first**: the battery charges before the car. Nova leaves about 200 W to the grid for that. The car starts when about 1,580 W go to the grid (4,340 W on three phases). The **Battery power** value is optional; with it, Nova reacts faster when the battery supplies the house.
- **Car first**: the power that charges the battery counts for the car. Nova needs the **Battery power** value. The battery may also supply the [accepted grid power](#accepted-grid-power).

To send the battery value, see [Battery power](home-meter.md#battery-power).

**A water heater that uses your surplus** (a solar diverter): with **Battery first**, it keeps its priority over the car until the water is hot.

**Home battery still low on sunny days?** Choose **Off** to give the battery time to charge.

**Meter in VA**, such as a Linky: with **Battery first**, Nova needs a grid value in W, or the battery can lose its charge to the car. As **Grid power**, send the grid reading of the battery system, if it has one (in W). If not, see [the correction for a Linky](home-meter.md#linky-with-solar-panels). Without a battery, or with **Car first**, VA works as it is.

### Accepted grid power

**Accepted grid power (W or VA)** is what you agree to buy so that the car can reach 6 A. It is 0 unless you change it.

Above 6 A, only additional solar power raises the charging current. Here’s how a 700 W allowance works on a single phase.

| Surplus | The car gets |
|---|---|
| 500 W | nothing: 500 + 700 W is less than 6 A needs |
| 900 W | 6 A with a top-up from the grid |
| 2,300 W | 10 A, from the sun only |

**From 1,380 W accepted** (4,140 W on three phases), the car charges at 6 A without any sun, **at night too**.

To charge at 16 A with sun and grid together, use mode **Normal** with a [charging limit](user-guide.md#set-a-charging-limit) of 16 A. The available solar power is still used, and the grid supplies the rest. A home battery may also feed the car and run down.

This setting is not used with **Battery first**.

### Clouds, stops and days without sun

If meter readings stop, Nova holds 6 A for the time below, then pauses. Load shedding may pause charging immediately.

**Keep charging when the sun drops (seconds)** sets how long charging goes on at 6 A: 300 (5 minutes) by default, 0 for none. With 300, the charger switches on at most 10 times an hour. **With 0, it can switch on and off up to 40 times an hour.** With **Car first**, keep 300: under 240, a small surplus can stop and restart charging again and again. Some cars give up charging after several pauses: raise the value.

### Pause, resume and stop

Switching to **Solar** while charging may reduce current immediately. A timer on the charger itself can also stop charging without Nova detecting it. [Pause and resume](user-guide.md#pause-and-resume)

After you turn solar charging off, check on the **Charging** screen that the car still charges, or press **Resume**: a charge that was just starting can stay paused.

### Good to know

- **Three phases**: about 4,100 W of surplus are needed to start, also for a car that charges on one phase.
- **Some cars need more than 6 A** to charge. The Renault Zoe, for example, needs 8 to 10 A.
- **Load shedding** can be on too: the lower of the two limits applies.
- **Two chargers on one meter**: use mode **Solar** on one at a time, or let your home automation share the surplus, with **Solar power for the car**.
- **Meter value is too old after (seconds)** is shared with load shedding. A longer value makes load shedding react later when the meter stops.
- **Your meter** should send its current values at a fixed interval. An average over one minute is fine. An average over two minutes or more is not.
- **W or VA**: Nova counts 1 VA as 1 W. If you have a meter in W, prefer it.

**Going back to an older firmware?** Solar charging needs a few steps first: see [Go back to an older firmware](installation.md#go-back-to-an-older-firmware).
