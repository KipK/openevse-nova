# nova-nvs

Host tool (Rust, `cargo run -p nova-nvs --`) that writes an `nvs` partition image holding Nova's
records, through the same `config` codec and `nvs-map` map as the firmware (change
`m1-firmware-integration`, task 2.5, design D8). For the bench, L2 tests and recovery; installing
Nova on a unit does not require it (the unit boots with the default AP password `openevse`).

The image overwrites the whole partition: it is for USB installs, recovery and test images, not
for a unit whose records you want to keep.

## Commands

```sh
nova-nvs provision --out nvs.bin (--size 0x5000 | --partition-table partitions/min_spiffs.csv) [options]
nova-nvs inspect nvs.bin          # which records are present and decode (`Mqtt: ok, 0x80`: readable, format 0x80), with mode solar or scheduled, the session limit, the schedule, the solar settings, the vehicle topics that are set and the open pages; never prints a secret nor a topic
nova-nvs inspect nvs.bin --secrets -   # stdin `ap_psk=...`: is it the stored AP password?
```

`inspect --secrets` reads only an `ap_psk` line and prints `ap_psk: matches`, `differs` or `absent`
(no readable `provisioning` record): the L2 check of a flash dump after the AP password route
(task 5.11).

Options (all optional, each adds one record):

