# Power limit received

Optional. To reduce available power at peak times, your home automation sends the limit in W or VA.

Nova applies the lower of the two limits. **0 pauses charging.**

- **MQTT**: send it with **retain: true**.
- **HTTP**: send it once per change.

Until a value arrives, also after a restart or a save of MQTT or Measurements, the power limit of **Load shedding** applies.

[Full guide](../../en/home-meter.md#power-limit-received)
