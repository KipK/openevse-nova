# Voltage

Optional. The voltage of **one phase at the charger**: about 230 V in Europe, 240 V in the US. Type the **topic**, not the number of volts. Example: nova/meter/grid_voltage.

- Do not send 400 V: in Europe, this is the voltage between two phases.
- Do not send 120 V: in the US, this is the voltage of a wall socket, not of a 240 V charger.

Nova uses it twice: to count the energy of the charge, and to turn the power limit of Load shedding into amps.

A wrong value is a real problem. Example: your limit is 9000 and the house uses 3000 W without the car, on one phase. At 230 V, the car may take 26 A. If the topic sends 120, Nova allows up to 50 A, far over your limit.

If you leave this row empty, Nova uses the voltage set in **Settings, Installer**. It also does so after a restart or a save, until a value arrives.

[Full guide](../../mqtt-meter-recipe.md#6-voltage)
