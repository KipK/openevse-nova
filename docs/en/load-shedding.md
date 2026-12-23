# Load shedding

Load shedding lets your car charge with the power your home is not using. Nova, the software in your charger, reads your electricity meter. When the house uses more, Nova slows the charge down. When the house uses less, Nova speeds it up again. If too little is left for the car, charging pauses, then restarts by itself.

It is an option, off until you turn it on. It helps you avoid tripping your main breaker. It reacts after some seconds, so it does not replace the breaker.

## Quick setup

Do the steps in this order. Load shedding saved before its meter values arrive pauses the charge or drops it to 6 A until they do.

1. Connect Nova to your smart home. Your smart home system (for example Home Assistant) passes on your meter readings using MQTT, a common way for devices at home to share values. It goes through a **broker**, a server on your network that passes messages on. Open **Settings, MQTT**, turn on **Enable MQTT**, type the broker's address (for example `192.168.1.10`) and its user and password if it has them, then press **Save**. **Connection** should show `Connected`. No smart home? A meter that sends MQTT by itself (for example a Shelly Gen1) works too: you only need a broker.
2. Choose the measurements. Open **Settings, Measurements**. A **topic** is the name under which one value is sent. In the **Grid power** row, type the topic of the power of your whole house, car included, for example `nova/meter/grid_power`, then press **Save**. The row should soon say something like `The house takes 1,240 W from the grid`. Whoever set up your smart home can send these values with [the meter recipe](mqtt-meter-recipe.md). If your meter sends MQTT by itself, type the meter's own topic.

   Then check the value. Switch on a kettle: at the next values, the figure should rise by about 2,000 W. Without solar panels, the row must never say `The house sends`. If either check fails, do not turn load shedding on yet: ask whoever set up your smart home.
3. Open **Settings, Installer**. **Maximum current (A)** and **Phase count** are those of the charger, not of the house: they must match what the electrician installed. Ask them if you are not sure. For example, a 32 A single-phase charger: 32 and **Single-phase**. Then press **Save**. Nova cannot save load shedding before this.
4. Open **Settings, Load shedding** and turn on **Enable load shedding**.
5. Fill in **Power limit (W or VA)**: the power of your subscription.

   | Your subscription | Type |
   |---|---|
   | 6 kVA | 6000 |
   | 9 kVA | 9000 |
   | 12 kVA | 12000 |

   Nova adds no margin of its own. If you want one, type a lower number.

