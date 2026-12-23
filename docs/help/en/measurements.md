# Measurements

Nova does not measure your house. Your electricity meter does, and your smart home system (for example Home Assistant) sends the values to Nova with MQTT. Home Assistant does not do it by itself: it needs an automation, which is recipe A of the guide.

A **topic** is the name under which one value is sent, for example nova/meter/grid_power. Each topic carries one plain number, such as 1240, with no unit and no other text.

In each row you need, type the topic exactly as it is sent:

- A power limit in Load shedding needs **Grid power**.
- A current limit needs the current of each phase that the charger uses.
- **Voltage** and **Power limit received** are optional.

Leave the other rows empty.

Set things up in this order: **MQTT**, then **Measurements**, then **Load shedding**.

When you save, Nova forgets the values and waits for new ones. If load shedding is on, charging pauses or drops to 6 A meanwhile. This can take more than a minute.

[Full guide](../../mqtt-meter-recipe.md#choose-the-measurements)
