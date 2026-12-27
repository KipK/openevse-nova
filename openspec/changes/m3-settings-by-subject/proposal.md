## Why

The "Installer" entry of Settings confuses: most other entries ask for the installer password too. And someone who lives alone has to type that password for settings that nobody else can reach.

## What Changes

- Settings are grouped by subject. There is no "Installer" page any more:
  - **Charge**: Schedule, Solar, Load shedding, Vehicle.
  - **Connections**: Network (Wi-Fi, access point password, host names, time server), MQTT, Measurements.
  - **Charger**: Electrical installation, Safety, Energy counter, Firmware, Access.
- The user chooses, page by page, whether the installer password is asked. By default it is asked everywhere except on Schedule. Reading the schedule stays free, as today.
- Three pages always ask for it: **Access**, **Electrical installation** and **Safety**.
- Nova enforces the choice, not only the web page.
- **Extra host names** are on Network, but always ask for the password, also while Network is open: they say which web sites Nova trusts.
- A new address for the MQTT broker asks for the broker's password again. Today Nova sends the stored one to any new address.
- The size limit of the web UI goes from 118,784 to 126,976 B, for this change and the two controller changes that follow.

## Out of scope

- The settings of the controller: `m3-cable-current-detection` and `m3-controller-installer-tools` add them to these pages. Safety is listed once it has its first setting.
- The "Restart the controller" button of the Firmware page: `m3-controller-installer-tools` brings it.
- Backup and restore of the settings.
- MQTT and Home Assistant commands: they keep their own switch.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `api-auth`: which routes belong to which page, open pages, grants made for an open page.
- `local-api`: the choice of the open pages, the nominal voltage and the extra host names on their own routes, the broker password, two fields in `info`.
- `config`: where the choice is stored and how it fails.
- `firmware-update`: an upload on an open Firmware page.
- `web-ui`: the new list, the login, the Access page, the size limit.
- `http-server`: the size limit.

## Safety impact

- **Authorization.** An open page can be used by anyone on the home network or on the charger's own Wi-Fi, and from the Internet if the user opened that way. The pages of the electrical limits and of the safety checks can never be opened, and neither can Access, which holds the choice itself. Access warns while the charger's own Wi-Fi still has its factory password.
- Requests from other web sites stay refused on an open page, by the checks that exist today. The list of names behind these checks changes only with the password.
- An open MQTT page cannot be used to get the stored broker password. An open Network page can, by moving the charger to another network: said in its warning.
- An open Firmware page lets anyone who reaches it install any firmware, which can change everything and read every stored password. Owner decision; the page says so. The factory reset always asks for the password.
- **RAPI.** No new command. The grant of an installer command is now made for that command, and none of the commands that exist can come from an open page.
- `safety-reviewer` pass required before implementation and before archiving.

## Impact

`api` (routes, access, `api/openapi.yaml`), `config` (one optional entry), firmware, `web-ui`, L2 tests, guides in both languages. **BREAKING** for scripts that set the nominal voltage or the extra host names through `installer/system`, or move the MQTT broker without its password; API v1 is not published, so its version stays.

Built on the same branch as the two controller changes. Archived after `m3-cable-current-detection` and before `m3-controller-installer-tools`: the three modify the same requirement of `api-auth`, each from the text of the one before.
