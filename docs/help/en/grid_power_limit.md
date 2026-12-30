# Power limit received

Optional. To reduce available power at peak times, your home automation sends the limit in W or VA.

Nova applies the lower of the two limits. **0 pauses charging.**

- **MQTT**: send it with **retain: true**.
- **HTTP**: send it once per change.

After a restart or saving MQTT or Measurements, only the local limit applies until the next message.

[Full guide](../../en/home-meter.md#power-limit-received)
