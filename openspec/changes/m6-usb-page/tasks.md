# Tasks

## 1. The page (branch `m6-usb-page`)

- [x] 1.1 [L1] Flashing logic on a loader interface, tested with a board in memory (`usb-page/test`)
- [x] 1.2 [L1] Page in English and French; Chromium tests with a false board and `navigator.serial`, axe, 360 and 1280 px, light and dark
- [x] 1.3 [L1] `usb-page/site-files.sh` and its test: head and application are the USB file

## 2. The site (after the merge of `m6-tls`)

- [x] 2.1 `tools/release.sh site`: for each release, download `nova-esp32-<v>-usb-4mb.bin` and `-usb-16mb.bin` too and call
  `usb-page/site-files.sh firmware/<v> <4mb> <16mb>`; for each development image, the same with the two USB files of the
  USB artifact of its run: `development.yml` must upload both merged USB files, as the site uses those runs. A version without them: `site-files.sh firmware/<v>` (every version needs its `files.json`).
  `tools/release-test.sh`: the heads and `files.json` of the site, a USB file that does not match
- [x] 2.2 `site.yml`: `npm ci && npm run build` in `usb-page/` with a pinned Node, `dist/` copied to `install/` of the site;
  the sums in the summary include the heads
- [x] 2.3 `ci.yml` and `tools/check.sh`: a job for `usb-page/` (`npm ci`, `npm run check`, `npm test`, `npm run test:e2e`)
- [x] 2.4 Guides, English and French ("Install Nova by USB"): link to the page, for the OpenEVSE WiFi V1 board only;
  commands of esptool v5 for both ways, with the two file names: from zero
  `esptool write-flash --erase-all 0x0 <usb file of the size>`; update `esptool write-flash 0x10000 <update file>`, then
  `esptool erase-region 0xe000 0x2000`; how to read the size (`esptool flash-id`); GPIO0 and RESET; where to get
  esptool. README line
- [x] 2.5 Translations of the page: es de cs nl it pt hu zh ja ko (one file each in `usb-page/src/locales`)

## 3. Checks

- [x] 3.1 Review of the page, 2027-01-02; corrections made
- [ ] 3.2 [L3] Owner, on a dev board out of any charger, from the published page: connect, install from zero on 4 MB and on
  16 MB, update from Nova and from the original firmware, a 16 MB board running from `app1`, settings present after an
  update, a retry after Cancel and after a failed download, a cable pulled out while writing. Check the wiring and the
  power sentences of the page against the board
  - 2027-01-02, owner: new installation and update of a 16 MB and of a 4 MB board from the published page work
    (`454234f`). Left: from the original firmware, a board running from `app1`, the retries, a cable pulled out.
