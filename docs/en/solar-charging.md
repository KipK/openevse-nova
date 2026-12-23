[Français](../fr/solar-charging.md) · [All guides](README.md)

# Solar charging

Solar charging gives your car the solar power that your home does not use, the surplus. It is for homes with solar panels. It is off until you turn it on.

Once on, you have a third charging mode, **Solar**. The car then charges between 6 A and your charging limit, with the surplus only. 6 A is the least a car can take: about 1,400 W on one phase, or 4,100 W on three phases.

> Solar charging is new. It has been tried with simulations only, **not yet with real solar panels**. Check what it does on your first sunny days.

## Quick setup

The settings pages ask for the installer password.

1. **Send your meter to Nova.** Follow [Send your home's electricity meter to Nova](home-meter.md). With solar panels, the value must show both ways: taken from the grid and sent to it.
2. **Check the charger's limits.** In **Settings** > **Installer** > **Installer maximum**, check **Maximum current (A)** and **Phase count**, then **Save**.
3. Open **Settings** > **Solar** and turn on **Enable solar charging**.
4. Choose **What Nova follows**: see [Which choice for your home](#which-choice-for-your-home).
5. With a home battery, set **Home battery**: see [Home battery](#home-battery). Leave the other settings as they are, and press **Save**.
6. **Check the direction.** The page shows a line such as `Right now: 1,200 W go to the grid`. Compare it with your meter.
7. **Check that the meter sees the car.** Plug the car in and charge in mode **Normal**. On the **Solar** page, the figure must move toward `come from the grid`: less sent, or more taken.
   - It moves the other way: the sign is wrong. Change it where the value is sent.
   - It does not move: the meter does not see the car. Do not use mode **Solar** until this is solved.
   - With a home battery, the battery may supply the car, and the grid figure then hardly moves. Watch the battery line too.
8. On the **Charging** screen, choose the mode **Solar**.

With **Solar power for the car**, there is no grid figure. Check instead that the value on the **Solar** page matches its source. If your home automation works it out, the value must not drop just because the car charges.

## Which choice for your home

Some homes may send little or nothing to the grid: the solar system then turns the panels down. Ask your solar installer if you do not know.

| Your home | **What Nova follows** |
|---|---|
| Your meter shows the surplus going to the grid | **Power sent to the grid** (the usual choice) |
| You send power to the grid, but the meter you send to Nova does not show it | **Solar power for the car**, with the power of your panels. Nova does not subtract what the house uses |
| Your export is limited to less than 1,380 W (4,140 W on three phases) | **Power sent to the grid**, with enough [accepted grid power](#accepted-grid-power) to fill the gap. Example on one phase: export limited to 1,000 W, accept 400 W. Not with **Battery first** |
| Nothing is ever sent to the grid (zero export), no battery | **Solar power for the car**, [worked out by your home automation](home-meter.md#zero-export) |
| Zero export with a home battery | The same, once the battery is full |

With **Battery first**, the export limit that is too low is 1,580 W (4,340 W on three phases).

With a limited or zero export, do not send Nova the power your panels produce: the panels are turned down, so this figure does not show what they could give.

## Home battery

This setting exists with **Power sent to the grid** only.

- **None**: you have no battery.
- **Battery first**: the battery charges before the car. Nova leaves about 200 W to the grid for that. The car starts when about 1,580 W go to the grid (4,340 W on three phases). The **Battery power** value is optional; with it, Nova reacts faster when the battery supplies the house.
- **Car first**: the power that charges the battery counts for the car. Nova needs the **Battery power** value. The battery may also supply the [accepted grid power](#accepted-grid-power).

To send the battery value, see [Battery power](home-meter.md#battery-power).

**A water heater that uses your surplus** (a solar diverter): with **Battery first**, it keeps its priority over the car until the water is hot.

**Battery that stays low on sunny days?** It is losing its charge to the car. Choose **Normal** or **Off** until it is full.

**Meter in VA**, such as a Linky: with **Battery first**, Nova needs a grid value in W, or the battery can lose its charge to the car. Send the value of the battery's own meter if it has one. If not, see [the correction for a Linky](home-meter.md#linky-with-solar-panels). Without a battery, or with **Car first**, VA works as it is.

## Accepted grid power

**Accepted grid power (W or VA)** is what you agree to buy so that the car can reach 6 A. It is 0 unless you change it.

It does nothing more: above 6 A, the car takes the sun alone. Example with 700 W accepted, on one phase:

| Surplus | The car gets |
|---|---|
| 500 W | nothing: 500 + 700 W is less than 6 A needs |
| 900 W | 6 A, the rest bought |
| 2,300 W | 10 A, from the sun only |

**From 1,380 W accepted** (4,140 W on three phases), the car charges at 6 A without any sun, **at night too**.

To charge at 16 A with sun and grid together, use mode **Normal** with a [charging limit](user-guide.md#set-a-charging-limit) of 16 A. The car takes the sun first anyway.

This setting is not used with **Battery first**.

## Clouds, stops and days without sun

- **Start**: after about 1 minute of steady sun. It can take about 2 minutes when your meter or battery sends only every 60 seconds.
- **A cloud**: when less than 6 A of surplus is left, charging goes on at 6 A, partly from the grid. Then it pauses. It starts again by itself when the sun is back.
- **Meter values stop**: the same, 6 A then a pause. The screen says why. With load shedding on, it can pause at once.
- **A week without sun**: the car stays uncharged. Choose **Normal** to charge now.

**Keep charging when the sun drops (seconds)** sets how long charging goes on at 6 A: 300 (5 minutes) by default, 0 for none. With 300, the charger switches on at most 10 times an hour. **With 0, it can switch on and off up to 40 times an hour.** Some cars give up charging after several pauses: raise the value.

## Pause, resume and stop

- **Resume** without sun, in the evening for example, is accepted: the car starts when there is enough sun, maybe the next day.
- Resumed by mistake? Press **Stay paused**. If you used the charger's button, you can also press it again.
- **For a stop that must last, choose Off.** A pause is lost after a power cut: the car then charges with the next sun. A stop set on the charger itself, such as its own timer, may not be seen by Nova.
- If you choose **Solar** during a charge, it follows the sun from that moment: the current can drop, then pause.

## Good to know

- **Three phases**: about 4,100 W of surplus are needed to start, also for a car that charges on one phase.
- **Cars that charge badly at 6 A**, such as the Renault Zoe, which wants 8 to 10 A: this is a known limit, not solved yet.
- **Load shedding** can be on too: the lower of the two limits applies.
- **Two chargers on one meter**: use mode **Solar** on one at a time, or let your home automation share the surplus, with **Solar power for the car**.
- **Meter value is too old after (seconds)** is shared with load shedding. A longer value makes load shedding react later when the meter stops.
- **Your meter** should send its current values at a fixed interval. An average over one minute is fine. An average over two minutes or more is not.
- **W or VA**: Nova counts 1 VA as 1 W. If you have a meter in W, prefer it.

## Messages on the Charging screen

| What you see | What it means |
|---|---|
| `Following the sun: up to …` | The car charges with the surplus |
| `Not enough sun: still 6 A, pause in … unless it returns.` | A cloud |
| `Not charging. Starts by itself with enough sun. Normal charges now.` | Waiting. To charge now, choose **Normal** |
| `At 6 A, pause in …` or `Charging paused:`, followed by a reason | No usable value arrives. Check your meter or home automation, and **Settings** > **Measurements** |
| `Solar charging is turned off: choose Normal or Off.` | The **Solar** setting is off |

## Going back to an older firmware

Do this **before** you install an older version, in this order:

1. Choose the mode **Normal**.
2. In **Settings** > **Solar**, put the other settings back: **Power sent to the grid**, **Home battery** **None**, **Accepted grid power** 0, **Keep charging when the sun drops** 300. Press **Save**.
3. Turn off **Enable solar charging** and **Save**.
4. In **Settings** > **Measurements**, empty the topics of **Battery power** and **Solar power for the car**, and **Save**.

If you skip steps 1 to 3, an older version installed over Wi-Fi does not work: no charging, and limits and updates are refused, until a restart brings the newer version back. If the mode was still **Solar**, it becomes **Off**, with a limit of 6 A. An older version installed by USB lets the installer save the limits again.

If you skip step 4, the older version loses all your MQTT settings and topics, those of load shedding too.
