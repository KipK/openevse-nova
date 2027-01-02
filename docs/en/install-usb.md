[Français](../fr/install-usb.md) · [All guides](README.md)

# Install Nova by USB

For a new board, or a charger that no longer answers. If your charger shows its web page, you don't need USB: [update it from the page](user-guide.md#update-nova), or [switch from the original firmware](switch-to-nova.md#install-nova).

> **Danger: mains voltage.** The Wi-Fi board is inside the charger. A qualified electrician must switch off the breaker, then take the board out **before** it is connected to a computer.

This page is for the **OpenEVSE WiFi V1** board: no colour screen and no network socket. Nova doesn't work on the others.

## Two ways to install

| | New installation | Update |
|---|---|---|
| For | A new board, another firmware, a board that is not starting | A board that already has Nova |
| Your settings | **All erased**, Wi-Fi included | Kept |
| File to take | Ends with `usb-4mb.bin` or `usb-16mb.bin` | The one without `usb` in its name |

If you are not sure, try the update first: it erases no settings. If Nova still doesn't start, do a new installation.

## Connect the board

You need a computer and a USB-to-serial adapter. **Set the adapter to 3.3 V.** The power pin of the board also accepts 5 V, if your adapter gives only that.

1. Connect the adapter to the board: TX to RX, RX to TX, ground (GND) to ground, and the power.
2. Put the board in installation mode: **hold the `GPIO0` button**, press and release `RESET`, then release `GPIO0`.

If the computer finds no answer, do step 2 again. You may need it before each command.

## With your browser

The easiest way, with nothing to install: open the **[Nova installation page](https://kipk.github.io/openevse-nova/install/)** in Chrome, Edge or Opera on a computer. It recognises the memory of the board, takes the right files and offers both ways.

1. Tick the safety box, then press **Choose the port and connect** and pick the port of your adapter.
2. Choose **Update, keep my settings** or **New installation**.
3. Wait for **Done**, without unplugging anything: about four minutes at most.

To connect again, put the board in installation mode again first.

## With commands

### 1. Install esptool

[esptool](https://github.com/espressif/esptool) is the tool of the maker of the chip. Use version 5 or later:

- **Windows, Mac, Linux**: download it from the [esptool releases page](https://github.com/espressif/esptool/releases), unzip it and open a terminal in its folder;
- **or with Python**: `pip install esptool`.

If you downloaded it, type `.\esptool` instead of `esptool` on Windows, and `./esptool` on Mac and Linux.

### 2. Look at the board

```bash
esptool flash-id
```

Read the line **Detected flash size**: `4MB` or `16MB`. If esptool picks the wrong port, add yours: `esptool --port COM5 flash-id` on Windows, `esptool --port /dev/ttyUSB0 flash-id` on Linux.

### 3. Install

Take the file on the [Nova releases page](https://github.com/KipK/openevse-nova/releases) and replace its name below with yours.

**New installation: everything on the board is erased.**

For a 4 MB board:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

For a 16 MB board:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-16mb.bin
```

**Update: your settings are kept.** The same two commands for both boards, in this order:

```bash
esptool write-flash 0x10000 nova-esp32-v1.0.0.bin
esptool erase-region 0xe000 0x2000
```

The first one writes Nova. The second one tells the board to start this version, not the one it had before.

Check the addresses before you press Enter: a file in the wrong place stops the board from starting. You can then always do a new installation.

## Put the board back

1. Unplug the adapter.
2. With the breaker still off, the electrician puts the board back, closes the charger, then switches the power on.
3. After a new installation, do the [first setup](installation.md#first-setup). After an update, open Nova as usual.

## If something goes wrong

| What you see | What to do |
|---|---|
| `Failed to connect`, or no answer | Put the board in installation mode again. Check that TX and RX are crossed |
| The port is busy or not found | Close the other programs that use it. Try another USB cable: some only carry power |
| The cable came out while writing | Start the same installation again. Nothing is broken for good |
| The 16 MB file is refused | The board has 4 MB: take the `usb-4mb.bin` file |
| A 16 MB board keeps only three added languages | It has the 4 MB file. Only a new installation with the `usb-16mb.bin` file changes that |
