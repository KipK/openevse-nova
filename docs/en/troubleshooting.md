[Français](../fr/troubleshooting.md) · [All guides](README.md)

# Troubleshooting

On the **Charging** screen, tap a warning or open **Details** to see what’s holding up charging.

- [The page won’t open or the charger shows a fault](#if-something-is-wrong)
- [Charging slows down or pauses](#why-is-charging-limited-or-paused)
- [My car is waiting for sunshine](solar-charging.md#messages-on-the-charging-screen) or [a scheduled slot](scheduled-charging.md#time-and-time-zone)
- [The charger is waiting for meter readings](load-shedding.md#when-something-looks-wrong)
- [The next car won’t charge](#session-limits-and-power-cuts)
- [My car’s battery is missing or the charge does not stop](vehicle.md#when-a-limit-does-not-stop-or-stops-late)
- [I forgot the installer password](installation.md#you-lost-the-installer-password)

## If something is wrong

| What you see | Likely cause | What to do |
|---|---|---|
| The page does not open | Phone on another network, or the charger’s IP address changed | Join your home Wi-Fi. Look for its IP address in your router’s device list. Check the charger has power |
| **No connection to the charger. Reconnecting…** | Wi-Fi is weak or the charger is off | Move closer to your router and check the power |
| **The charger refused the live connection.** | Too many pages or devices are open | Close other pages |
| **Charging off** | The mode is **Off** | Press **Switch back to Normal** |
| **Paused by the controller.** | Something else stopped it, such as a timer set in the charger, or Nova restarted | Press **Resume** |
| Charging doesn’t start on schedule | The car may have gone to sleep while waiting | Check the [charger clock and scheduled days](scheduled-charging.md). If both are correct, check whether the car is asleep |
| **Set the charger clock first.** | The charger does not know the time | Check that your Wi-Fi reaches the Internet |
| **Charging controller not responding** | The two parts of the charger no longer talk | Switch off the charger's breaker for a minute, then on again. This cancels a pause. If it stays, call your installer |
| **Charger fault** | The charger detected an electrical problem | See below |

**Charger fault.** Note the code. Switch off the charger's breaker, then unplug the car. Do not touch a damaged cable. If nothing looks burnt, switch on once. If the fault returns, leave it off and call an electrician.

For anything else (another Wi-Fi network, a lost password, an update), see the [setup guide](installation.md).

## Why is charging limited or paused?

The lowest limit always wins. The message on the Charging screen names it.

| Message | What it means |
|---|---|
| **Stopped after …, as asked.** | [The limit of this charge](user-guide.md#stop-this-charge-after-a-time-or-an-energy) is reached |
| **Stopped at …, as asked.** | [The battery level or range you chose](vehicle.md#stop-at-a-battery-level-or-a-range) is reached |
| **Waiting for a new value from the car.** | [Nova stops at the car’s next new value](vehicle.md#when-a-limit-does-not-stop-or-stops-late) |
| **Your limit sets the maximum.** | You chose this limit. Raise it if you wish |
| **Installation limit** | The maximum set by the installer |
| **The cable limits charging** | Your charging cable cannot carry more |
| **Controller limit** | The maximum of the charger itself |
| **Controller communication limit** | A safety limit when Nova loses contact with the controller |
| A message about the **sun** | Mode **Solar**: see [Solar charging](solar-charging.md#messages-on-the-charging-screen) |
| A message about the **schedule**, a slot or a **goal** | Mode **Scheduled**: see [Scheduled charging](scheduled-charging.md) |
| A message about your **house** or your **meter** | [Load shedding](load-shedding.md) is protecting your main breaker |
| **Charger fault** | The charger has stopped for safety. See [the table above](#if-something-is-wrong) |

A **warnings** badge at the top of the Charging screen means something needs your attention. Press it to read more.

## Session limits and power cuts

**To continue charging**, wait 30 seconds, then tap **Resume without limit** or briefly press the charger button. You can also set a new limit. Charging then resumes unless you paused it.

Unplugging or choosing **Charging limit** > **This charge** > **Remove the limit** clears the limit. Removing a reached limit can restart charging. **Resume**, **Boost** or leaving **Off** also clears a reached limit.

A pause, mode change or fault leaves an active limit in place until it is reached.

**After a power cut or a restart**

- The limit is still there. A limit that was reached is saved at once, and the charge stays stopped.
- A limit not reached yet may count up to 5 minutes of charging again: the car then gets a little more.
- A limit set or removed in the last 30 seconds before the cut may be lost, or come back.
- If you swapped cars during the cut, the charger cannot always tell.

**When the next car does not charge.** Normally, unplugging is enough. After a power cut or a restart, the charger may not have seen the car leave, for example when a delay timer is set in the charger itself. Press **Resume without limit** or **Resume**.

## Scheduling after a power cut

Charging may exceed the goal by up to five minutes of charging. If you swapped cars during the outage and charging stayed on hold, Nova may still count energy from the previous car. Check the goal before raising it or starting a **Boost**.
