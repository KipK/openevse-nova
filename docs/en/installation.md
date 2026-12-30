[Français](../fr/installation.md) · [All guides](README.md)

# Set up and maintain your charger

[Before you install](#before-you-install-nova) · [First setup](#first-setup) · [Updates](#update-the-firmware) · [Lost password](#you-lost-the-installer-password) · [Button of the Wi-Fi board](#the-button-of-the-wi-fi-board)

> A qualified electrician does the electrical installation. The **maximum current** set in Nova must match the circuit: too high can overheat the wiring.

## Before you install Nova

Your charger holds two programs: Nova, and the one of the **controller**, the board that handles the electrical safety. Nova needs a controller of **version 8.2.3 or later**. If yours is older, have it updated first: Nova cannot do it. Once Nova runs, the version is under **Controller firmware** in **Settings** > **Charger status**, with a warning if it is too old.

With an older version, charging can stay blocked. Or, after a power cut, it can start before Nova applies your settings: badge, schedule, current limit.

If an older charger starts charging by itself with a timer set on its own display, turn that timer off. Use Nova's [schedule](scheduled-charging.md) instead.

## First setup

You need the charger powered on, a phone or computer, and the name and password of the home Wi-Fi.

1. In the Wi-Fi list of your phone, choose the network called `nova-` followed by six characters, for example `nova-a1b2c3`. Its password is `openevse`. This is the charger's own Wi-Fi, called the **access point**.
2. A page often opens by itself. Press **Open in browser** or **Continue here**. If nothing opens, type `http://192.168.4.1` in your browser.
3. Press **Start setup**.
4. **Create the installer password**: 6 to 32 characters, without accents. Note it down: [a lost password is hard to recover](#you-lost-the-installer-password).
5. **Access-point password**: to replace `openevse`, type your own password of at least 8 characters and press **Confirm password change**. Or press **Skip this step**.
6. **Installer maximum**: set the **Maximum current of the circuit**, for example 16 A. Choose **Single-phase** or **Three-phase** under **Phase count**. Ask the electrician if you are not sure. Tick **I confirm commissioning.** and press **Save**.

   If a car is plugged in, charging can start about 60 seconds later.

7. **Connect to Wi-Fi**: press **Scan**, choose the home network, type its password and press **Connect**. To use the charger without home Wi-Fi, press **Skip this step**: you then reach it through its own Wi-Fi only.
8. Note the two addresses shown. Then press **Finish: switch off the setup network and open Nova on my network**.
9. If the page does not come back by itself, connect your phone to the home Wi-Fi and open one of the two addresses.

![The setup step where you set the maximum current and choose the number of phases](../images/en/setup.png)

## The installer password

It protects the settings. Type it and press **Unlock**. Reloading the page keeps you unlocked; a new tab asks for it again. The pages lock by themselves after 10 minutes without use, and after one hour in any case. Tap the padlock at the top of the page (**Lock**) when you have finished, especially on a shared device. After 5 wrong passwords, you must wait, longer each time.

## Choose which pages ask for the password

At first every settings page asks for the password, except **Schedule**. To change this, open **Settings** > **Access**, untick the page under **Protected pages**, type the installer password and press **Save**. **Access**, **Electrical installation** and **Safety** always ask.

For example, leave **Solar** open so that everyone at home can turn solar charging on or off.

**Anyone can use an open page**: every device on your home Wi-Fi or on the charger's own Wi-Fi, and anyone on the Internet if you made Nova reachable from there. Before you open a page:

- **Load shedding**, **Solar**, **Measurements**, **MQTT**: wrong values can stop load shedding from protecting your main breaker.
- **Energy counter**: anyone can set the total to zero, for good, or change the [current calibration](charger-settings.md#current-calibration), and wrong values can stop load shedding and the overcurrent check from protecting.
- **Network**: someone can connect the charger to another network. A machine there that has the address of your MQTT broker then receives its password.
- **Firmware**: anyone can [restart the controller](charger-settings.md#restart-the-controller), and any firmware can be installed. It can change everything, the electrical limits and safety checks included, read your Wi-Fi and MQTT passwords, and stay even if you protect the page again.
- **The charger's own Wi-Fi counts too.** It starts by itself when the home Wi-Fi is lost, and everyone can find its factory password, `openevse`. Change it first, on **Network**.

A factory reset from the page always asks for the password.

A meter or a home automation that sends values over HTTP needs no password but a [token](home-meter.md#the-token), created in **Settings** > **Access**.

## Update the firmware

The firmware is Nova itself. You need the new firmware file, ending in `.bin`, made for your charger. **Install Nova files only, from a source you trust.** Nova checks the file but does not verify the publisher’s signature. Other firmware may ignore your maximum current.

1. If the car is charging, press **Pause**.
2. Open **Settings** > **Firmware**. Unlock the page if it is protected.
3. Choose the file under **Firmware image**. If the page is protected, enter the installer password again.
4. Press **Review installation**, then **Install firmware**.
5. Wait for Nova to restart. Do not cut the power.

Your settings are kept. If the new version does not start properly, the charger goes back to the previous one and says **Update failed. Previous version running.**

If the file is not a Nova firmware, Nova asks you to confirm. Unplug the car first. Nova's settings are then lost.

## Go back to an older firmware

If a [limit for this charge](user-guide.md#stop-this-charge-after-a-time-or-an-energy) is set, first choose the mode **Off**, tap **Remove the limit**, wait 30 seconds, and check that no **Settings not saved** warning is shown.

If you have used [scheduled charging](scheduled-charging.md), first choose the mode **Off**, open **Settings** > **Schedule**, press **Clear the schedule**, wait one minute, and check that no **Settings not saved** warning is shown.

These steps prevent charging from restarting when you remove the limit. An older version that cannot read the saved limit or schedule may start in **Off** at 6 A and report lost settings. After installation, check your limit and select your mode again.

If you have used [solar charging](solar-charging.md), do this **before** you install an older version, in this order:

1. Choose the mode **Normal**.
2. In **Settings** > **Solar**, put the other settings back: **Power sent to the grid**, **Home battery** **None**, **Accepted grid power** 0, **Keep charging when the sun drops** 300. Press **Save**.
3. Turn off **Enable solar charging** and **Save**.
4. In **Settings** > **Measurements**, empty the topics of **Battery power** and **Solar power for the car**, and **Save**.

If you skip steps 1 to 3, an older version installed over Wi-Fi does not work: no charging, and limits and updates are refused, until a restart brings the newer version back. If the mode was still **Solar**, it becomes **Off**, with a limit of 6 A. An older version installed by USB lets the installer save the limits again.

If you skip step 4, the older version loses all your MQTT settings and topics, those of load shedding too.

## Save and restore the settings

Under **Settings** > **Firmware**, **Settings file**, you can keep your settings in a file on your phone or computer, for example before you replace the Wi-Fi board.

**In the file**: the schedule, load shedding, solar, the measurements, the vehicle, the light, the screen text, the wake options and your current limit. **Not in it**: the passwords, the token, the network, the MQTT broker, the badges, the pages opened without a password, the controller settings, the energy total and the history. Keep the file to yourself all the same: it describes your home.

**To save**, press **Download the settings**.

**To restore**:

1. On a new board, do [the first setup](#first-setup) first, with the same maximum current, phases and voltage. If you changed the voltage, restart Nova. If you use MQTT, set the broker too.
2. Choose **Off** on the **Charge** screen.
3. In **Settings** > **Firmware**, choose the file. Nothing is changed yet: the page lists what will change, for example `power_limit_w: 9000 → 6000`. If nothing differs, it says so and there is no **Restore** button.
4. Read the list, above all load shedding and the measurements, then press **Restore**. Stay on the page until it says that the settings are restored.
5. If your meter sends its values over HTTP, create a token under **Settings** > **Access** and give it to the sender. Look at **Settings** > **Measurements**: the values must arrive and be right. If you use a [received power limit](home-meter.md#power-limit-received), send it again: until then, only your own limit applies. **Power limit in use**, under **Load shedding**, shows it.
6. Choose the mode again on the **Charge** screen.

**If the restore stops half-way**, the page says at which setting. What was sent before is kept, and the rest is as it was. Check that the charger is still in **Off**, correct what the message says, then choose the file again: only what is missing is sent.

## Start over

If you know the password, **Factory reset**, on the **Firmware** page, erases every setting, password, badge, energy total and the [history](user-guide.md#history). You are asked for the password and to type `factory-reset`. Then do [the first setup](#first-setup) again. If the **Charging** screen then shows a pause, tap **Resume**.

## You lost the installer password

There is no way to read it or change it from the page, and open pages do not help: **Access** still asks for the password. You have to erase the charger with [the button of its Wi-Fi board](#the-button-of-the-wi-fi-board), then do [the first setup](#first-setup) again. All settings are lost.

The same button helps if Nova says the installer credentials are unreadable. But if Nova also shows **Storage is read-only**, do not open the charger for it: the button cannot erase anything. In that case, or if the button does not work, the Wi-Fi board must be connected to a computer by USB, erased, and Nova installed again.

## The button of the Wi-Fi board

The Wi-Fi board has its own small button, often marked `BOOT` or `GPIO0`. It is not the button on the front of the charger.

> **Danger: mains voltage.** This button is inside the charger, which must be opened: leave it to a qualified electrician. It only works with the charger powered on, so live parts are within reach.

The colour light of the board flashes to guide you. If [Nova writes on the charger's screen](user-guide.md#the-chargers-screen), it also says what to do.

### Turn on the charger's own Wi-Fi

For example, you changed your router and the charger is no longer on your network.

1. Hold the button for about 3 seconds: the light gives **one flash** every 2 seconds.
2. Release it. The `nova-` network appears within a few seconds and stays for 5 minutes. The home Wi-Fi may drop for a moment.
3. Join it, open `http://192.168.4.1`, then **Settings** > **Network**.

Nothing is erased, and the passwords stay the same. During these 5 minutes, anyone nearby who knows the password of this Wi-Fi can use the [open pages](#choose-which-pages-ask-for-the-password).

### Erase everything

This erases every setting, password, badge, energy total and the history, for good. The charger does not need its password for this.

1. Unplug the car.
2. Hold the button for about 12 seconds, until the light gives **two flashes** every 2 seconds, and release it. Nothing is erased yet.
3. The light gives **three flashes**. Within 10 seconds, hold the button again for 3 seconds, then release it. To cancel, do nothing.
4. Do not touch the button again until the charger has restarted.
5. Do [the first setup](#first-setup) **at once**: until then, the charger's Wi-Fi has its factory password, `openevse`, and anyone nearby can choose the installer password.
6. If the **Charging** screen then shows a pause, tap **Resume** before the first charge.

If the charger has not restarted after 2 minutes, switch it off and on at the breaker. If it then asks for the first setup, it was erased. If not, it refused: a car was plugged in, a fault was shown, an update was running, the storage was read-only, or the charger's controller did not answer. It may then be in **Off**: choose the mode again, and start over without a car. If it still refuses, only the USB method above is left.

## If something is wrong

| What you see | Likely cause | What to do |
|---|---|---|
| The `nova-` Wi-Fi network is back | The charger cannot reach the home Wi-Fi for more than a minute | Check the router. To change network, join `nova-`, open `http://192.168.4.1`, then **Settings** > **Network** |
| The charger is not on your network and `nova-` is not there | The charger is on another network, or cannot be found | Turn on its own Wi-Fi with [the button of the Wi-Fi board](#turn-on-the-chargers-own-wi-fi) |
| Only an error with `origin_rejected` | You use a name Nova does not know | Open Nova with its IP address, then add the name under **Settings** > **Network** > **Extra host names** and restart |
| **Installer settings unreadable** | Stored settings are damaged | Set the maximum current of the circuit again |

For daily problems, see the [troubleshooting guide](troubleshooting.md).

## Settings

![The Settings screen](../images/en/settings.png)

| On the Settings screen | What you find there | Asks for the password |
|---|---|---|
| **Charger status** | total energy, temperature, [charger health](troubleshooting.md#the-charger-health), network, versions, warnings | no |
| **Preferences** (on the screen itself) | **Language** and **Theme**: **Automatic**, **Light** or **Dark** | no |
| **Charge** > **Schedule** | [charge at the hours you choose](scheduled-charging.md) | no, at first |
| **Charge** > **Solar** | [charge with your solar surplus](solar-charging.md) | yes, at first |
| **Charge** > **Load shedding** | [protect your main breaker](load-shedding.md) | yes, at first |
| **Charge** > **Vehicle** | [your car's battery and range](vehicle.md) | yes, at first |
| **Connections** > **Network** | home Wi-Fi, access-point password, charger name (**Host name**), **Time server**; **Extra host names** | yes, at first; always for the extra names |
| **Connections** > **MQTT** and **Measurements** | [your home's meter](home-meter.md) | yes, at first |
| **Charger** > **Electrical installation** | [the three maximum currents, voltage level, cable detection](charger-settings.md), **Phase count**, **Voltage per phase** (230 V in Europe, 240 V in the US) | always |
| **Charger** > **Safety** | [the charger's safety checks and fault counters](charger-settings.md#safety) | always |
| **Charger** > **Energy counter** | total energy; **Import the controller total** takes over what the charger had counted before; **Reset the meter** sets it to zero, for good; [current calibration](charger-settings.md#current-calibration) | yes, at first |
| **Charger** > **Light and screen** | [brightness of the charger light](user-guide.md#the-light-on-the-charger) and its rest, [text of the screen](user-guide.md#the-chargers-screen) and [its type](charger-settings.md#screen-type) | yes, at first |
| **Charger** > **Firmware** | versions, [update](#update-the-firmware), [restart the controller](charger-settings.md#restart-the-controller), **Restart Nova**, **Factory reset**, [settings file](#save-and-restore-the-settings) (always asks for the password) | yes, at first |
| **Charger** > **Access** | installer password, [which pages ask for it](#choose-which-pages-ask-for-the-password) | always |

The voltage, the names and the time server apply after a restart: **Restart Nova** is on the same page.

**Developer** is not needed to use the charger. The password is the [installer password](#the-installer-password).
