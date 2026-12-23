# Load shedding

Nova slows or pauses charging so that the house does not use more than your supply allows. When the house uses less, the charge speeds up or starts again by itself.

It reacts after some seconds. It does not replace your main breaker.

Do these steps in order:

- **MQTT**: connect Nova to your broker.
- **Measurements**: type the topic of **Grid power** and check the value.
- **Installer**: check **Maximum current (A)** and **Phase count**, then save. They are those of the charger, not of the house.
- **Load shedding**: turn on **Enable load shedding**, fill in at least one limit, then save.

Each limit needs its value in Measurements: the power for the power limit, the current for the current limit. If you save before the values arrive, charging pauses or drops to 6 A until they do.

Which limit?

- **One phase**: the power limit alone is enough for most homes. Example: with a 9 kVA supply, type 9000 in **Power limit (W or VA)** and leave the other settings as they are.
- **Three phases**: fill in **Current limit per phase (A)** too, if your meter gives the amps of each phase, because one phase can be overloaded while the total looks fine.

[Full guide](../../en/load-shedding.md#quick-setup)
