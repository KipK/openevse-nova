[Français](../fr/user-guide.md) · [All guides](README.md)

# User guide

For daily use. To set up a new charger, see the [installation guide](installation.md).

> Nova is in early development and not yet validated with a real car. Anyone on your home Wi-Fi can start or stop charging.

## Find your charger again

From a phone or computer on your home Wi-Fi, open either:

- the name, for example `http://nova-a1b2c3.local`;
- the number, for example `http://192.168.1.50`. Your router's list of devices shows it.

Some devices do not understand `.local` names: use the number. Save the page as a bookmark.

The page is in English or French and follows your phone's language. You can change it in **Settings**, under **Language**.

## Charge your car

Plug the car in. In **Normal** mode, charging starts by itself, unless you had paused it.

## The Charging screen

![The Charging screen: power, allowed maximum, current, energy, time, mode and the Pause button](../images/en/charging.png)

The top of the screen says what is happening, for example **No vehicle connected**, **Vehicle connected**, **Charging now** or **Charging paused**.

| On screen | What it means |
|---|---|
| **Power** | how fast the car is charging, in kW |
| **Allowed maximum** | the most current the car may take right now |
| **Chosen limit** | the limit you chose |
| **Measured current** | what the car takes now |
| **Session energy** | energy given since the car was plugged in |
| **Charging time** | time spent charging since the car was plugged in |

**Details** shows every limit and what blocks charging. A greyed value is old. The **History** tab does nothing yet.

## Charging modes

- **Normal**: the car charges when it can. This is the usual mode.
- **Solar**: the car charges with the solar power your home does not use. Offered once [solar charging](solar-charging.md) is turned on.
- **Scheduled**: the car charges at the hours you choose. Offered once [the schedule](scheduled-charging.md) is turned on.
- **Off**: the charger does not charge until you choose **Normal** again. Off stays on even after a power cut.

