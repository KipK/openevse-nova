# fw-std (disposable M0 spike)

ESP-IDF v5.5.6 + esp-idf-svc 0.54.2 implementation of the D6 feature list. See `../TOOLCHAIN.md`.
Build with `./build.sh <esp32|esp32s3> <tls|notls> [--features fail-boot]`. Besides the app image `dist/fw-std-<chip>-<tls>.bin` it writes a merged full flash image `dist/fw-std-<chip>-<tls>.merged.bin` (bootloader + partition table + app) for esp-emu (L2).

- HTTP: `GET /` status page, `POST /prov` (ssid=..&psk=.. stored in NVS, reboots), `POST /update` (OTA upload, raw `application/octet-stream` body = app `.bin`; `GET /` has a file-upload form), WebSocket echo `/ws`.
- MQTT (no TLS) to `NOVA_MQTT_HOST:1883` (optional `NOVA_MQTT_USER` / `NOVA_MQTT_PASS`, build time): subscribes `nova/spike/cmd/#`, echoes to `nova/spike/echo`, publishes `nova/spike/status` every 10 s.
- RAPI on UART1 115200 8N1: esp32 GPIO1 TX / GPIO3 RX (upstream openevse_wifi_v1 wiring, console remapped to GPIO16 TX); esp32s3 GPIO17 TX / GPIO18 RX. Log lines `rapi: <ms> TX|RX <escaped>` are the raw capture for golden frames.
- OTA mark-valid after 30 s if HTTP is up and Wi-Fi (STA or AP) is up. `--features fail-boot` panics before that, to test rollback.
- OTA upload contract: `POST /update` with the raw `.bin` app image as body (`Content-Type: application/octet-stream`, `Content-Length` required; no multipart). Streamed in 2 KB chunks into the inactive slot. Only the generic ESP image header is checked (magic 0xE9, 1..16 segments), so non-Nova app images (upstream) are accepted; project/version are logged when the app descriptor is present. Replies: 200 `rebooting` (reboot after 1 s), 400 bad/truncated image, 409 upload already running, 411 no Content-Length, 413 larger than the slot. No auth (bench only; production OTA needs installer auth, M1). `curl --data-binary @dist/fw-std-esp32s3-tls.bin -H 'Content-Type: application/octet-stream' http://<ip>/update`.
