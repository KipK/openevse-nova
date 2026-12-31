# Tasks

## 1. Code

- [x] 1.1 `evse-core`: D1. Check: one test per scenario, the hand-over still offered; the simulated controller now gives its vehicle flag by default, as the real one does [L1]
- [x] 1.2 `evse-core`, `firmware`: D2. Check: one test per scenario, the property of the rest [L1]
- [x] 1.3 `web-ui`: D3, guides. Check: tests of the page, layout tests of the Charge screen in a browser, pictures looked at, size difference noted here: +5 B, 15 B left (two setup texts shortened) [L1]
- [x] 1.4 `build.sh release esp32` passes its gate; the L2 tests of the areas touched pass [L2]. Result (2026-12-31): 1,421,328 B for a gate of 1,572,864 B. Nightly suite on the branch: `test_solar.py` (one wait to adapt) and `test_ui_smoke.py` (already red on `main`) corrected, then green locally with `test_shedding.py`; `test_http_inputs.py::test_scenario_needed_phase_removed_then_back` fails on `main` too; `test_ota.py` and `test_ota_open_page.py` not run (group 3/8 cut by its time limit, now 90 min)
- [x] 1.5 One code review. Check: no high finding left. Result: four findings, all fixed: a car under the boot lock was shown as gone, a resume time without a pause, L2 checks and two specs to follow

## 2. Hardware

- [ ] 2.1 Production charger, light and screen at rest, limit reached: unplug; both light up at once, then show a free charger within about 10 s; the badge follows on the page [L3, owner]
- [ ] 2.2 Same in mode Off: plugging in and unplugging wake the light and the screen [L3, owner]

  Before the change, for comparison: 2026-12-31 11:26, production charger, Nova `8ad0320`, the charge paused by the user, light and screen at rest: `vehicle_connected` went to false within 10 s of the unplug, light and screen stayed off (owner).
