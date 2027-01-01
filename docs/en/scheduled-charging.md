[Français](../fr/scheduled-charging.md) · [All guides](README.md)

# Charge at off-peak rates

Set up to six time slots without a password.

## Cheap night hours

1. Open **Settings** > **Schedule** and tick **Schedule charging**.
2. Select the days charging should start. For Friday night into Saturday, choose Friday, set **Start** to 22:00 and **End** to 06:00.
3. Check **Time zone**, tap **Save** and check the displayed charger time.
4. On the **Charging** screen, choose **Scheduled**.

![The Schedule page: every night from 22:00 to 06:00, with a random start and a goal of 20 kWh](../images/en/schedule.png)

Plug in whenever you like. The screen shows the next start time. Charging starts within a minute of the time shown and stops at the end of the slot. An end time at or before the start time means the slot ends the next day.

## Not everyone at the same minute

**Random start (min)** delays the start of each slot by a few minutes, chosen at random, so that all chargers do not start together when off-peak rates begin. Enter the longest delay, up to 60, then **Save**; 0 turns it off.

Example: with 30 and a slot from 22:00, charging may start at 22:17 one night and 22:04 the next. The **Charging** screen shows the real time. **Boost** still starts at once.

The slot still ends at the same time. A short slot then leaves less time, and a goal may not be reached.

## Sun by day, top-up at night

With [solar charging](solar-charging.md) enabled, tick **Charge with the sun outside the slots**. Keep **Scheduled** selected on the **Charging** screen.

## Words to know

**Stop at a goal** limits energy delivered during scheduled slots. For a goal of 20 kWh, if the car has already received 8 kWh since plug-in, scheduled charging can add another 12 kWh.

The goal stays set for future sessions. Solar and Boost count towards the total. Solar charging can continue beyond the goal, as can **Normal** and **Boost**.

To limit just this session, use [**This charge**](user-guide.md#stop-this-charge-after-a-time-or-an-energy).

## I need the car now

In **Solar** or **Scheduled** mode, tap **Boost**, choose a duration (2 hours by default) or **Until unplugged**, then tap **Start**.

Boost respects the current limit and load shedding. It can lift a pause and clears a session limit already reached. **Stop the Boost** returns to the previous mode without restoring the pause. A power cut cancels Boost.

## Time and time zone

After a power cut, scheduled charging waits for the clock to sync over the Internet or with the local time server set on the **Network** page. Solar and Boost still work. If the displayed time is wrong, correct the time zone and save.

[After a power cut](troubleshooting.md#scheduling-after-a-power-cut)