6. If your home has three phases and your meter gives the amps of each phase, fill in **Current limit per phase (A)** too: one phase can be overloaded while the total looks fine. See [The other settings](#the-other-settings).
7. Press **Save**. Leave the other settings as they are. With one phase and a 9 kVA subscription, you have typed one number: 9000.

That is all most homes need. These settings pages ask for the installer password.

## When something looks wrong

The messages below show on the **Charging** screen. If you chose **Charge at 6 A** (see [below](#if-the-meter-stops)) and the meter stops, they start with "Charging at 6 A:", or "Limited to 6 A:" when the car is not charging.

| What you see | Why | What to do |
|---|---|---|
| `Paused: the meter has not sent a recent value. Resumes by itself.` | The meter is off, or sends too rarely | Open **Settings, Load shedding**. Under **What Nova sees**, each value shows how long ago it arrived. This starts again from zero with each new value. It is a problem only when it goes past **Meter value is too old after (seconds)**, on the same page. If no new value comes, check the meter. If values come, but slowly, raise that setting |
| `Paused: Nova is waiting for a second meter reading. Resumes by itself.` | Nova has just restarted, or the MQTT or measurement settings were saved. It waits for two values before it trusts the meter | Wait up to a minute and a half |
| `Paused: the house uses too much. Resumes by itself.` | Less than 6 A is left, and a car cannot charge below 6 A | Switch something off, or wait: charging restarts by itself |
| Charging often stops and restarts | What is left is close to 6 A | Use fewer appliances while the car charges |
| `Paused: a meter value is not set up. An installer must fix it: open Settings, Load shedding with the installer password.` | A limit is set, but Nova does not receive the value it needs. The message says `no meter value is set up` when all of them are missing | On **Settings, Load shedding**, a note says which value is missing. Add its topic in **Settings, Measurements**, or empty that limit |
| `Paused: the meter sent a value Nova cannot read. Resumes by itself.` | The meter sent a word such as "unavailable", or an impossible number | Check the meter in your smart home system |
| The house goes over the limit for a while | The meter's values arrive late, or the voltage is wrong | See [Late values](mqtt-meter-recipe.md#7-late-values) and [Voltage](mqtt-meter-recipe.md#6-voltage) |
| `Paused by the controller.` with a **Resume** button, and charging does not restart by itself | Something other than Nova stopped the charge, for example a timer set in the charger. Or Nova restarted and is not sure that it had paused the charge itself: see [If Nova restarts](#if-nova-restarts) | Press **Resume** on the **Charging** screen. If the house uses too much at that moment, press it again later |
| The warning `MQTT settings unreadable` | The stored connection and topics are damaged | Enter them again: **Settings, MQTT** first, then **Settings, Measurements**, **Power limit received** included if you used it. [Details](mqtt-meter-recipe.md#if-the-settings-were-lost) |
| `Paused: the load shedding settings were lost. An installer must fix it: open Settings, Load shedding with the installer password.` | The stored settings are damaged | First open **Settings, Installer**, check **Maximum current (A)** and **Phase count**, and save. Then fill in **Settings, Load shedding** again and save |

## If the meter stops

Nova waits 90 seconds (**Meter value is too old after (seconds)**), then does what you chose under **When meter values stop arriving**:

- **Pause charging.** The safe choice, and the default.
- **Charge at 6 A.** That is about 1,400 W on one phase, or 4,100 W on three phases. Nova no longer sees your house, so choose this only if your house and the car together can never go over your limit at that power. If the last values left no room for the car, charging stays paused. But if Nova restarts, it forgets those values. The car may then charge at 6 A for as long as no new value arrives, even if the house uses too much.

When the meter works again, charging restarts by itself.

## If Nova restarts

If Nova had paused the charge, it remembers this, and charging resumes by itself when there is room again. After a power cut too, charging resumes by itself when there is room.

A power cut also cancels a pause that you made with **Pause**: charging can then start again by itself. To keep the charger stopped even after a power cut, set **Charging mode** to **Off**.

In a few cases, Nova is not sure that it had paused the charge itself. It then shows `Paused by the controller.` and waits until you press **Resume**:

- you had pressed **Pause** before Nova restarted;
- Nova restarted twice within a minute or so;
- there was a power cut, and Nova restarted again before charging had resumed;
- an update failed, and Nova went back to the previous version.

## The other settings

**Current limit per phase (A).** If your home has one phase and your meter gives the power, leave this empty: the power limit is enough. Use it in two cases:

- Your home has one phase and your meter gives amps but no power. For example, type 45 for a 45 A main breaker.
- Your home has three phases, where one phase can be overloaded while the total looks fine. For example, type 25 for a 3 × 25 A main breaker.

Use the main breaker of the house, not the breaker of the charger. A mark such as 15/45 or 30/60 is a range, not the setting: look at what the breaker is set to. If your subscription is lower than the breaker, type the amps of your subscription. For example, 45 for 9 kVA on one phase, or 20 for 12 kVA on three phases.

It counts everything on the phase, car included. Nova then needs the current topic on **Settings, Measurements**, one for each phase the charger uses; without it, charging pauses or drops to 6 A, whichever you chose for a meter that stops. With both limits set, the stricter one wins. Some meters send their current (amps) later than their power (watts). Then use the power limit alone ([how to check](mqtt-meter-recipe.md#7-late-values)).

**Meter value is too old after (seconds).** Choose about three times the time between two values of your meter: 90 for a meter that sends every 30 seconds. One missing value then does no harm. With a longer delay, Nova also takes longer to notice that the meter has stopped.

**Wait before raising the current (seconds).** While the car charges, Nova speeds up only after the power has been free for this long, and only when a new meter value confirms it. This avoids ups and downs when appliances switch on and off. It does not delay slowing down, or restarting after a pause. Keep 60. A shorter wait can let the house go over the limit when the meter's values arrive late, or when an old value is sent again.

**A limit that changes during the day (optional).** Your home automation can send Nova a lower power limit, for example at peak hours ([how](mqtt-meter-recipe.md#5-power-limit-topic-optional)). Nova uses the lower of the two. To cancel it, your home automation sends your normal limit again. Sending 0 pauses charging. When Nova restarts, or when you save **Settings, MQTT** or **Settings, Measurements**, it forgets the limit your home automation sent, even a 0. It uses your normal limit until a new one arrives. To avoid this, publish the limit as **retained** (the broker keeps the last message): Nova then receives it again. [The recipe](mqtt-meter-recipe.md#5-power-limit-topic-optional) already asks for this.

**W or VA.** Some meters, such as the French Linky, give VA instead of W. Nova counts 1 VA as 1 W, because the two are very close in a home. Type your subscription as in the table above (6000 for 6 kVA). Do not convert anything.

## Two examples

The times below start when the new meter value reaches Nova.

**One phase, 6 kVA.** Power limit 6,000 W, 230 V, a 32 A charger.

| What happens | Meter shows, before Nova reacts | The car then gets |
|---|---|---|
| The house uses 1,200 W and you plug in | 1,200 W | 20 A (4,600 W) |
| An oven (2,000 W) starts | 7,800 W | 12 A (2,760 W), at once |
| A kettle (2,000 W) starts too | 7,960 W | a pause: less than 6 A is left |
| The kettle stops | 3,200 W | 12 A, after about 30 seconds (restart after a pause) |
| The oven stops | 3,960 W | 20 A, after 60 to 90 seconds (speeding up) |

**Three phases, 25 A each.** Current limit 25 A, and a car that charges on three phases.

| What happens | Meter shows on L1, L2, L3, before Nova reacts | The car then gets |
|---|---|---|
| The house alone | 8, 5, 3 A | 17 A |
| A heater (5 A) starts on L1 | 30, 22, 20 A | 12 A |
| Instead, a 15 A appliance starts on L1 | 40, 22, 20 A | a pause: less than 6 A is left on L1 |

## How fast Nova reacts

**Slowing down.** Nova never waits on purpose. When one appliance switches on while the car charges steadily, the house is back under the limit in at most:

- about 15 seconds with a meter that also sends at once after a big change;
- about 45 seconds with a meter that only sends every 30 seconds.

When several appliances change within a short time, Nova can need more than one meter value to slow down enough. In our simulations this took up to about 2 minutes in bad cases.

**Speeding up while charging.** 60 to 70 seconds after the meter shows that power is free, then at the next meter value: up to about 90 seconds with a meter that sends every 30 seconds (**Wait before raising the current (seconds)** set to 60). It can take longer when Nova uses several values, for example the current of each phase.

**Restarting after a pause.** 30 seconds after the meter shows that there is room again. This avoids switching the charge on and off too often.

## What the meter must send

- **A value at a fixed interval, even when nothing changes.** Otherwise Nova thinks the meter has stopped.
- **Values that arrive quickly.** A value should reach Nova at most 10 seconds after the meter measures it. This is the delay on the way, not the time between two values (30 seconds there is fine). No averages over several minutes.
- **The power of the whole house, car included.** It is negative when you send solar power to the grid.
