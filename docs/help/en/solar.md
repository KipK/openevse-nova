# Solar charging

In mode **Solar**, the car charges with the solar power your home does not use. It takes between 6 A and your charging limit. 6 A is about 1,400 W on one phase, 4,100 W on three phases.

Set up in this order:

- send your meter to Nova (**MQTT**, then **Measurements**);
- check the maximum current and the phase count in **Installer**;
- turn on solar charging, choose **What Nova follows** and your battery, then **Save**;
- choose **Solar** on the Charging screen.

**Check the sign.** Compare "go to the grid" or "come from the grid" with your meter. Then charge in mode **Normal**, in steady sun, and wait for a new value: less must go to the grid, or more must come from it. If it is the other way round, change the sign where the value is sent (with the Linky solar automation, swap apparent_power and injected_v_a). If it does not move, the meter does not see the car (with a home battery, watch the battery too).

Charging starts after about a minute of steady sun. A start, and the return of the sun after a cloud, need new values from every measurement used: up to 2 minutes when one comes only every 60 seconds.

After you turn solar charging off, check on the **Charging** screen that the car still charges, or press **Resume**: a charge that was just starting can stay paused.

[Full guide](../../en/solar-charging.md#quick-setup)
