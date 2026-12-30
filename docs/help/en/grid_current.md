# Grid current

Fill this in only if load shedding limits current per phase.

Set up one source per phase used by the charger (an MQTT topic such as nova/meter/grid_current_l1, or HTTP). Each reading must cover the whole phase, including the car, in amps.

Check that amps and watts change together. Delayed readings can cause unnecessary pauses.

[Full guide](../../en/home-meter.md#late-values)
