# Solar power for the car

A power that the car may use, preferably in W (VA is accepted), not in kW. Type the **topic**, not a number. Example: nova/meter/solar_power.

It is used when **What Nova follows** is Solar power for the car. Nova uses it as it is: it does not subtract the house or the battery.

It can be:

- **the production of your panels**, if you export but your meter does not show it. The house is then not subtracted, so the car buys more;
- **a value worked out by your home automation**: what the panels could give now, minus what the house uses **without the car**, minus what the battery should get first.

Take the car out of the house's consumption, or charging stops by itself again and again. With a limited or zero export, the production alone is not enough: the panels are turned down.

Send it at a fixed interval, and only while its source is still reporting. An old value would keep the car charging from the grid.

[Full guide](../../en/home-meter.md#solar-power-for-the-car)
