[Français](../fr/badges.md) · [All guides](README.md)

# Charge with a badge

If your charger has a badge reader, you can keep charging for the people who have a badge. At first access is free: nobody needs one.

The badge alone is enough to start, stop and resume charging, even without Wi-Fi.

## Every day

| I want to… | What to do |
|---|---|
| Charge | Present the badge, then plug the car in within a minute. Or plug in first, then present the badge |
| Stop | Present the same badge |
| Resume | Present it again |

Hold the badge at the reader for about one second. Between two presentations, take it away for at least three seconds. A badge left on the reader counts only once.

Example: in the evening Anna plugs in her car in **Scheduled** mode and presents her badge. Charging starts by itself at 22:00. If she changes her mind at 21:00, she presents her badge again and nothing starts.

- The chosen mode is respected: in **Solar** or **Scheduled**, the car waits for the sun or the planned time. In **Off**, a badge starts nothing.
- After a stop, the charger waits 30 seconds before it starts again. You do not need to present the badge another time.
- If the house uses too much power, [load shedding](load-shedding.md) makes the car wait. It then starts by itself.
- While Anna's car charges, Marc's badge does nothing.
- If a [limit for this charge](user-guide.md#stop-this-charge-after-a-time-or-an-energy) stopped the car, presenting the badge removes the limit and starts charging again.

**You must present the badge again** once the car has been unplugged, and after a power cut, an update or a restart of the charger. So after a power cut at night, the car waits for your badge. The [**Start**](user-guide.md#start-each-charge-yourself) of a charge is different: it is not asked again after a power cut.

## Add a badge

1. Open **Settings** > **Access** and type the [installer password](installation.md#the-installer-password).
2. Under **Badges**, type a name, for example “Anna”, then press **Add badge**.
3. The charger's screen shows `Tap new badge`. Present the badge to the reader within a minute: `Badge added` appears there, and **Badge added.** on the page.
4. Tick **Require a badge to charge**.

You can store up to 16 badges. To delete one, press **Remove**. If this badge started the current charge, the charge stops. While a badge is required, at least one must remain.

**Ticking the box stops the current charge.** Then present a badge to resume it.

A phone usually cannot serve as a badge: it gives a different number each time.

## Start without a badge

Forgot your badge? With **Allow start without badge from the web page or MQTT**, the **Charging** screen offers **Start without badge** when a car is plugged in. The option is off at first.

**Anyone on your network can then start charging**, also from the charger's own Wi-Fi. So can Home Assistant, if you ticked [**Accept commands**](home-assistant.md#accept-commands): [the card](home-assistant.md#the-card-for-your-dashboard) then shows the same button.

This permission is for the car plugged in. The next one needs a badge, or another **Start without badge**. Any stored badge can stop this charge.

Without this option, anyone can still pause from the page, and resume a charge that a badge already allowed.

## What the charger says

| Charging screen | Charger's screen | What to do |
|---|---|---|
| **Present your badge to charge.** | `Tap badge` | Present your badge |
| **Unknown badge.** | `Unknown badge` | This badge is not stored: add it |
| **The badge reader does not respond.** | `RFID error` | See below |

While you add a badge, the charger's screen can also say `Already stored` (this badge is already in the list) or `Badge not added` (add it again).

The charger's screen shows these texts only if [Nova writes on it](user-guide.md#the-chargers-screen).

## If the reader stops responding

The current charge goes on. No new charge can start, not even with **Start without badge**.

Until it is repaired, untick **Require a badge to charge** in **Settings** > **Access**. Your badges stay stored.

If the page says that the badge settings are damaged, press **Turn protection off**, then add your badges again.

## Good to know

- **A badge can be copied.** It keeps a passer-by from using your charger, but it is not a high-security lock.
- Nova never shows or sends the number of a badge. Names appear only on the **Access** page.
- **An older firmware may ignore badges.** If you [install one](installation.md#go-back-to-an-older-firmware), then check who can charge.
