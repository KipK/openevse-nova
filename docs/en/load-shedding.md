[Français](../fr/load-shedding.md) · [All guides](README.md)

# Why does charging slow down at home?

Does charging slow down when you turn on the oven? That’s **load shedding**. When enabled, Nova adjusts charging as your household uses more or less power to help you stay within your supply limit.

If there’s too little power left, charging pauses. **You don’t need to restart it.** Once enough power is available, the car can take about 30 seconds to resume charging.

Load shedding takes time to react. **It does not replace your main breaker.**

[Understand a meter message](#when-something-looks-wrong) · [Set up load shedding](#quick-setup)

## An example

One phase, a 6 kVA contract (limit 6000, 230 V, a 32 A charger).

| The house, without the car | The car gets |
|---|---|
| uses 1,200 W | 20 A |
| plus an oven (2,000 W) | 12 A |
| plus a kettle (2,000 W) | a pause: less than 6 A is left |
| the kettle stops | 12 A |

---

## Load shedding setup for installers

### Quick setup

Do the steps in this order. If you save load shedding before the meter values arrive, charging pauses or drops to 6 A until they do. These pages ask for the installer password, unless you [left them open](installation.md#choose-which-pages-ask-for-the-password).

1. [Connect the meter](home-meter.md), by MQTT or [over HTTP](home-meter.md#send-the-values-over-http). Switch on a 2,000 W kettle and check that **Grid power** rises by about 2,000 W. Without solar panels, you should never see `The house sends`. If either check fails, have the setup checked before continuing.
2. **Check the charger's limits.** In **Settings** > **Electrical installation**, check **Maximum current of the circuit** and **Phase count**, then **Save**. They describe the charger, not the house: they must match what the electrician installed. Nova cannot save load shedding before this. If Nova says that it cannot read the saved limits, set the maximum current again, check the phase count, and tick **I confirm the phase count.** and **I confirm commissioning.**
3. Open **Settings** > **Load shedding** and turn on **Enable load shedding**.
4. Fill in **Power limit (W or VA)** with the power of your electricity contract:

   | Your contract | Type |
   |---|---|
   | 6 kVA | 6000 |
   | 9 kVA | 9000 |
   | 12 kVA | 12000 |

   Nova adds no margin of its own. If you want one, type a lower number.

5. **Three phases?** If your meter gives the amps of each phase, fill in **Current limit per phase (A)** too: one phase can be overloaded while the total looks fine.
6. Press **Save**. Leave the other settings as they are.

With one phase and a 9 kVA contract, you have typed one number: 9000.

![The load shedding page with a power limit of 9000](../images/en/load-shedding.png)

### If the meter stops

Nova waits 90 seconds by default, then does what you chose under **When meter values stop arriving**:

- **Pause charging**: the safe choice, and the usual one.
- **Charge at 6 A**: about 1,400 W on one phase, or 4,100 W on three phases. Nova no longer sees your house. Choose it only if your house and the car together can never go over your limit at that power. If the last values left no room for the car, charging stays paused. But after a restart, Nova has forgotten them: the car may charge at 6 A even if the house uses too much.

When the meter works again, charging goes back to normal by itself.

### The other settings

**Current limit per phase (A).** With one phase and a meter that gives the power, leave it empty. Fill it in when:

- you have one phase and your meter gives amps but no power. Example: a 45 A main breaker, type `45`;
- you have three phases. Example: a 3 × 25 A main breaker, type `25`.

Use the **main breaker** of the house, not the charger's breaker. A mark such as 15/45 is a range: look at what the breaker is set to. If your contract is lower than the breaker, type the amps of the contract (9 kVA on one phase: 45. 12 kVA on three phases: 20).

It counts everything on the phase, car included. It needs the current of each phase the charger uses, in **Measurements**. With both limits set, the stricter one wins. If your meter sends its amps late, use the power limit only ([how to check](home-meter.md#late-values)).

**Meter value is too old after (seconds).** About three times the time between two values of your meter: `90` for one every 30 seconds. A longer value makes Nova notice a stopped meter later.

**Wait before raising the current (seconds).** Keep `60`. Nova speeds up only after the power has been free that long. A shorter wait can let the house go over the limit. It never delays slowing down.

**A limit that changes during the day.** Your home automation can lower the power limit, for example at peak hours: see [Power limit received](home-meter.md#power-limit-received). Over MQTT send it retained; over HTTP, once per change. After a restart or a save of the settings, your configured limit applies until it arrives again.

**W or VA.** Some meters give VA instead of W. Nova counts 1 VA as 1 W. Convert nothing.

### The limit exceeded signal

Optional. Some meters send their power late, but can say at once that your subscribed power is exceeded. With this on/off signal, Nova slows down sooner. To set it up, see [Send the limit exceeded signal](home-meter.md#send-the-limit-exceeded-signal).

The signal can only lower the current. **It does not replace the meter**: the power limit and the meter values are still needed. **Nor does it guarantee that your supply will not trip.**

While the signal is on:

- A meter value over the limit lowers the current by the right amount, as usual.
- If none arrives within **Delay before 6 A** (15 seconds), charging drops to 6 A.
- If one arrives, the delay starts again, once. If the signal is still on at its end, charging drops to 6 A.
- At 6 A, charging goes on while the meter sends recent values within the limit. If the signal is still on after the same delay again and there is no recent value, charging pauses until the signal goes off, even if the meter comes back at once.
- The current never rises.

Once the signal is off, the usual rules apply. A charge that the signal had paused first waits for **Wait before raising the current** (60 seconds). It then restarts at 6 A, stays there at least as long again, and speeds up.

An `ON` counts for 15 minutes at most, unless it is sent again.

**Which delay?** Keep 15 seconds. Example with a 7.4 kW car:

| Car at 6 A at the latest, with a delay of | 15 seconds | 10 seconds |
|---|---|---|
| no meter value over the limit | after 23 seconds | after 18 seconds |
| one arrives late, barely over the limit | after 38 seconds | after 28 seconds |

On a 6 kVA contract already fully used, the meter can trip after about 24 seconds (computed). There, 10 seconds gives more margin, at the price of a few drops to 6 A that were not needed.

**Same limit for both.** Give Nova the same **Power limit** as the one the signal warns about, usually your contract. If Nova's is higher, the overrun can go on while the car charges at 6 A.

### If Nova restarts

If Nova had paused the charge, it remembers, and charging resumes by itself when there is room. This is also true after a power cut.

But a power cut cancels a pause you made with **Pause**. To keep the charger stopped, choose the mode **Off**.

Sometimes Nova is not sure that it paused the charge itself. It then shows `Paused. Press Resume to charge.` and waits for **Resume**. This can happen if you had pressed **Pause** before the restart, after two restarts close together, or after a failed update.

### How fast Nova reacts

- **Slowing down**: at once, on the next meter value. With one appliance switched on, within about 15 to 45 seconds, depending on how often your meter sends. Several changes close together can take up to about 2 minutes.
- **Speeding up**: about 60 to 90 seconds after the power becomes free, sometimes longer.
- **Restarting after a pause**: about 30 seconds after there is room again.

For the meter to work well, it must send a value at a fixed interval, even when nothing changes, and each value must reach Nova within 10 seconds. It must not send an average over several minutes.

### When something looks wrong

These messages show on the **Charging** screen. For the others, such as `Paused. Press Resume to charge.`, see the [user guide](user-guide.md#if-something-is-wrong). If you chose **Charge at 6 A**, they can start with `Charging at 6 A:` or `Limited to 6 A:`.

| What you see | Why | What to do |
|---|---|---|
| `Paused: the meter has not sent a recent value. Resumes by itself.` | The meter is off, or sends too rarely | Under **What Nova sees**, check how old each value is. No new value: check the meter. Values arrive slowly: raise **Meter value is too old after (seconds)** |
| `Paused: Nova is waiting for a second meter reading. Resumes by itself.` | Nova just restarted, or meter settings were saved | Wait up to a minute and a half |
| `Paused: the house uses too much. Resumes by itself.` | A car cannot charge below 6 A | Switch something off, or wait |
| `Paused: the limit exceeded signal. Resumes by itself.`, or `Charging at 6 A: the limit exceeded signal.` | Your meter or home automation says that your supply limit is exceeded | Switch something off, or wait. If it stays, check the value of **Limit exceeded signal** in **Measurements** |
| Charging often stops and restarts | What is left is close to 6 A | Use fewer appliances while the car charges |
| `Paused: a meter value is not set up.` or `no meter value is set up` | A limit is set, but its value is missing | The **Load shedding** page says which. Add its topic in **Measurements**, or empty that limit |
| `Paused: the meter sent a value Nova cannot read. Resumes by itself.` | The meter sent a word such as "unavailable", or an impossible number | Check the meter in your home automation |
| The house goes over the limit for a while | Values arrive late, or the voltage is wrong | See [Late values](home-meter.md#late-values) and [Voltage](home-meter.md#voltage) |
| **MQTT settings unreadable** | The stored meter settings are damaged | [Enter them again](home-meter.md#if-the-settings-were-lost) |
| `Paused: the load shedding settings were lost.` | The stored settings are damaged | Check and save **Maximum current of the circuit**, then fill in **Load shedding** again and save |
