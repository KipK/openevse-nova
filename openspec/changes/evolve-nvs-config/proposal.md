# Proposal

## Why

Home Assistant Discovery adds two booleans and a fifth MQTT layout. A maintainer has to follow nested DTOs, version selection and conversions to see what persists. The next optional setting should have one declaration that also tells the reader how older images handle it.

## What Changes

- Start implementation after m3-mqtt-discovery lands. Keep one readable Rust schema per record in one module, with a compact fixed part and individually tagged optional additions.
- Preserve unknown optional fields through an ordinary edit by an older reader. Keep incompatible changes behind a major format change.
- **BREAKING** Start a new storage baseline. Remove all historical payload readers, writers and migrations from firmware. The agent backs up the test charger and test board separately and restores each through host tooling. Automatic OTA rollback applies within the new baseline.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `config` — replace historical compatibility with same-major evolution, safe rejection and an offline handover.
- `firmware-update` — exclude the initial transition from OTA and protect subsequent rollbacks.

## Safety impact

An ignored setting must never relax a constraint or grant access. Keep the existing validation, failure defaults, immediate Off path, installer limits, credential recovery and energy accounting. Test rollback and power interruption with real record bytes.

## Impact

Affects `config`, consumers in `nvs-map`, `tools/nova-nvs`, firmware and tests. Retain the 560-byte envelope, seven keys, atomic storage and existing API limits. No change to partition layout, RAPI, control algorithms, UI, secret visibility or HA discovery behavior. Human readability applies to Rust source. Text storage, general downgrade support and a new export command are out of scope.
