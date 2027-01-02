[Français](../fr/switch-to-nova.md) · [All guides](README.md)

# Switch to Nova

Does your OpenEVSE charger already have a web page? You can install Nova on it from your browser. There is nothing to open or take apart, and you can [go back](#go-back-to-the-original-firmware).

**Your present settings are not carried over.** Note them down before you start.

[Will it work on my charger?](#will-it-work-on-my-charger) · [What changes](#what-changes) · [Install Nova](#install-nova) · [Go back](#go-back-to-the-original-firmware) · [By USB](#install-nova-by-usb)

## Will it work on my charger?

Open the present page of the charger, then **Settings** > **Firmware**. Look at two lines:

| Line | You need |
|---|---|
| **Device Build Environment** | `openevse_wifi_v1` or `openevse_wifi_v1_16mb` |
| **OpenEVSE firmware** | **8.2.3 or later** |

The names can differ a little from one version to another.

- **Another name on the first line?** Nova does not fit. This is the case for chargers with a large colour touch screen or a network (Ethernet) socket.
- **A smaller number on the second?** Have the controller of the charger updated first. [Here is why](installation.md#before-you-install-nova).

## What changes

You find the main things again, sometimes under another name:

| Before | In Nova |
|---|---|
| Eco mode, Solar Divert | [**Solar** mode](solar-charging.md) |
| Current Shaper | [**Load shedding**](load-shedding.md) |
| Charge Manager, timer rules | [**Scheduled** mode](scheduled-charging.md) |
| Session limit | [Limit in time, energy, battery or range](user-guide.md#stop-this-charge-after-a-time-or-an-energy) |
| RFID badges | [Badges](badges.md), to be added again |
| OpenEVSE integration of Home Assistant | [Discovery over MQTT](home-assistant.md), with a card of its own |

**Nova does not offer** OCPP, Emoncms, the direct link to a Tesla account, current sharing between several chargers, or built-in HTTPS. If you cannot do without one of them, keep the original firmware.

**Your automations have to be made again.** The former Home Assistant integration, MQTT topics and API do not work with Nova.

## Install Nova

### 1. Note your settings

Screenshots are enough:

- the maximum current, and whether the charger is single-phase or three-phase;
- the name and password of your Wi-Fi;
- the address and user name of your MQTT broker, and the topics of the meter;
- your charging hours.

The history of your charges is not carried over. Download it first if you want to keep it.

### 2. Download Nova

On the [Nova releases page](https://github.com/KipK/openevse-nova/releases), take the `.bin` file **without** `usb` in its name. The same one fits every supported charger.

### 3. Install it

1. **Unplug the car.**
2. On the present page of the charger, open **Settings** > **Firmware**.
3. Under **Firmware update**, choose the file, then press **Install firmware**.
4. Wait two minutes **without cutting the power**. The old page stops answering: this is normal.

### 4. Set up the charger

A new Wi-Fi network appears, `nova-` followed by six characters. Its password is `openevse`. Join it and follow the [first setup](installation.md#first-setup).

> **Set the right maximum current of the circuit**, the one you noted. Ask your electrician if you are not sure.

Then put back what you were using: [meter](home-meter.md), [load shedding](load-shedding.md#quick-setup), [solar](solar-charging.md#quick-setup), [schedule](scheduled-charging.md), [badges](badges.md#add-a-badge).

To keep your energy total, open **Settings** > **Energy counter** and press **Import the controller total**.

### 5. Try it

Plug in the car and start a charge. Check on the **Charge** screen that the **Allowed maximum** is the one you expect.

### No `nova-` network?

| What you see | What happened | What to do |
|---|---|---|
| The old page still answers | The file was not installed | Check the file and try again |
| An `OpenEVSE_` network is back | Nova did not start, the charger put the old firmware back | Join that network, password `openevse`, and enter your settings again. You can then retry |
| Nothing at all after 5 minutes | The charger may not have restarted | Switch off its breaker for a minute, then on again. If nothing comes back, there is still [USB](#install-nova-by-usb) |

## Go back to the original firmware

Nova's settings are lost: [save them in a file](installation.md#save-and-restore-the-settings) if you may come back.

1. Download the original firmware from [its releases page](https://github.com/OpenEVSE/openevse_esp32_firmware/releases). Take the one you had: `openevse_wifi_v1.bin`, or `openevse_wifi_v1_16mb.bin`.
2. **Unplug the car.** Nova refuses the installation while it is plugged in.
3. In Nova, open **Settings** > **Firmware** and choose this file.
4. Press **Review installation**. Nova warns you that this firmware comes from another project: confirm.
5. Wait for the `OpenEVSE_` network, password `openevse`, and set the charger up again.

The original firmware has its own protections and limits: check the maximum current before you charge.

## Install Nova by USB

Only useful for a new board, or if the charger no longer answers.

> **Danger: mains voltage.** The Wi-Fi board is inside the charger. A qualified electrician must switch off the breaker, then take the board out **before** it is connected to a computer.

You need a **3.3 V** USB-to-serial adapter and the [esptool](https://github.com/espressif/esptool) program.

**1. Find out which board you have.** It has 4 MB or 16 MB of memory:

```bash
esptool flash_id
```

Look at the line **Detected flash size**.

**2. Take the matching file** on the [Nova releases page](https://github.com/KipK/openevse-nova/releases):

| Detected flash size | File whose name ends with |
|---|---|
| **4MB** | `usb-4mb.bin` |
| **16MB** | `usb-16mb.bin` |

**3. Install it.** Replace the file name with yours:

```bash
esptool erase_flash
esptool write_flash 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

**Everything on the board is erased**, settings included. Put the board back, switch the power on, then do the [first setup](installation.md#first-setup).

**Did you put the 4 MB file on a 16 MB board?** Nova works, but keeps three added languages instead of all of them. Only a new installation by USB changes that: an update from the page never changes how the memory is divided. The 16 MB file does not fit on a 4 MB board: esptool refuses it.
