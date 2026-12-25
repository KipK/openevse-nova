# Power limit received

Optional. To reduce available power at peak times, enter the MQTT topic for the limit in W or VA, for example nova/meter/grid_power_limit.

Nova applies the lower of the two limits. **0 pauses charging.**

Send this limit with **retain: true**. After a restart or saving MQTT or Measurements, only the local limit applies until the next message.

[Full guide](../../en/home-meter.md#power-limit-received)