In **Solar** and **Scheduled**, **Boost** charges now, for a time or until unplugged: see [I need the car now](scheduled-charging.md#i-need-the-car-now).

## Pause and resume

Press **Pause** to stop for a while, and **Resume** to go on. A short press on the charger's own button does the same in the **Normal**, **Solar** and **Scheduled** modes.

A power cut or a restart cancels a pause: the charger may then start again, or show **Paused by the controller.** and wait for **Resume**. In **Solar** mode, the car may also start again with the next sun, and in **Scheduled** mode with the next slot. To keep it stopped, choose **Off**.

After a pause, the charger waits at least 30 seconds before it starts again. The screen shows **Resumes in** with the time left. Press **Stay paused** if you do not want it to restart.

## Set a charging limit

1. Press **Charging limit**. On a computer, it is already on the right.
2. Choose **Permanent**, or **Temporary** for a limit that ends by itself.
3. Choose the current with the slider; **−** and **+** change it by 1 A. The lowest is 6 A, the highest is the installer maximum.
4. For **Temporary**, choose the **Duration** the same way, from 5 minutes to 24 hours. **−** and **+** change it by 5 minutes.
5. Press **Apply limit**.

**Remove the limit**, under **Temporary**, goes back to your permanent limit. A temporary limit needs the charger to know the time, which it gets from the Internet.

## Stop this charge after a time or an energy

For this time only, you can ask the charger to stop after, say, 2 hours or 10 kWh.

1. Press **Charging limit** (on a computer, it is already on the right), then **This charge**.
2. Choose **Duration** or **Energy**.
3. Choose the value with the slider: from 5 minutes to 24 hours, or from 1 to 200 kWh. **−** and **+** change it by 5 minutes or 1 kWh.
4. Press **Apply limit**.

While a limit is set, the Charging screen shows how much is done, for example **4.2 of 10 kWh**, and how much is left. These figures take the place of **Session energy** or **Charging time**; **Details** still shows both.

**What counts**

- Only charging time, or energy given to the car. Pauses do not count.
- Counting starts when you press **Apply limit**. With no car plugged in, it starts at plug-in.
- The energy is Nova's estimate. The car shows a little less, because some is lost on the way.
- The car may stop earlier by itself, for example when its battery is full.

**When it is reached**, charging stops and the screen says so. To charge more:

- press **Resume without limit**, or press the charger's button briefly. In the first 30 seconds after the stop, neither works yet: wait a moment;
- or set a new limit: charging then starts again by itself, unless you had paused it.

**What ends the limit**

- Unplugging the car. The next car starts without a limit.
- **Charging limit** > **This charge** > **Remove the limit**, at any time. Removing a limit that was reached lets charging start again.
- Once it is reached: **Resume without limit**, **Resume** (shown if you had paused, or if the charge was stopped at the charger), a short press on the button, or leaving the mode **Off**.

A pause, a change of mode or a fault does not end a limit that is not reached yet. Anyone on your home Wi-Fi can set or remove it. It is a convenience, not a safety device.

**After a power cut or a restart**

- The limit is still there. A limit that was reached is saved at once, and the charge stays stopped.
- A limit not reached yet may count up to 5 minutes of charging again: the car then gets a little more.
- A limit set or removed in the last 30 seconds before the cut may be lost, or come back.
- If you swapped cars during the cut, the charger cannot always tell.

**When the next car does not charge.** Normally, unplugging is enough. After a power cut or a restart, the charger may not have seen the car leave, for example when a delay timer is set in the charger itself. Press **Resume without limit** or **Resume**.

**Before going back to an older firmware**, in this order: choose the mode **Off**, then **Remove the limit**, then wait 30 seconds and check that no **Settings not saved** warning is shown. Choosing **Off** first keeps charging from starting when you remove the limit. If a limit is still set when you install it, the older version starts in mode **Off**, with a limit of 6 A: choose **Normal** to charge again, and set your charging limit again.

## Why is charging limited or paused?

The lowest limit always wins. The message on the Charging screen names it.

| Message | What it means |
|---|---|
| **Stopped after …, as asked.** | [The limit of this charge](#stop-this-charge-after-a-time-or-an-energy) is reached |
| **Your limit sets the maximum.** | You chose this limit. Raise it if you wish |
| **Installation limit** | The maximum set by the installer |
| **The cable limits charging** | Your charging cable cannot carry more |
| **Controller limit** | The maximum of the charger itself |
| **Controller communication limit** | A safety limit while the two parts of the charger lose contact |
| A message about the **sun** | Mode **Solar**: see [Solar charging](solar-charging.md#messages-on-the-charging-screen) |
| A message about the **schedule**, a slot or a **goal** | Mode **Scheduled**: see [Scheduled charging](scheduled-charging.md) |
| A message about your **house** or your **meter** | [Load shedding](load-shedding.md) is protecting your main breaker |
| **Charger fault** | The charger has stopped for safety. See [the table below](#if-something-is-wrong) |

A **warnings** badge at the top of the Charging screen means something needs your attention. Press it to read more.

## Energy

The Charging screen shows the energy and charging time since the car was plugged in. The figures stay after you unplug, until the next car is plugged in.

The total since the meter started is in **Settings** > **Charger status**, under **Total energy**.

Nova works these figures out itself. Use them as a guide, not as a bill.

## Settings

![The Settings screen](../images/en/settings.png)

| On the Settings screen | What you find there | Password |
|---|---|---|
| **Charger status** | total energy, temperature, network, versions, warnings | no |
| **Preferences** (on the screen itself) | **Language** and **Theme**: **Automatic**, **Light** or **Dark** | no |
| **Schedule** | [charge at the hours you choose](scheduled-charging.md) | no |
| **Wi-Fi** | the network in use; changing it | to change |
| **Installer** | [the charger's main settings and updates](installation.md#the-installer-page) | yes |
| **MQTT** and **Measurements** | [your home's meter](home-meter.md) | yes |
| **Load shedding** | [protect your main breaker](load-shedding.md) | yes |
| **Solar** | [charge with your solar surplus](solar-charging.md) | yes |

Pages under **Coming later** do nothing yet. **Developer** is not needed to use the charger. The password is the [installer password](installation.md#the-installer-password).

## Put Nova on your phone

A bookmark is enough to use Nova. To have it as an app with its own icon, you need a secure `https://` address: see [Secure address and phone app](https-access.md).

## If something is wrong

| What you see | Likely cause | What to do |
|---|---|---|
| The page does not open | Phone on another network, or the charger's number changed | Join your home Wi-Fi. Look for the number in your router. Check the charger has power |
| **No connection to the charger. Reconnecting…** | Wi-Fi is weak or the charger is off | Move closer to your router and check the power |
| **The charger refused the live connection.** | Too many pages or devices are open | Close other pages |
| **Charging off** | The mode is **Off** | Press **Switch back to Normal** |
| **Paused by the controller.** | Something else stopped it, such as a timer set in the charger, or Nova restarted | Press **Resume** |
| **Set the charger clock first.** | The charger does not know the time | Check that your Wi-Fi reaches the Internet |
| **Charging controller not responding** | The two parts of the charger no longer talk | Switch off the charger's breaker for a minute, then on again. This cancels a pause. If it stays, call your installer |
| **Charger fault** | The charger detected an electrical problem | See below |

**Charger fault.** Note the code. Switch off the charger's breaker, then unplug the car. Do not touch a damaged cable. If nothing looks burnt, switch on once. If the fault returns, leave it off and call an electrician.

For anything else (another Wi-Fi network, a lost password, an update), see the [installation guide](installation.md#if-something-is-wrong).
