# Load shedding

## What it does

Load shedding lets your car charge with the power your home is not using. You give Nova a limit for your whole electricity supply. Nova reads your electricity meter. When the house uses more, Nova lowers the charging current. When the house uses less, Nova raises it again. If there is not enough for the car, charging pauses, then restarts by itself.

A car cannot charge below 6 A. That is about 1,400 W on one phase, or 4,100 W on three phases.

It helps you avoid tripping your main breaker. It reacts after some seconds, so it does not replace the breaker.

## Before you start

Your meter must send its readings to Nova by MQTT. See [the meter recipe](mqtt-meter-recipe.md).

- **Send at a fixed interval, even when nothing changes.** Otherwise Nova thinks the meter has stopped.
- **Send fresh values, at most 10 seconds old.** Do not send averages over several minutes, because Nova would react too late.
- **Send the right numbers.** Power is for the whole house, car included. It is negative when you export solar power.

Then turn load shedding on in **Settings, Load shedding**. You need the installer PIN.

## The settings

**On or off.** Turns load shedding on. You must also set a power limit, a current limit, or both. With both, the stricter one wins.

**Power limit** (1,000 to 500,000 W). The most your whole house should draw, car included. Set it a little under your subscription, to leave room while Nova reacts. Example: 5,700 W for a 6 kVA subscription. If your meter gives VA instead of W, enter the same kind of number.

**Current limit per phase** (6 to 1,000 A). The most each phase should carry, car included. Example: 23 A for a 25 A breaker. It needs the current readings: L1 alone for a single-phase charger (the phase the charger is on), or L1, L2 and L3 for a three-phase charger. Exported current counts too.

Some meters update the current later than the power. In that case, use the power limit alone, because late currents make Nova slow and can stop charging for nothing. The [meter recipe](mqtt-meter-recipe.md) shows how to check.

**Refresh delay** (5 to 600 seconds). Nova stops trusting a reading older than this. Default: 60 seconds. Set it to at least twice the time between two readings from your meter. Then one missed reading does no harm. If your meter sometimes skips more, set it longer. A longer delay also means Nova takes longer to notice a dead meter.

**When data is missing.** What Nova does without fresh readings.

- **Stop** (default): charging pauses. This is the safe choice.
- **Minimum**: the car charges at 6 A or less. Nova cannot see your house then, so choose this only if 6 A always fits. If the last readings showed no room, charging stays paused.

**Rise filter** (0 to 900 seconds; default 60). Nova raises the current only after there has been room for this long. This avoids going up and down with every appliance. A rise can take a little longer than the number you set, about 70 seconds for 60. Cuts never wait, and neither does a restart after a pause. Keep 60, or at least longer than your meter's delay. With 0, a rise still takes a few seconds.

**Changing limit (optional).** You can lower the power limit from your home automation, for example at peak hours. This has its own topic in the MQTT settings. Nova uses the lower of the two limits. To lift it, send a higher number. Sending "unavailable" keeps the last limit.

## Example 1: single phase, 6 kVA

Settings: power limit 5,700 W, the rest unchanged. Your meter sends a reading every 30 seconds. The voltage is 230 V, the charger goes up to 32 A, and the car takes what Nova allows.

| What happens | Meter shows | Car gets |
|---|---|---|
| The house uses 1,200 W and you plug in | 1,200 W | 19 A (4,370 W) |
| An oven (2,000 W) starts | 7,570 W | 10 A (2,300 W) |
| A kettle (2,000 W) starts too | 7,500 W | pause |
| The kettle stops | 3,200 W | 10 A, about 30 seconds later |
| The oven stops | 3,500 W | 19 A, about a minute later |

## Example 2: three phase, 3 × 25 A

Settings: current limit 23 A. No power limit, because a total does not show one overloaded phase. The car charges on three phases.

| What happens | Meter shows (L1, L2, L3) | Car gets |
|---|---|---|
| The house alone | 8, 5, 3 A | 15 A |
| The car is charging | 23, 20, 18 A | 15 A |
| A heater (5 A) starts on L1 | 28, 20, 18 A | 10 A |
| Instead, a 15 A appliance starts on L1 | 38, 20, 18 A | pause |

## If the meter stops

Nova keeps the current it had until the refresh delay has passed. Then it pauses or drops to 6 A, as you chose. The car may need a few more seconds to follow. Until that moment, Nova cannot know if your house is using more.

When readings come back, Nova waits for two of them, at least 5 seconds apart. A paused charge then restarts after about 30 seconds more, if there is room.

The same wait happens when Nova starts and when you save the MQTT settings. With a meter that sends every 30 seconds, allow up to a minute and a half.

If Nova restarts during a pause, for example after a power cut, you may have to press **Resume**. A firmware update does not need this.

## How fast it reacts

Take one appliance switching on while the car charges steadily. The longest wait is about:

**time until your meter sends + delay to reach Nova + time for the car to follow + 1 second**

The car takes 2 to 10 seconds to follow.

- Meter that sends every 30 seconds, 2 seconds of delay: at most about 45 seconds.
- Meter that also sends at once after a big change: at most about 15 seconds.

It can take longer when several things change close together, or right after the car's own current changed. Nova then finishes the cut with the next readings. In our simulations, a 30-second meter needed up to about 2 minutes in bad cases.

After a pause, charging never restarts sooner than 30 seconds.

## The voltage reading

Nova uses the voltage to turn spare watts into amps for the power limit. A voltage far below the real one lets the charge go over your limit. For example, 120 V sent for a 240 V charger doubles every step up. Send the voltage the charger itself receives, or leave the voltage topic empty. Nova then uses the voltage set in the installer system page. The current limit does not use the voltage.

## When something looks wrong

| What you see | Why | What to do |
|---|---|---|
| Paused for lack of recent meter data | The meter stopped, or sends less often than the refresh delay, or skips unchanged values | Check the age of each reading on the MQTT page. Send at a fixed interval, or set a longer delay |
| Paused just after a start or a settings save | Nova is waiting for two readings | Wait up to a minute and a half |
| A reading is missing | A limit needs a topic that is empty | Fill in the topic, or remove that limit |
| A reading is in error | The meter sends text such as "unavailable", or an impossible number | Check the sensor |
| Paused, readings are fine | There is less than 6 A of room | Switch something off, or check your limit |
| Charging often stops and restarts | The room left is close to 6 A | Use fewer appliances while charging |
| The house goes over the limit for a while | Old readings, late currents or a wrong voltage | Check the three points in the [meter recipe](mqtt-meter-recipe.md) |
| Still paused after Nova restarted | Nova no longer knows the pause was its own | Press **Resume** |
| Nova says the shedding settings are lost | Stored settings are damaged | The installer enters the charger limits and load shedding settings again |

A car that charges on one phase of a three-phase charger may need several readings to settle under a power limit.
