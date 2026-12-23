# Use retained values

**Leave this off.** Most homes never need it.

A broker can keep the last message of a topic and send it again when Nova connects. This old value may date from hours ago, for example if the meter has stopped since.

- **Off**: Nova ignores these old values and waits for the next one from your meter.
- **On**: Nova uses the old value at once and marks it as retained. For load shedding, it can only lower the charging current. It never raises it and never ends a pause.

Example: your meter sends a value every 30 seconds. With this option off, the first value comes 30 seconds at most after a restart. That is all the option saves you.

**Power limit received** does not need this option: Nova accepts a retained limit even when it is off.

[Full guide](../../mqtt-meter-recipe.md#retained-measurements)
