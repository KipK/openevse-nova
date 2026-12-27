[Français](../fr/installation.md) · [All guides](README.md)

# Set up and maintain your charger

Start here once Nova is installed. [First setup](#first-setup) · [Updates](#update-the-firmware) · [Lost password](#you-lost-the-installer-password)

> A qualified electrician does the electrical installation. The **maximum current** set in Nova must match the circuit: too high can overheat the wiring.

## First setup

You need the charger powered on, a phone or computer, and the name and password of the home Wi-Fi.

1. In the Wi-Fi list of your phone, choose the network called `nova-` followed by six characters, for example `nova-a1b2c3`. Its password is `openevse`. This is the charger's own Wi-Fi, called the **access point**.
2. A page often opens by itself. Press **Open in browser** or **Continue here**. If nothing opens, type `http://192.168.4.1` in your browser.
3. Press **Start setup**.
4. **Create the installer password**: 6 to 32 characters, without accents. Note it down: [a lost password is hard to recover](#you-lost-the-installer-password).
5. **Access-point password**: to replace `openevse`, type your own password of at least 8 characters and press **Confirm password change**. Or press **Skip this step**.
6. **Installer maximum**: type the **Maximum current (A)** the circuit allows, for example `16`. Choose **Single-phase** or **Three-phase** under **Phase count**. Ask the electrician if you are not sure. Tick **I confirm commissioning.** and press **Save**.

   If a car is plugged in, charging can start about 60 seconds later.

7. **Connect to Wi-Fi**: press **Scan**, choose the home network, type its password and press **Connect**. To use the charger without home Wi-Fi, press **Skip this step**: you then reach it through its own Wi-Fi only.
8. Note the two addresses shown. Then press **Finish: switch off the setup network and open Nova on my network**.
9. If the page does not come back by itself, connect your phone to the home Wi-Fi and open one of the two addresses.

![The setup step where you type the maximum current and choose the number of phases](../images/en/setup.png)

## The installer password

It protects the settings. Type it and press **Unlock**. Reloading the page keeps you unlocked; a new tab asks for it again. The pages lock by themselves after 10 minutes without use, and after one hour in any case. Tap the padlock at the top of the page (**Lock**) when you have finished, especially on a shared device. After 5 wrong passwords, you must wait, longer each time.

## The Installer page

Open **Settings** > **Installer**:

- **Installer maximum**: maximum current and number of phases.
- **System settings**: the **Voltage per phase** (230 V in Europe, 240 V in the US), the charger's name (**Host name**), **Extra host names** and the **Time server**. They apply after a restart.
- **Energy meter**: **Import the controller total** takes over the total the charger had counted before. **Reset the meter** sets it to zero, for good.
- **Access point and restart**: change the access-point password, **Restart Nova**, or **Factory reset**.
- **Firmware update** and **Change password**.

## Update the firmware

The firmware is Nova itself. You need the new firmware file, ending in `.bin`, made for your charger. **Install Nova files only.** Other firmware may ignore your maximum current.

1. If the car is charging, press **Pause**.
2. Open **Settings** > **Installer**, unlock, then press **Firmware update**.
3. Choose the file under **Firmware image**, and type the installer password.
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

## Start over

If you know the password, **Factory reset** erases every setting, password and energy total. You are asked for the password and to type `factory-reset`. Then do [the first setup](#first-setup) again.

## You lost the installer password

There is no way to read it or reset it from the page. The charger's Wi-Fi module must be connected to a computer by USB, erased, and Nova installed again. All settings are lost. This is also the case if Nova says the installer credentials are unreadable.

## If something is wrong

| What you see | Likely cause | What to do |
|---|---|---|
| The `nova-` Wi-Fi network is back | The charger cannot reach the home Wi-Fi for more than a minute | Check the router. To change network, join `nova-`, open `http://192.168.4.1`, then **Settings** > **Wi-Fi** |
| Only an error with `origin_rejected` | You use a name Nova does not know | Open Nova with its IP address, then add the name in **Extra host names** and restart |
| **Installer settings unreadable** | Stored settings are damaged | Set the installer maximum again |

For daily problems, see the [troubleshooting guide](troubleshooting.md).

## Settings

![The Settings screen](../images/en/settings.png)

| On the Settings screen | What you find there | Password |
|---|---|---|
| **Charger status** | total energy, temperature, [charger health](troubleshooting.md#the-charger-health), network, versions, warnings | no |
| **Preferences** (on the screen itself) | **Language** and **Theme**: **Automatic**, **Light** or **Dark** | no |
| **Schedule** | [charge at the hours you choose](scheduled-charging.md) | no |
| **Wi-Fi** | the network in use; changing it | to change |
| **Installer** | [the charger's main settings and updates](installation.md#the-installer-page) | yes |
| **MQTT** and **Measurements** | [your home's meter](home-meter.md) | yes |
| **Load shedding** | [protect your main breaker](load-shedding.md) | yes |
| **Solar** | [charge with your solar surplus](solar-charging.md) | yes |

**Developer** is not needed to use the charger. The password is the [installer password](installation.md#the-installer-password).
