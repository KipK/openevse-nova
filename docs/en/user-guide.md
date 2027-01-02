[Français](../fr/user-guide.md) · [All guides](README.md)

# Charge your car

## Find your charger again

1. Connect your phone or computer to your home Wi-Fi.
2. In your browser, open the address shown during [first setup](installation.md), for example `http://nova-a1b2c3.local`.
3. Bookmark the page or [install Nova on your phone](https-access.md).

If the `.local` name doesn’t work, find the charger’s IP address in your router’s device list. Open that address, for example `http://192.168.1.50`.

## Charge your car

Plug in and select **Normal** on the **Charging** screen. Charging starts automatically when conditions allow, unless you chose to [start each charge yourself](#start-each-charge-yourself). If you paused charging earlier, tap **Resume**.

Look for **Charging now**. If the screen asks for a badge, see [Charge with a badge](badges.md). If the car is waiting or charging slowly, open **Details** or check [troubleshooting](troubleshooting.md).

## Charging modes

| I want to… | Mode |
|---|---|
| Charge as soon as possible | **Normal** |
| Use spare solar power | [**Solar**](solar-charging.md) |
| Charge at specific times | [**Scheduled**](scheduled-charging.md) |
| Keep charging off even after a power cut | **Off** |

**Solar** and **Scheduled** appear once enabled. Leaving early? Use [**Boost**](scheduled-charging.md#i-need-the-car-now) in either mode. To leave **Off**, choose **Normal**.

## Pause and resume

Tap **Pause**, then **Resume** when you’re ready. A short press on the charger’s button does the same unless the mode is **Off**. Switching to **Solar** or **Scheduled** also ends the pause.

The charger waits at least 30 seconds after a pause. Tap **Stay paused** during the **Resumes in** countdown to cancel the restart.

**A restart or power cut cancels a pause.** The car may start charging again automatically or wait for **Resume**. Choose **Off** to keep it stopped.

## Start each charge yourself

Do you prefer the car to wait until you say so? Open **Settings** > **Vehicle** (installer password), tick **Manual start**, then **Save** just below. It is off at first.

Example: you plug in at 6 pm. The screen says **Press Start to charge.** You tap **Start** and the car charges until you unplug it. The next time, it waits again.

- You can also turn on **Charge enabled** in [Home Assistant](home-assistant.md#accept-commands), or briefly press the charger's button, on chargers where it pauses charging. If charging stops again at once, use the page.
- It applies in mode **Normal** only. **Solar**, **Scheduled** and **Boost** do not wait for **Start**. A car that is only waiting for sun or a slot waits for **Start** if you then choose **Normal**.
- One **Start** is enough until you unplug. **After a power cut, a charge already started goes on by itself.** A car not started yet still waits.
- If [load shedding](load-shedding.md) holds the charge, you can press **Start** anyway: charging begins when there is room.
- If the charger cannot see the car, for example just after a power cut, **Start** lasts one minute. If the screen asks again, press it again.
- Turning the option on does not stop a charge in progress.
- Where [a badge is required](badges.md), the badge is the start.
- **It does not keep others from charging**: anyone on your Wi-Fi can press **Start**.

## Set a charging limit

To slow down charging, open **Charging limit** (on the right on a computer).

1. Choose **Permanent** or **Temporary**.
2. Set the current between 6 A and the installer maximum.
3. For a temporary limit, choose a duration from 5 minutes to 24 hours.
4. Tap **Apply limit**.

A temporary limit needs the [charger clock](scheduled-charging.md#time-and-time-zone). When time runs out or you tap **Remove the limit**, the permanent limit applies again.

## Stop this charge after a time or an energy

To add 10 kWh or charge for two hours just this once, follow these steps.

1. Open **Charging limit** > **This charge**.
2. Choose **Energy** (1 to 200 kWh) or **Duration** (5 minutes to 24 hours).
3. Set the amount and tap **Apply limit**.

Counting starts now or when you next plug in if the car is unplugged. Pauses don’t count. The car may stop sooner.

Once you reach the limit, wait 30 seconds before tapping **Resume without limit**. Unplugging normally clears the limit. [What happens after a power cut?](troubleshooting.md#session-limits-and-power-cuts)

If Nova receives your car’s values, you can also choose **Battery** or **Range**, for example to stop at 80 %: see [My car’s battery](vehicle.md).

Anyone on your Wi-Fi can start or stop charging, unless [a badge is required](badges.md) to start, and change this limit. Never rely on it for electrical safety.

## The Charging screen

![The Charging screen: power on a green block filled with the car’s battery, allowed maximum, battery, energy, time, mode and the Pause button](../images/en/charging.png)

The top of the screen says what is happening, for example **No vehicle connected**, **Vehicle connected**, **Charging now** or **Charging paused**. A label, **Plugged in** or **Unplugged**, tells about the car in the other cases.

During a charge, this block fills like a gauge: with your car’s battery, or else with what a charging limit has used. The dashed line marks the battery level where the charge stops. Without either, the block is one plain colour.

| On screen | What it means |
|---|---|
| **kW** and **A** | how fast the car is charging, and the current it takes |
| **Allowed maximum** | the most current the car may take right now |
| **Chosen limit** | the limit you chose |
| **Battery** or **Range** | your car’s value, if [Nova receives it](vehicle.md) |
| **Session energy** | energy given since the car was plugged in |
| **Charging time** | time spent charging since the car was plugged in |

**Details** shows every limit and what blocks charging. A greyed value is old. The controller gives the rating of a detachable cable only when it is lower than its own maximum; otherwise Nova shows for example **32 A or more**.

## The light on the charger

Some chargers have a colour light on their Wi-Fi board; others have none. The colour shows what the charger is doing.

| Colour | Meaning |
|---|---|
| **Green** | no car plugged in |
| **Yellow** | car plugged in, not charging |
| **Teal** (blue-green) | charging |
| **Violet** | paused, **Off**, or waiting for your go-ahead: badge, **Start**, schedule. With or without a car |
| **Red** | fault: see [troubleshooting](troubleshooting.md#if-something-is-wrong) |
| **White** | state not known yet, for example just after start-up, or contact lost inside the charger |

- **Steady**: the charger is on your home Wi-Fi.
- **Slow blinking**: the charger's own Wi-Fi is on, for example during setup.
- **Fast blinking**: the charger is joining your home Wi-Fi.
- **One, two or three flashes** every 2 seconds: someone is using [the button of the Wi-Fi board](installation.md#the-button-of-the-wi-fi-board).
- A fault is always steady red.

At power-on, the light shows red, green and blue in turn: this is a test.

When nothing changes, the light rests: after 1 minute it dims, unless you chose otherwise. A change, a warning, a fault, or a car plugged in or unplugged brings it back; red stays on during a fault. A short press on the charger's button may also wake it, but **it also pauses or resumes charging** (except in **Off**).

To change the brightness and the delay before rest, open **Settings** > **Light and screen**. It asks for the [installer password](installation.md#the-installer-password), unless the page was opened.

**The light is not a safety signal.** Its colour never tells you that a cable or plug is safe to touch.

## The charger's screen

If your charger has a two-line screen, Nova can write on it, in English, French, Spanish, German, Czech, Dutch, Italian, Portuguese or Hungarian, without accents. Nothing is downloaded. The screen cannot show Chinese, Japanese or Korean. It takes a controller of version 8.2.3 or later: see **Controller firmware** in **Settings** > **Charger status**.

Open **Settings** > **Light and screen**, choose a language under **Screen text**, for example **English**, then **Save** just below. The language of your page comes first in the list, when the screen can show it. This choice is for the screen only. To give the screen back to the charger, choose **The charger itself**.

The first line says what the charger is doing, and the current. The second shows in turn the energy of this charge, the next scheduled start or end, and the address of the Nova page. For example, during a charge:

    Charging  15.8 A
    Session 12.4 kWh

- The screen takes the colour of the light, without blinking. It goes dark after the delay before rest, but stays lit during a charge. To keep it always lit, untick **Turn the screen off at rest**.
- **A fault is always shown by the charger itself**, whatever you choose.
- If Nova stops or loses contact with the charger, the last text and colour can stay on the screen. Do not rely on them then; switching the charger off and on at the breaker clears them.

With the charger's own text, a pause with a car plugged in shows in white on the screen, while the light is violet.

## Energy

The Charging screen shows the energy and charging time since the car was plugged in. The figures stay after you unplug, until the next car is plugged in.

The total since the meter started is in **Settings** > **Charger status**, under **Total energy**.

Energy is an estimate. Your car may show a little less because of charging losses.

To change the theme, open [Settings](installation.md#settings).

## History

The **History** tab lists your last 50 charges, the newest first: when you plugged the car in, the energy given and the charging time, without the pauses. A charge appears when you unplug. For example:

    5/4/27, 1:30 AM    12.4 kWh    2:05:10

On 4 May 2027 at 1:30 in the morning, you plugged in; the car took 12.4 kWh in 2 hours and 5 minutes of charging.

![The History tab: one line per charge, with the date, the energy and the time](../images/en/history.png)

- **Charges under 0.1 kWh are not kept**, so that a faulty plug that connects and disconnects does not fill the list.
- **Unknown date**: Nova never learned the time before the charge ended, for example because your router stayed off after a power cut. The charge in progress during the update that brought History has no date either.
- **After a power cut**, at most the last 5 minutes of counting are lost. A charge that ended just before the cut may be missing from the list, or show a little less energy.
- **Anyone on your home network can read the list**, without a password.
- **Only a factory reset clears it**. Resetting the energy counter does not.

## Choose your language

The page speaks English. You can add French, Spanish, German, Czech, Dutch, Italian, Portuguese, Hungarian, Chinese (simplified), Japanese or Korean.

**From the top of the page.** If your phone is in one of these languages and the charger does not have it yet, two buttons appear at the top, for example **Français** and **English**. Press **Français**: the charger downloads French, then the page changes. Press **English** to stay in English: the buttons do not come back on this browser.

**From Settings.** Open **Settings** and choose under **Language**. To remove a language, press **Remove** with its name, just below, for example **Remove Deutsch**.

- One download is enough for the whole house. Each phone or computer keeps its own choice.
- If the Wi-Fi board has 4 MB of memory, the charger keeps **three** added languages. For a fourth, remove one first. With 16 MB, it keeps **all of them**.
- No password is needed: anyone on your Wi-Fi can add or remove a language.
- The charger needs Internet, and the time, which it gets from Internet. Without Internet, it stays in English for now.
- **With MQTT on**, add a language between two charges, not during one. MQTT stops for 30 seconds at most and comes back by itself.
- Your languages are kept after an update. The first page opened in a language brings it up to date, when no charge is running. Until then, new texts are in English.

**Was your page in French and now it is in English?** An earlier development version had French built in. Press **Français** at the top, once.

The "?" help windows and these guides exist in all these languages. The pictures show the page in English. Problem? See [A language does not arrive](troubleshooting.md#a-language-does-not-arrive).

## Update Nova

Your charger can fetch a published version of Nova by itself: this is the **Online update**. The charger and your phone or computer both need Internet. (**Manual update**, just below it on the page, is for [sending a file yourself](installation.md#update-the-firmware).)

1. Open **Settings** > **Firmware** and unlock the page if asked.
2. Under **Online update**, in **Versions**, keep the channel shown, or [choose another](#which-channel).
3. Tap **Check for updates**. The page shows **Version** with a **What’s new** link, or says **No other version in this channel.**
4. Tap **Install** (the button shows the version). A window asks you to confirm, with the installer password again unless the page is open.

The download takes a few minutes. **Charging waits during the update**, so plan it when the car can wait. If the car is charging, **Pause** first.

You can close the page: the charger goes on by itself. Open it again to see the progress. At the end the charger restarts and shows the new version under **Running version**. Your settings are kept, and if the new version does not start properly, the previous one comes back.

### Which channel?

| Channel | What you get | For whom |
|---|---|---|
| **Stable** | The finished versions, for example `v1.2.0` | Everyone. **If in doubt, choose this one** |
| **Beta** | The next version before it is finished, for example `v1.3.0-beta.2` | You want to try it early and report problems |
| **Development** | The latest changes, named by 7 characters, for example `1a2b3c4`. It can change every day | You help to test a fix, for example |

Beta and Development are **test versions**, tried little or never on a real charger: the page says so. A development version may not even have passed all the automatic tests. A channel may have nothing yet: the page then says **No other version in this channel.**

The page does not remember your choice: it starts on the channel of the version that runs. After you install a stable version, it is on **Stable** again, so choose **Beta** again for the next beta.

### Before you install an older version

The page says **This version may be older** when it cannot tell that the version is newer. This is always the case with a development version.

1. **First download the settings**: **Settings** > **Firmware**, **Settings file**, [Download the settings](installation.md#save-and-restore-the-settings). An older version may refuse this file: you are sure to be able to use it only once you are back on the newer version.
2. After the installation, **check your limits and protections**. An older version ignores, without saying so, the settings that it does not know.
3. **If Nova stays on Off or refuses your password**, switch the charger off and on again at its breaker: the newer version comes back. It comes back with its own mode, for example **Normal**, and may start to charge. To stay stopped, press **Off** again before you switch the charger off, or unplug the car. If the newer version does not come back, install it again from this page. Never use the [reset button of the Wi-Fi board](installation.md#the-button-of-the-wi-fi-board) for that: it erases your settings.

**No Internet, or a slow connection?** Use **Manual update**: you can still [send the update file](installation.md#update-the-firmware) from your phone or computer. Published versions are on the [Releases page](https://github.com/KipK/openevse-nova/releases) of the project. For example, download the file at home, then send it on the charger’s own Wi-Fi.

## If something is wrong

[Find your message and what to do next](troubleshooting.md).
