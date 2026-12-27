# Voltage

Optional. Without a reading, Nova uses the voltage set under **Electrical installation**.

Enter the MQTT topic for **voltage per phase at the charger**, for example nova/meter/grid_voltage. For a 230 V charger, avoid the 400 V reading between phases. For a 240 V charger, avoid a 120 V outlet reading.

A low reading can cause load shedding to allow more power than your supply limit.

[Full guide](../../en/home-meter.md#voltage)
