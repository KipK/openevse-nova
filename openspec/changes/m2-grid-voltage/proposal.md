# Proposal: m2-grid-voltage

## Why

Nova's energy meter multiplies the controller current by the configured nominal voltage. Many meters already publish the real grid voltage, and `m2-mqtt-client` receives it, but nothing uses it. Using it makes session and total energy more accurate at once. It also creates the pure grid-measurement layer that `m2-load-shedding` extends to power and currents, starting with its lowest-risk quantity: the voltage changes only the metered energy, never the charging current. (owner) marks decisions of 2026-12-21.

## What Changes

- **Effective voltage (owner).** The last voltage reading received over MQTT replaces the configured nominal voltage. The nominal voltage applies only while no usable reading exists.
  - **No expiry (owner).** A usable reading stays in use until a newer one arrives. The upstream firmware kept the last value up to v5.x (v6.0.0 added a 120 s timeout); the voltage moves slowly and only the metered energy depends on it here.
  - **Usable** means received live and inside 80000 to 480000 mV, the range the RAPI link already allows for `$SV` (owner: the controller's bounds). A retained replay, a payload error and an out-of-range value are ignored: the previous usable reading, or the nominal voltage, stays in use.
  - Every MQTT settings change forgets the reading; the nominal voltage applies until the next live one.
- **Energy meter.** Charging power, session energy and total energy use the effective voltage. Its voltage ceiling rises from 260000 to 480000 mV.
- **Controller voltage (owner).** Nova sends the effective voltage to the controller with `$SV`, so the controller's own energy and power figures (its LCD, the `$GU` total used by the import) match Nova's. It is re-sent when it differs by at least 1 V from the last value the controller accepted, at most once every 30 s. The lost-reboot voltage check compares `$GG` with the last `$SV` the controller accepted.
- **State.** `measurements.voltage_mv` reports the effective voltage, with its source (`measured` or `nominal`) and the age of the reading. Today it echoes the controller's `$GG` voltage, which is only the nominal voltage Nova sent it.
- **Web UI.** The charge details show the voltage and whether it is measured. The nominal voltage field says it is used only when no measured voltage arrives.
- **User documentation.** One short section for non-technical users (owner).

## Out of scope

- Power, currents and load shedding (`m2-load-shedding`).
- Grid input over the HTTP API (M3).
- A freshness setting for the voltage.
- The `$GG` voltage of a controller with its own voltmeter (`OPENEVSE_2` builds, not a supported board): energy keeps the nominal voltage there, as today.
- Telling a line-to-line voltage (about 400 V) from a phase voltage: both are in range; the documentation says which one to publish.

## Safety impact

No effect on the charging current: the voltage feeds the energy meter and the controller's own figures. The `$SV` re-send touches the RAPI link: the lost-reboot voltage check must follow the value sent without false or missed detections (one command in flight; `$SV` is RAM-only on the controller, no EEPROM wear). It gets a `senior-dev` review and a `safety-reviewer` gate. The layer it creates becomes part of the shedding path in `m2-load-shedding`. It therefore already applies the binding conditions of `m2-mqtt-client` that concern it: retained readings never used, memory dropped at each settings change, readings built only by the MQTT hand-off (structural test).

## Capabilities

### New Capabilities
- `grid-measurement`: which grid readings Nova accepts and how long it keeps them; here the effective voltage only.

### Modified Capabilities
- `energy-meter`: power uses the effective voltage.
- `rapi-link`: `$SV` carries the effective voltage and is re-sent on change; the voltage check follows the last accepted `$SV`.
- `local-api`: state voltage is the effective voltage, with its source.
- `web-ui`: voltage source in the charge details and the installer system page.
