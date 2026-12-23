# Grid power

The power of the **whole house**, car included: the total, if you have three phases. A power limit in Load shedding needs it.

Type the **topic**, not a number. Example: nova/meter/grid_power. Choose the power (W or VA), not the energy (kWh).

- **Positive**: the house takes power from the grid.
- **Negative**: the house sends power to the grid. Without solar panels, this must never show.

Example: the house takes 1.24 kW. The topic must send 1240, not 1.24.

To check, switch on a kettle: the value should rise by about 2,000 W.

- **Wrong way round?** Change the sign in your home automation. In recipe A of the guide, set **factor: -1**.
- **About 1000 times too small?** Your meter sends kW. Convert it to W: in recipe A, set **factor: 1000**. Otherwise load shedding never slows the charge.

**W or VA?** Some meters, such as the French Linky, give VA. Send that value as it is: Nova counts 1 VA as 1 W. The VA figure is never lower than the W figure, so Nova can only be a little more careful.

[Full guide](../../mqtt-meter-recipe.md#2-recipe-a-home-assistant-automation-recommended-for-json-only-sources)
