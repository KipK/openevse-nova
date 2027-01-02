[Français](../fr/troubleshooting.md) · [All guides](README.md)

# Troubleshooting

On the **Charging** screen, tap a warning or open **Details** to see what’s holding up charging.

- [The page won’t open or the charger shows a fault](#if-something-is-wrong)
- [Charging slows down or pauses](#why-is-charging-limited-or-paused)
- [The charger is hot](#the-charger-is-hot) or [a safety check is off](#the-charger-health)
- [Values sent over HTTP are refused or missing](#values-sent-over-http)
- [An update does not work](#an-update-does-not-work)
- [A language does not arrive](#a-language-does-not-arrive)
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
| **Paused. Press Resume to charge.** | Someone paused the charge, or the charger was already stopped when Nova restarted | Press **Resume** |
| **Press Start to charge.** | You chose to [start each charge yourself](user-guide.md#start-each-charge-yourself) | Press **Start**. No button? Check that the car is plugged in |
| Charging doesn’t start on schedule | The car may have gone to sleep while waiting | Check the [charger clock and scheduled days](scheduled-charging.md). If both are correct, check whether the car is asleep |
| **Set the charger clock first.** | The charger does not know the time | Check that your Wi-Fi reaches the Internet |
| **Charging controller not responding** | The two parts of the charger no longer talk | Switch off the charger's breaker for a minute, then on again. This cancels a pause. If it stays, call your installer |
| **Charger fault** | The charger detected an electrical problem | See below |

**Charger fault.** Open **Details** and note the name and code of the fault. Switch off the charger's breaker, then unplug the car. Do not touch a damaged cable. If nothing looks burnt, switch on once. If the fault returns, leave it off and call an electrician.

For anything else (another Wi-Fi network, a lost password, an update), see the [setup guide](installation.md).

## Values sent over HTTP

The charger answers each message. `{"accepted":true}` means it has the values. Otherwise:

| Answer | What to do |
|---|---|
| `401` | The token is wrong, replaced or revoked. Check the `Bearer` line, or [create a new token](home-meter.md#the-token) |
| `403` | Use the charger's IP address in the sender's address |
| `409` `inputs_changed` | Settings were saved while the message arrived. Send it again with a fresh value |
| `400` | The message is not a plain list of fields and numbers: no unit, no quotes around a number, no time |
| `422` with a field name | That value is not set to **HTTP** on the page, is out of range (mA instead of A, for example), or the driving range is in the other unit (km or miles) |
| `503` | The charger is busy, for example during a reset. The next message will do |

**The row says "The sender reported no value":** the sender sent `null`. Look at its sensor. **"Nothing received from the sender yet."**: nothing arrived since the last start or save. Test with the [`curl` example](home-meter.md#send-the-values-over-http).

## Why is charging limited or paused?

The lowest limit always wins. The message on the Charging screen names it.

| Message | What it means |
|---|---|
| **Stopped after …, as asked.** | [The limit of this charge](user-guide.md#stop-this-charge-after-a-time-or-an-energy) is reached |
| **Stopped at …, as asked.** | [The battery level or range you chose](vehicle.md#stop-at-a-battery-level-or-a-range) is reached |
| **Waiting for a new value from the car.** | [Nova stops at the car’s next new value](vehicle.md#when-a-limit-does-not-stop-or-stops-late) |
| **Your limit sets the maximum.** | You chose this limit. Raise it if you wish |
| **Installation limit** | The maximum set by the installer |
| **The cable limits charging** | Your charging cable cannot carry more: [cable detection](charger-settings.md#cable-detection) |
| **Charger hot: current lowered to …** | [The charger protects itself from the heat](#the-charger-is-hot) |
| **Controller limit** | The [controller maximum](charger-settings.md#the-three-maximum-currents) |
| **Controller communication limit** | A safety limit when Nova loses contact with the controller |
| **Present your badge to charge.** | The charger [asks for a badge](badges.md) |
| A message about the **sun** | Mode **Solar**: see [Solar charging](solar-charging.md#messages-on-the-charging-screen) |
| A message about the **schedule**, a slot or a **goal** | Mode **Scheduled**: see [Scheduled charging](scheduled-charging.md) |
| A message about your **house** or your **meter** | [Load shedding](load-shedding.md) is protecting your main breaker |
| **Charger fault** | The charger has stopped for safety. See [the table above](#if-something-is-wrong) |

A **warnings** badge at the top of the Charging screen means something needs your attention. Press it to read more.

## An update does not work

Open **Settings** > **Firmware**. The running version only changes if the update succeeded.

| What the page says | What to do |
|---|---|
| **Cannot check for updates** | Check that your phone or computer has Internet. Or send the update file |
| **The charger cannot reach GitHub, or its connection is too slow** | Check that your router has Internet and that the Wi-Fi reaches the charger well. Or send the update file |
| **This version is not ready yet** | Wait ten minutes and check again |
| **A charge is in progress** | Tap **Pause** on the **Charging** screen, then try again |
| **No update is running** | The request did not reach the charger. Try again |
| **The update did not finish** or **The download failed** | Try again later, or send the update file |

[How to update](user-guide.md#update-nova) · [Send a file](installation.md#update-the-firmware)

## A language does not arrive

[How languages work](user-guide.md#choose-your-language)

| What you see | What to do |
|---|---|
| No language button at the top | The buttons show only when the charger is on your home Wi-Fi and its own `nova-` network is off. If you once pressed **English**, choose under **Settings** > **Language** |
| **The charger cannot reach the Internet.** | Check that your router has Internet. Just after the charger starts, wait a minute. Without Internet, it stays in English |
| **Try again after the charge.** | MQTT is on and the car is charging. Wait for the end, or tap **Pause**, then choose the language again |
| **Remove a language first.** | A Wi-Fi board with 4 MB of memory keeps three. Remove one under **Settings** |
| **Too many tries. Try again later.** | Wait up to an hour |
| **Charger busy. Try again.** or **The download failed.** | Wait a few minutes, and for the end of an update if one is running. Then try again |
| Some texts are in English after an update | Open the page when no charge is running, with Internet on the charger |

## The charger is hot

Above about 65 °C inside, the charger lowers the current by itself, down to 6 A if needed. Charging goes on, more slowly. The normal current comes back once it has cooled to about 60 °C. If it gets hotter still, charging stops with a fault.

- In full sun or in a closed box, give it shade and air.
- Choosing a lower [current limit](user-guide.md#set-a-charging-limit) also reduces the heat.
- If it happens in cool weather, or if you smell burning or see a mark on the cable or the plug, switch off the breaker and call an electrician. A loose wire heats up.

## The charger health

**Settings** > **Charger status** shows **Charger health**: how many faults the charger has counted since it was made, and which safety checks are on.

| Counter | What it counts |
|---|---|
| **Current leaks detected** | Electricity escaped somewhere other than through the car, and the charger cut the power |
| **Missing ground faults** | The charger did not find the earth connection of the house |
| **Stuck relay faults** | The switch inside the charger did not open when it should have |

These counters never go down by themselves, and stop at about 250. An old number is not a problem in itself: on some chargers, a simple power cut adds a missing ground. Watch whether a number **goes up**. If it does, call an electrician. For a stuck relay, switch off the breaker first.

**A safety check is off.** One of the charger's protections was turned off in its settings. Ask your installer why, and have it turned back on ([what each check does](charger-settings.md#safety)). The GFCI self-test may be off without a warning: it is not needed when the circuit already has its own GFCI.

**Not reported** means that the charger does not have this check, or that Nova cannot tell.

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
