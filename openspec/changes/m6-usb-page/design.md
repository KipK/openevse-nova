# Design

## D1. Our own page on esptool-js

| Tool | Why not |
|---|---|
| spacehuhntech/espwebtool (MIT, React 17, Material UI) | The user types the addresses and picks the files |
| ESP Web Tools (ESPHome, 10.5.3) | A manifest chooses by chip family, never by flash size |

With either, the user must know whether the board has 4 MB or 16 MB, and the wrong table is a bad installation. A small
page on `esptool-js` 0.8.1 (Espressif, Apache-2.0, pinned; the engine of espwebtool too) reads both and chooses.
Svelte is used at build time: the page has seven states and changes language, which by hand is more code.

**OpenEVSE WiFi V1 only** (no colour screen, no network socket). The colour-screen board is also a classic ESP32 with
16 MB and the same table: no detection tells them apart, so the page says it and the user ticks it.

## D2. Facts

| Fact | Source |
|---|---|
| The board has no automatic reset: hold GPIO0, press and release RESET, release GPIO0 | upstream `docs/flash_migrate_worklog.md`, `openevse-wifi-modules.png` (two buttons) |
| The supply voltage of the adapter header is not confirmed: the text `connect.power` sends to the marking of the board | open, owner |
| `main('no_reset')` syncs without touching DTR and RTS, then uploads the stub | `esptool-js` 0.8.1, `esploader.js` |
| Speed stays 115200: when a change fails, the library falls back on a reset that this board does not have. Writing takes about two minutes | same |
| The secure download mode is never set for a classic ESP32 (no security info command): nothing in the page for it | same, `identifyChip` |
| The library tells the major chip revision alone; the oldest one of an image is at bytes 15-16 of its header (major * 100 + minor; Nova: 100) | `targets/esp32.js`, ESP-IDF image header |
| A connection to a stub already running is not relied on: after a cancel or a failed download the board stays connected | assumed, to see at L3 |
| `writeFlash` erases what it writes and compares the MD5 of the flash with that of the data; with `keep` it changes no byte of an image | same |
| It has no "erase region": `otadata` is erased by writing 8 KiB of `0xFF` | same |
| `main` logs the MAC address: such lines are dropped | same |
| The original firmware and Nova have the same two tables, names included | `partitions/*.csv` |
| Version and project name of an image are at offsets 48 and 80; Nova's is `nova-esp32` | a `release esp32` image |
| The flash size of a USB file is the high half of the byte at 0x1003 (2: 4 MB, 4: 16 MB) | `check-usb.sh` |
| Head (65,536 B) and application are the start of the USB file, the rest is `0xFF` | measured on a `release esp32` image (4 MB) |

## D3. The files of a version

`firmware/<name>/`: `nova-esp32.bin`, `usb-head-4mb.bin`, `usb-head-16mb.bin`, `files.json` (name to SHA-256).
`usb-page/site-files.sh` makes the last three and fails unless head and application are the USB file. The page checks
the sum of each file, then that the application is a Nova image for the classic ESP32 that fits the 4 MB slot, and
that the head holds the flash size and the table of the board, with blank settings, then that the chip is not older than
the application asks. All of it before the board is written.

## D4. Order of writing

- Install: erase all, application at 0x10000, then the head at 0. A cut leaves a board that does not start, never one
  that starts half a program.
- Update: application at 0x10000, verified, then `otadata`. Nothing else is written: `nvs` and the file partition stay.
  Offered only with one of the two tables of Nova, exactly, and a bootloader at 0x1000.

A 16 MB board with the 4 MB table may be updated (it stays as it is) or installed from zero (it gets the 16 MB table).

## D5. Failure modes

| Failure | Board | What the page says |
|---|---|---|
| Browser without Web Serial | untouched | which browsers, and the commands of the guide |
| No answer (not in installation mode, wires, port busy) | untouched | hold the button while powering, try again |
| Other chip, too old a chip, other flash size, flash not read | untouched | refused, nothing written, each with its text |
| Download fails or a file does not match | untouched, still connected | nothing written, back to the choices |
| Cut while erasing | partly erased | install from zero again |
| Cut while writing, installing | may not start | install from zero again |
| Cut while writing the application, updating | settings kept; the former program may still start | update again |
| Cut while erasing `otadata` | new program written, the former may start | update again |
| Page closed while writing | as a cut | the browser asks first |

The bootloader of the ROM cannot be erased: a board can always be written again.

## D6. Privacy and policy

Static files, no other origin (CSP `default-src 'none'`, own scripts, styles and requests only), nothing stored, no
cookie. Language and theme follow the browser. `frame-ancestors` cannot be set from a meta tag; Pages sends no header.

## D7. Tests

The logic runs on a board in memory. The adapter runs on `esptool-js` over a scripted port (connect, chip, flash size,
read, erase all) and on a mock for the options of a write. **Only L3 covers**: the sync with the ROM and the upload of
the stub, the writing with its MD5 check, the real replies of the chip, and the installation mode by the buttons.

## D8. Left out

A file from the user's computer: it needs its own checks and its own way of telling the two kinds of files apart, for a
case that the commands of the guide cover. A version withdrawn or old without heads offers the update alone.
