# Power limit received

Optional. Your home automation can lower the power limit during the day, for example at peak hours.

Do not type a limit here. Type the **topic** on which your home automation sends it, for example nova/meter/grid_power_limit.

Example: your limit in Load shedding is 9000. Your home automation sends 4000 at peak hours, then 9000 again. At peak hours, the car then gets only what the house leaves under 4000 W.

- Nova uses the lower of the two limits. The value received can never raise yours. A value of 0 pauses charging.
- The value is in W or VA. Nova counts 1 VA as 1 W, because the two are very close in a home.
- Send it as a **retained** message (in Home Assistant, **retain: true**): your broker keeps it and gives it back to Nova.

Nova forgets the received limit when it restarts, and when you save MQTT or Measurements. Until it arrives again, only the limit in Load shedding applies. A retained message comes back at once, even with **Use retained values** off.

[Full guide](../../mqtt-meter-recipe.md#5-power-limit-topic-optional)
