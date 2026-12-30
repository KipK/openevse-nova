# Measurements

For each value, choose a **Source**:

- **MQTT**: connect Nova to the broker first, then enter the message name, called a **topic**, for example nova/meter/grid_power.
- **HTTP**: your sender gives the value to Nova. Create a token in **Access** first.

For a power limit, set up **Grid power**. For a current limit, set up each phase used. Leave the others disabled.

After you tap **Save**, Nova waits for fresh readings. Load shedding may pause charging or limit it to 6 A meanwhile.

[Full guide](../../en/home-meter.md#choose-the-measurements)
