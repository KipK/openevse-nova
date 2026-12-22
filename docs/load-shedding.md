# Load shedding

Load shedding lets your car charge with the power your home is not using. Nova reads your electricity meter. When the house uses more, Nova slows the charge down. When the house uses less, Nova speeds it up again. If too little is left for the car, charging pauses, then restarts by itself.

It is an option, off until you turn it on. It helps you avoid tripping your main breaker. It reacts after some seconds, so it does not replace the breaker.

## Quick setup

1. Your meter must send its readings to Nova. See [the meter recipe](mqtt-meter-recipe.md).
2. Open **Settings, Load shedding** and turn on **Enable load shedding**. You need the installer PIN.
3. Fill in the **Power limit**: the power of your subscription.

   | Your subscription | Type |
   |---|---|
   | 6 kVA | 6000 |
   | 9 kVA | 9000 |
   | 12 kVA | 12000 |

   Nova adds no margin of its own. If you want one, type a lower number.

4. Save. Leave the other settings as they are.

Most homes need nothing more.

## When something looks wrong

| What you see | Why | What to do |
|---|---|---|
| Paused, the meter has not sent a recent value | The meter is off, or sends too rarely | Open **Settings, MQTT** and look at the age of each value. If it keeps growing, check the meter. If the values do come, only slowly, raise **Meter value is too old after** |
| Paused just after a start or after saving settings | Nova waits for two meter values | Wait up to a minute and a half |
| Paused because the house uses too much | Less than 6 A is left, and a car cannot charge below 6 A | Switch something off, or wait: charging restarts by itself |
| Charging often stops and restarts | What is left is close to 6 A | Use fewer appliances while the car charges |
| A meter value is not set up | A limit is set, but Nova does not receive the value it needs | Set up that value in **Settings, MQTT**, or empty that limit |
| The meter sent a value Nova cannot read | The meter sent a word such as "unavailable", or an impossible number | Check the meter in your home automation |
| The house goes over the limit for a while | The meter's values are old, or the voltage is wrong | See [Late values](mqtt-meter-recipe.md#7-late-values) and [Voltage](mqtt-meter-recipe.md#6-voltage) |
| Still paused after a power cut | Nova no longer knows why charging was paused | Press **Resume** |
| The load shedding settings were lost | The stored settings are damaged | Enter the charger limits, then the load shedding settings again |

## If the meter stops

Nova waits 90 seconds (**Meter value is too old after**), then does what you chose under **When meter values stop arriving**:

- **Pause charging.** The safe choice, and the default.
- **Charge at 6 A.** That is about 1,400 W on one phase, or 4,100 W on three phases. Nova no longer sees your house, so choose this only if your house and the car together can never go over your limit at that power. If the last values left no room for the car, charging stays paused.

When the meter works again, charging restarts by itself.

## The other settings

**Current limit per phase.** The most each phase may carry, car included, for example 25 A for a 25 A breaker. Use it on a three-phase supply, where one phase can be overloaded while the total looks fine. Nova then needs the current of each phase. With both limits set, the stricter one wins. Some meters send their amps later than their watts: use the power limit alone in that case ([how to check](mqtt-meter-recipe.md#7-late-values)).

**Meter value is too old after.** Choose about three times the time between two values of your meter, so that a missing value does no harm: 90 for a meter that sends every 30 seconds. Nova then also takes longer to notice a dead meter.

**Wait before raising the current.** Nova raises the charge only after power has been free for this long, about 70 seconds for a setting of 60. This avoids ups and downs when appliances switch on and off. Slowing down never waits. Keep 60, unless your meter's values arrive later than that.

**A limit that changes during the day (optional).** Your home automation can send Nova a lower power limit, for example at peak hours ([how](mqtt-meter-recipe.md#5-power-limit-topic-optional)). Nova uses the lower of the two. To go back, send a number at or above your normal limit. Sending 0 pauses charging.

If your meter gives VA instead of W, type your limit in VA. Do not convert it.

## Two examples

**One phase, 6 kVA.** Power limit 6,000 W, 230 V, a 32 A charger.

| What happens | Meter shows, before Nova reacts | The car then gets |
|---|---|---|
| The house uses 1,200 W and you plug in | 1,200 W | 20 A (4,600 W) |
| An oven (2,000 W) starts | 7,800 W | 12 A (2,760 W) |
| A kettle (2,000 W) starts too | 7,960 W | a pause: less than 6 A is left |
| The kettle stops | 3,200 W | 12 A, about 30 seconds later |
| The oven stops | 3,960 W | 20 A, about a minute later |

**Three phases, 25 A each.** Current limit 25 A, and a car that charges on three phases.

| What happens | Meter shows on L1, L2, L3, before Nova reacts | The car then gets |
|---|---|---|
| The house alone | 8, 5, 3 A | 17 A |
| A heater (5 A) starts on L1 | 30, 22, 20 A | 12 A |
| Instead, a 15 A appliance starts on L1 | 40, 22, 20 A | a pause: less than 6 A is left on L1 |

## How fast Nova reacts

When one appliance switches on while the car charges steadily, the house is back under the limit in at most:

- about 15 seconds with a meter that also sends at once after a big change;
- about 45 seconds with a meter that only sends every 30 seconds.

When several things change close together, Nova can need more than one meter value to slow down enough. In our simulations this took up to about 2 minutes in bad cases.

After a pause, charging waits at least 30 seconds before it restarts. This protects the charger.

## What the meter must send

- **A value at a fixed interval, even when nothing changes.** Otherwise Nova thinks the meter has stopped.
- **Fresh values,** at most 10 seconds old. No averages over several minutes.
- **The power of the whole house, car included.** It is negative when you send solar power to the grid.
