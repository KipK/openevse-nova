# Partition tables

Copied unchanged from upstream `openevse_esp32_firmware` (`min_spiffs.csv` for 4 MB boards,
`openevse_16mb.csv` for 16 MB boards) so users can OTA-switch between upstream and Nova
(spec §21.7, design D8 of change `m0-foundations`).

Kept only while they cost Nova nothing. Nova owns the `nvs` and `spiffs` (FS) partitions'
contents; upstream data is not preserved.

| Board | Table | App slot | FS |
|---|---|---|---|
| 4 MB  | `min_spiffs.csv`    | 2 × 0x1E0000 (1,966,080 B) | 0x20000 (128 KB) |
| 16 MB | `openevse_16mb.csv` | 2 × 0x640000 (6,553,600 B) | 0x360000 (3.4 MB) |

Check they still match upstream:
`sha256sum partitions/*.csv ../openevse_esp32_firmware/{min_spiffs,openevse_16mb}.csv`
