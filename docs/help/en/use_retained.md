# Use retained values

Only for **MQTT** sources.

**Leave this unchecked** to wait for a fresh reading. A message stored by the broker may be hours old.

If enabled, load shedding can use an old reading to lower current. It cannot use it to raise current or resume charging.

Nova always accepts a retained **Power limit received**.

[Full guide](../../en/home-meter.md#more-details)
