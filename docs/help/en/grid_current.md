# Grid current

The current of **one phase of the whole house**, car included, in amps. Only a current limit in Load shedding needs it. Otherwise, leave it empty.

Type the **topic**, not the number of amps. Example: nova/meter/grid_current_l1.

- **Single-phase charger**: one row, for the phase the charger is on. If you do not know which one, ask your electrician.
- **Three-phase charger**: one topic for each of L1, L2 and L3.

Example: for 12.5 A, the topic must send 12.5. If your meter sends milliamps, the row shows 12,500 A and says **Refused by Load shedding**. Send the value in amps instead.

Some meters send their amps several seconds after their watts. Late amps can slow or pause the charge for no reason. To check, while the car is not charging, switch a kettle on, then off: the amps and the watts must change together. If the amps are late, use the power limit alone. On three phases, no single phase is then protected. The guide explains the test.

[Full guide](../../mqtt-meter-recipe.md#7-late-values)
