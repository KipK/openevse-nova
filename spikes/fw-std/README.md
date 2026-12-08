# fw-std (disposable M0 spike)

ESP-IDF v5.5.6 + esp-idf-svc 0.54.2 implementation of the D6 feature list. See `../TOOLCHAIN.md`.
Build with `./build.sh <esp32|esp32s3> <tls|notls> [--features fail-boot]`. Besides the app image `dist/fw-std-<chip>-<tls>.bin` it writes a merged full flash image `dist/fw-std-<chip>-<tls>.merged.bin` (bootloader + partition table + app) for esp-emu (L2).

- HTTP: `GET /` status page, `POST /prov` (ssid=..&psk=.. stored in NVS, reboots), `POST /ota` (body = http(s) URL), WebSocket echo `/ws`.
- MQTT (no TLS) to `NOVA_MQTT_HOST:1883` (optional `NOVA_MQTT_USER` / `NOVA_MQTT_PASS`, build time): subscribes `nova/spike/cmd/#` (`.../ota` payload = URL), echoes to `nova/spike/echo`, publishes `nova/spike/status` every 10 s.
- RAPI on UART1 115200 8N1: esp32 GPIO1 TX / GPIO3 RX (upstream openevse_wifi_v1 wiring, console remapped to GPIO16 TX); esp32s3 GPIO17 TX / GPIO18 RX. Log lines `rapi: <ms> TX|RX <escaped>` are the raw capture for golden frames.
- OTA mark-valid after 30 s if HTTP is up and Wi-Fi (STA or AP) is up. `--features fail-boot` panics before that, to test rollback.
