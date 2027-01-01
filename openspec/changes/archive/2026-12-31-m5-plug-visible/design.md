# Design

## Facts

- A sleeping controller (0xFE) reports the vehicle by the flag 0x0100 but keeps its state: after an unplug Nova published `paused` until the resume dwell and the minimum off time ended. Measured on the owner's charger: 40 s.
- `Charger::own_pause_to_hand_over` recognised Nova's pause by the published status.

## D1. The published status is separate from the internal one

`run_status` keeps the mapping of the controller state. `status`, published, turns a pause into `disconnected` when the vehicle is known to be absent, no gate is closed, the boot lock is released (a locked controller does not read its pilot), and the cause is the dwell, the minimum off time or the resume. The resume time is not given with it: a free charger is not paused. Hand-over rules use `run_status`.

An unknown presence changes nothing. The rule sits in the status, not in the light: every reader agrees, and no reader repeats it.

Rejected: green for any pause without a vehicle. The light would be green during an update, or with a heartbeat that does not work.

## D2. A move of the plug wakes the light

`StatusLed` keeps the last known presence. A known presence that differs restarts the delay before rest. An unknown or old one in between does not, so a link cut at night wakes nothing. The backlight already follows the light.

## D3. The badge

Shown with a live state and a known presence, unless the title is "Vehicle connected" or "No vehicle connected". The line of the details goes away: 20 B were left under the size limit of the page.

## Failure modes

| Case | Result |
|---|---|
| Presence unknown (link cut, boot lock) | status, light and badge as before, no badge |
| Vehicle plugged in again before the controller wakes | paused again, light woken |
| Nova restarts between the unplug and the wake | the pause is handed over, as before |
| `$FE` without effect | user pause, shown as such |
