# Proposal

## Why

The first installation, and the repair of a board that no longer answers, go by USB. The guides give commands that most
owners cannot follow, and the two sizes of flash make it easy to write the wrong file.

## What Changes

- A page of the project site, `https://kipk.github.io/openevse-nova/install/`, installs Nova by USB from Chrome, Edge or
  Opera on a computer. It reads the flash size and the partition table, and chooses what to write.
- Two choices: install from zero, or update and keep the settings.
- The site gets, per version, the start of each USB file and the SHA-256 of every file.
- English and French; other languages come from translators.
- Nothing changes in the firmware nor in the embedded UI.

## Capabilities

### New Capabilities

- `usb-install`: installing Nova by USB from the project site.

## Impact

- New folder `usb-page/` (Svelte, TypeScript, Vite; one run-time library, `esptool-js`).
- `tools/release.sh`, `site.yml`, `ci.yml` and the guides, after the branch `m6-tls` is merged (tasks, group 2).
