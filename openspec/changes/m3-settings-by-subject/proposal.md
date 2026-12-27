## Why

The "Installer" entry of Settings confuses: most other entries ask for the installer password too. And someone who lives alone has to type that password for settings that nobody else can reach.

## What Changes

- Settings are grouped by subject. There is no "Installer" page any more:
  - **Charge**: Schedule, Solar, Load shedding, Vehicle.
  - **Connections**: Network (Wi-Fi, access point password, host name, time server), MQTT, Measurements.
  - **Charger**: Electrical installation, Safety, Energy counter, Firmware, Access.
- The user chooses, page by page, whether the installer password is asked. By default it is asked everywhere except on Schedule.
- Three pages always ask for it: **Access**, **Electrical installation** and **Safety**.
- Nova enforces the choice, not only the web page.
- A **"Restart the controller"** button on the Firmware page.
- The size limit of the web UI goes from 118,784 to 126,976 B, for this change and the two controller changes that follow.

## Out of scope

- The settings of `m3-cable-current-detection` and `m3-controller-installer-tools`: they join these pages later. Safety is listed once it has its first setting.
- Backup and restore of the settings.
- Signed firmware images (see the open question of the design).
- MQTT and Home Assistant commands: they keep their own switch.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `api-auth`: which routes belong to which page, open pages, grants made for an open page.
- `local-api`: the choice of the open pages, the nominal voltage on its own route, the restart of the controller, two fields in `info`.
- `config`: where the choice is stored and how it fails.
- `firmware-update`: an upload on an open Firmware page.
- `rapi-link`: the restart of the controller.
- `web-ui`: the new list, the login, the Access page, the size limit.
- `http-server`: the size limit.

## Safety impact

- **Authorization.** An open page can be used by anyone on the home network. The three pages that set the electrical limits and the safety checks can never be opened, and neither can the choice itself. An open page counts only through the home network, never through Nova's own access point.
- Requests from other web sites stay refused on an open page, by the checks that exist today.
- An open Firmware page lets anyone on the network install a firmware. One made to pass for Nova could change everything: the page says so, and the design asks the owner.
- **RAPI.** One new command, `$FR`, on the installer path only: never while the relay may be closed or a vehicle charges, never with a vehicle in a fault, and never when it could hide a stuck relay.
- `safety-reviewer` pass required before implementation and before archiving.

## Impact

`api` (routes, access, `api/openapi.yaml`), `config` (one optional entry), `rapi`, `evse-core`, firmware, `web-ui`, `tools/nova-rapi-relay`, L2 tests, guides in both languages. **BREAKING** for scripts that set the nominal voltage through `installer/system`; API v1 is not published, so its version stays.
