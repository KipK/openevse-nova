# Battery power

The power of your home battery, in W or VA (not kW). Type the **topic**, not a number. Example: nova/meter/battery_power.

- **Positive**: the battery supplies the house.
- **Negative**: the battery charges.

Check it: the row in **Measurements** must say "supplies" or "is charging with" as your battery does. If it is the other way round, change the sign where the value is sent.

When it is needed:

- **Car first**: required. Without it, solar charging does not start.
- **Battery first**: optional. With it, Nova reacts faster when the battery supplies the house.

Otherwise, leave it empty.

Send it at a fixed interval, and only while the battery is still reporting. An old value would mislead Nova.

[Full guide](../../en/home-meter.md#battery-power)
