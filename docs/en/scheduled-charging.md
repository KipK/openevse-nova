[Français](../fr/scheduled-charging.md) · [All guides](README.md)

# Scheduled charging

The charger can charge your car at the hours you choose, for example when electricity is cheaper. It is off until you turn it on. Nobody needs a password for it.

> Scheduled charging is new. It has been tried in simulation only, **not yet with a real car**. Some cars go to sleep after hours of waiting and do not start: check the first nights.

## Cheap night hours

1. Open **Settings** > **Schedule** and tick **Schedule charging**.
2. Set the days, the **Start** and the **End** of a slot, for example 22:00 to 06:00. A slot that ends at or before its start ends the next day. You can have up to 6 slots.
3. Check the **Time zone**, press **Save**, then check the charger time shown below it.
4. On the Charging screen, choose the mode **Scheduled**.

Plug the car in at any time. The screen says when charging starts. It starts within a minute of the start time, and stops at the end of the slot.

To charge only a certain amount, tick **Stop at a goal** and choose the energy.

## Sun by day, top-up at night

With [solar charging](solar-charging.md) turned on, tick **Charge with the sun outside the slots**. By day the car takes the solar power your home does not use. At night it charges during your slots. With a goal, the slots only add what the sun did not give.

## I need the car now

In the modes **Solar** and **Scheduled**, press **Boost**, keep 2 hours or choose another time, then press **Start**. You can also choose **Until unplugged**. **Stop the Boost** gives the charge back to the mode. It does not bring back a pause that the Boost ended.

A Boost respects your current limit and load shedding. After a power cut, it is forgotten.

## Words to know

| Word | What it is | Counted |
|---|---|---|
| Current limit (A) | How fast the car may charge | at every moment |
| Session limit | Stop this charge after a time or an energy | from when you set it |
| Goal | How much energy the slots may complete | from the moment the car is plugged in |
| Boost | Charge now, without waiting | from your tap |

Three things to know about the goal:

- A **Boost** and the mode **Normal** ignore it.
- After a power cut, it can be passed by up to 5 minutes of charging.
- If another car was plugged in while load shedding, or something else, held the charge after a power cut, Nova takes it for the first car. A **Boost** or a higher goal charges it.

## Time and time zone

The charger asks the time server set on the **Installer** page for the time. After a power cut it waits until it has the time: without Internet, the slots do not start, but **Boost** and the sun still work. The time server can be on your home network: some home routers can.

Once saved, the **Schedule** page shows the charger's own time, in the saved zone. If it is wrong, choose another zone and press **Save**.

## Go back to an older version

Do this before you install an older version, in this order:

1. Choose the mode **Off**.
2. For a version older than session limits, also **Remove the limit** of this charge.
3. In **Settings** > **Schedule**, press **Clear the schedule**.
4. Wait one minute and check that no "Settings not saved" warning shows.

Otherwise the older version starts in mode Off at 6 A and says that your settings are lost. After the installation, choose your mode again.