| Option | Record |
|---|---|
| `--wifi-ssid S`, `--hostname H`, `--sntp-server S` (host name or IPv4, empty = SNTP off), `wifi_psk` in secrets | `system` (voltage 230 V, SNTP `pool.ntp.org` unless given) |
| `--fixture l2` | `system` with esp-emu's `myssid` / `mypassword` (L2 only) |
| `ap_psk` in secrets | `provisioning`: AP password, 8..=63 printable ASCII. Without it the unit uses `openevse` |
| `--installer-max-ma N` | `installer`: commissions the unit. Needs `--phases` |
| `--phases 1\|3` | the phase count of the `installer` record |
| `--shedding-power-limit-w N`, `--shedding-current-limit-ma N` (per phase), `--shedding-refresh-delay-s N`, `--shedding-fallback stop\|min`, `--shedding-rise-filter-s N` (each with the unit's own default), `--shedding-disabled` | the load shedding settings of the `installer` record (`m2-load-shedding` D8). Any of them enables shedding, unless `--shedding-disabled` is given; enabled needs a power or a current limit |
| `--solar` (the option on, nothing else changed), `--solar-reference grid\|solar_power`, `--solar-accepted-grid-power-w N`, `--solar-hold-s N`, `--solar-battery none\|battery_first\|car_first`, `--solar-disabled` | the solar settings of the `installer` record (`m2-solar-divert` D7). Any of them turns the option on, unless `--solar-disabled` is given. The refresh delay is shared with load shedding: `--shedding-refresh-delay-s`, with `--shedding-disabled` for solar alone |
| `--rfid free\|required\|remote` | the access record (the ninth key of the map, `m4-rfid` D5) with two made-up test badges (`RFID_FIXTURE_BADGES`, L2 only): access free, a badge needed, or also a remote Resume without one. A unit's own badges are added on the unit; `inspect` shows neither names nor numbers |
| `--user-off`, `--user-solar` or `--user-scheduled`, `--user-limit-ma N` | `user`: mode Off, Solar or Scheduled (else Normal) and/or permanent limit (default: the installer maximum). `--user-solar` does not turn the solar option on; `--user-scheduled` needs a schedule that is on |
| `--session-limit-s N`, `--session-limit-wh N`, `--session-limit-soc-pct N`, `--session-limit-range-km N` or `--session-limit-range-mi N`, `--session-limit-from N` (0; for the last three, 1 when a car was connected), `--session-limit-reached` | the session limit of the `user` record (`m2-session-limits` D6, `m3-vehicle-data` D5) |
| `--schedule-slot DAYS,START,END` (6 at most; days as a sum, Monday 1 to Sunday 64; local minutes of the day), `--schedule-zone NAME,OFFSET[,SUMMER,MONTH,WEEK,DAY,MINUTE,MONTH,WEEK,DAY,MINUTE]` (minutes; week 5 = last, day 1 = Monday), `--schedule-goal-wh N`, `--schedule-sun-outside`, `--schedule-disabled` | the schedule of the `user` record (`m2-schedule-boost` D8). Any of them turns it on, unless `--schedule-disabled` is given; on needs a slot and a zone |
| `--aged-for-installer-ma N` | stores the `user` record again until its next store, and that of an installer maximum of N mA, collect garbage (L2 Off-latency tests, `tests/l2/test_flash_churn.py`) |
| `--with-energy` | writes a zero `energy` record (the sixth key of the map, the worst case of a collecting store, `m2-phases-energy-meter` design A11) |
| `--aged-for-energy` | writes a zero `energy` record, then stores the `user` record again until the next energy store collects garbage (L2 `test_off_behind_a_collecting_energy_store`, `m2-phases-energy-meter` 6.5) |
| `--mqtt-host H`, `--mqtt-client-id ID`, `--mqtt-base-topic T` (all three required), `--mqtt-port N` (1883), `--mqtt-protocol 5\|3.1.1` (5), `--mqtt-user U`, `mqtt_password` in secrets (stdin only), and the measurement topics `--mqtt-grid-power-topic`, `--mqtt-grid-current-l1-topic`, `-l2-`, `-l3-`, `--mqtt-grid-voltage-topic` and, for the dynamic power limit, the home battery and the solar power for the car, `--mqtt-topic grid_power_limit=T`, `battery_power=T`, `solar_power=T` (at most 52 bytes each, empty = not subscribed), `--mqtt-use-retained` (accept retained messages as marked readings, default off), `--mqtt-home-assistant`, `--mqtt-accept-commands` (both default off) | `mqtt`: an enabled MQTT record (the seventh key of the map). The same rules as the installer route; there is no default client id, because the tool does not know the unit's MAC and two units with one client id take each other's session over |
| `--vehicle-soc-topic T`, `--vehicle-range-topic T`, `--vehicle-charge-time-left-topic T`, `--vehicle-charge-limit-topic T` (at most 52 bytes each, empty = not subscribed), `--vehicle-range-unit km\|mi` (km) | `vehicle`: the vehicle topics (the eighth key of the map, `m3-vehicle-data` D5). Not checked against the MQTT topics, which the unit does when they are set through it |
| `installer_pin` in secrets | `credentials`: PBKDF2 hash (5000 iterations, random salt) of the PIN: the unit boots claimed |
| `--open-pages A,B` (needs `installer_pin`): `schedule`, `solar`, `shedding`, `vehicle`, `network`, `mqtt`, `measurements`, `energy`, `firmware`; empty for none | the pages that do not ask for the PIN, in the `credentials` record (`m3-settings-by-subject` D5). Without it, `schedule` alone |

`--partition-table` takes the build's CSV or a binary table read from flash; the `nvs` row gives
the size and the flash offset printed in the `espflash` command.

## Secrets

Never on the command line, never printed, never generated (the AP password is always yours).
`--secrets FILE|-` reads `key=value` lines (`ap_psk`, `wifi_psk`, `installer_pin`, `mqtt_password`); `-` is stdin. `mqtt_password` is accepted from stdin only: a file would leave a broker password on disk.

```sh
read -rsp 'AP password: ' ap; printf 'ap_psk=%s\n' "$ap" | nova-nvs provision --out nvs.bin --size 0x5000 --secrets -
```

Errors name the field, never the value. A secrets file is yours to protect: do not commit one.

## Flashing

```sh
# at the nvs offset of the table (0x9000 for partitions/min_spiffs.csv)
espflash write-bin --chip esp32 0x9000 nvs.bin
# or merged into the test image (esp-emu, bench): firmware/esp32/build.sh emu esp32 --nvs nvs.bin
```

## Recipes

```sh
# L2: join esp-emu's access point (the esp32s3 `test` image, tests/l2/test_network.py)
nova-nvs provision --out l2.bin --partition-table partitions/min_spiffs.csv --fixture l2
# MQTT: a Linky behind Home Assistant (the password comes from stdin only)
read -rsp 'MQTT password: ' mp; printf 'mqtt_password=%s\n' "$mp" | nova-nvs provision --out mqtt.bin --size 0x5000 \
    --mqtt-host 192.168.1.10 --mqtt-user nova --mqtt-client-id nova-a1b2c3 --mqtt-base-topic nova/a1b2c3 \
    --mqtt-grid-power-topic nova/meter/grid_power --mqtt-grid-current-l1-topic nova/meter/grid_current_l1 --secrets -
# Mode Scheduled, every night in Paris (nights 22:00 to 06:00)
nova-nvs provision --out sched.bin --size 0x5000 --installer-max-ma 16000 --phases 1 --user-scheduled \
    --schedule-slot 127,1320,360 --schedule-zone Europe/Paris,60,120,3,5,7,120,10,5,7,180
# Task 2.4: commissioned, Off, claimed (PIN here is a bench value)
printf 'installer_pin=bench-pin-1\n' | nova-nvs provision --out cfg.bin --size 0x5000 \
    --installer-max-ma 16000 --phases 1 --user-off --secrets -
```
