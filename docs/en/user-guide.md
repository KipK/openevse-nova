[Français](../fr/user-guide.md) · [All guides](README.md)

# User guide

## Before you start

- Nova is in early development and **not yet validated with a real car**. Do not rely on it for your daily charging.
- A qualified electrician must do the electrical installation.
- The **maximum current** you set in Nova must match the circuit that feeds the charger. A value too high can overheat the wiring.
- Anyone on your home Wi-Fi can open Nova and start or stop charging. Settings need a password.

## First setup

You need the charger powered on, a phone or computer, and the name and password of your home Wi-Fi.

1. In the Wi-Fi list of your phone, choose the network called `nova-` followed by six characters, for example `nova-a1b2c3`. Its password is `openevse`. This is the charger's own Wi-Fi, called the **access point**.
2. A page often opens by itself. Press **Open in browser** or **Continue here**. If nothing opens, type `http://192.168.4.1` in your browser.
3. Press **Start setup**.
4. **Create the installer password**: 6 to 32 characters, without accents. It protects the settings. Note it down: [a lost password is hard to recover](#you-lost-the-installer-password).
5. **Access-point password**: replace `openevse` with your own password of at least 8 characters, or press **Skip this step**.
6. **Installer maximum**: type the **Maximum current (A)** the circuit allows, for example `16`. Choose **Single-phase** or **Three-phase** under **Phase count**. Ask your electrician if you are not sure. Tick **I confirm commissioning.** and press **Save**.

   If a car is plugged in, charging can start about 60 seconds later.

7. **Connect to Wi-Fi**: press **Scan**, choose your home network, type its password and press **Connect**.
8. Note the two addresses shown. Then press **Finish: switch off the setup network and open Nova on my network**.
9. If the page does not come back by itself, connect your phone to your home Wi-Fi and open one of the two addresses.

![The setup step where you type the maximum current and choose the number of phases](../images/en/setup.png)

## Find your charger again

From a phone or computer on your home Wi-Fi, open either:

- the name, for example `http://nova-a1b2c3.local`;
- the number, for example `http://192.168.1.50`. Your router's list of devices shows it.

Some devices do not understand `.local` names: use the number. Save the page as a bookmark.

Nova's page is in English or French and follows your phone's language. You can change it in **Settings**, under **Language**.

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

**Details** shows every limit and what blocks charging. A greyed value is old.

### Charging modes

- **Normal**: the car charges when it can. This is the usual mode.
- **Off**: the charger does not charge until you choose **Normal** again. Nova remembers this, even after a power cut.

### Pause and resume

Press **Pause** to stop for a while, and **Resume** to go on. A short press on the charger's own button does the same in **Normal** mode.

A power cut or a restart cancels a pause: the charger may then start again, or show **Paused by the controller.** and wait for **Resume**. To keep it stopped for sure, choose **Off**.

After a pause, the charger waits at least 30 seconds before it starts again. The screen shows **Resumes in** with the time left. Press **Stay paused** if you do not want it to restart.

## Set a charging limit

1. Press **Charging limit**. On a computer, it is already on the right.
2. Choose **Permanent**, or **Temporary** for a limit that ends by itself.
3. Choose the current with **−** and **+**. The lowest is 6 A, the highest is the installer maximum.
4. For **Temporary**, choose the **Duration**, from 1 minute to 24 hours.
5. Press **Apply limit**.

**Clear temporary limit** goes back to your permanent limit. A temporary limit needs the charger to know the time, which it gets from the Internet.

## Why is charging limited or paused?

The lowest limit always wins. The message on the Charging screen names it.

| Message | What it means |
|---|---|
| **Your limit sets the maximum.** | You chose this limit. Raise it if you wish |
| **Installation limit** | The maximum set by the installer |
| **The cable limits charging** | Your charging cable cannot carry more |
| **Controller limit** | The maximum of the charger itself |
| **Controller communication limit** | A safety limit while the two parts of the charger lose contact |
| A message about your **house** or your **meter** | [Load shedding](load-shedding.md) is protecting your main breaker |
| **Charger fault** | The charger has stopped for safety. See [the table below](#if-something-is-wrong) |

A **warnings** badge at the top means something needs your attention. Press it to read more.

## Energy

The Charging screen shows the energy and time of the current session. The figures stay after you unplug, until the next car is plugged in.

The total since the meter started is in **Settings** > **Charger status**, under **Total energy**.

Nova works these figures out itself. Use them as a guide, not as a bill.

## Settings

![The Settings screen](../images/en/settings.png)

| Page | What you find there | Password |
|---|---|---|
| **Charger status** | total energy, temperature, network, versions, warnings | no |
| **Preferences** | **Language** and **Theme** (light or dark) | no |
| **Wi-Fi** | the network in use; changing it | to change |
| **Installer** | maximum current and the settings below | yes |
| **MQTT** and **Measurements** | [your home's meter](home-meter.md) | yes |
| **Load shedding** | [protect your main breaker](load-shedding.md) | yes |

Pages under **Coming later** do nothing yet. **Developer** is not needed to use the charger.

### The installer password

Type it and press **Unlock**. The pages lock again after 10 minutes without use, and after one hour in any case. Press **Lock** when you have finished. After 5 wrong passwords, you must wait, longer each time.

Once unlocked, **Installer** holds:

- **Installer maximum**: maximum current and number of phases.
- **System settings**: the **Voltage per phase** (230 V in Europe, 240 V in the US), the charger's name (**Host name**), **Extra host names** and the **Time server**. They apply after a restart.
- **Energy meter**: **Import the controller total** takes over the total the charger had counted before. **Reset the meter** sets it to zero, for good.
- **Access point and restart**: change the access-point password, **Restart Nova**, or **Factory reset**.
- **Firmware update** and **Change password**.

## Update the firmware

The firmware is Nova itself. You need the new firmware file, ending in `.bin`, made for your charger.

1. If the car is charging, press **Pause**.
2. Open **Settings** > **Installer**, unlock, then press **Firmware update**.
3. Choose the file under **Firmware image**, and type the installer password.
4. Press **Review installation**, then **Install firmware**.
5. Wait for Nova to restart. Do not cut the power.

Your settings are kept. If the new version does not start properly, the charger goes back to the previous one and says **Update failed. Previous version running.**

If the file is not a Nova firmware, Nova asks you to confirm. Unplug the car first. Nova's settings are then lost.

## Put Nova on your phone

A bookmark is enough to use Nova. To have it as an app with its own icon, you need a secure `https://` address: see [Secure address and phone app](https-access.md).

## If something is wrong

| What you see | Likely cause | What to do |
|---|---|---|
| The page does not open | Phone on another network, or the charger's number changed | Join your home Wi-Fi. Look for the number in your router. Check the charger has power |
| The `nova-` Wi-Fi network is back | The charger cannot reach your home Wi-Fi for more than a minute | Check your router. To change network, join `nova-`, open `http://192.168.4.1`, then **Settings** > **Wi-Fi** |
| Only an error with `origin_rejected` | You use a name Nova does not know | Open Nova with its number, then add the name in **Extra host names** and restart |
| **No connection to the charger. Reconnecting…** | Wi-Fi is weak or the charger is off | Move closer to your router and check the power |
| **The charger refused the live connection.** | Too many pages or devices are open | Close other pages |
| **Charging controller not responding** | The two parts of the charger no longer talk | Cut the power to the charger for a minute. If it stays, call your installer |
| **Charger fault** | The charger detected an electrical problem | Unplug the car, note the fault code, cut the power for a minute. If it comes back, stop using the charger and call an electrician |
| **Charging off** | The mode is **Off** | Press **Switch back to Normal** |
| **Paused by the controller.** | Something else stopped it, such as a timer set in the charger, or Nova restarted | Press **Resume** |
| **Set the charger clock first.** | The charger does not know the time | Check that your Wi-Fi reaches the Internet |
| **Installer settings unreadable** | Stored settings are damaged | Set the installer maximum again, or call your installer |

### You lost the installer password

There is no way to read it or reset it from the page. The charger's Wi-Fi module must be connected to a computer by USB, erased, and Nova installed again. All settings are lost. Ask your installer. This is also the case if Nova says the installer credentials are unreadable.

### Start over

If you know the password, **Factory reset** erases every setting, password and energy total. You are asked for the password and to type `factory-reset`. Then do [the first setup](#first-setup) again.
