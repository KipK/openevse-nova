# Tasks

Start after m3-mqtt-discovery is merged and archived. From openevse-nova run `openspec instructions apply --change evolve-nvs-config --json`. Follow AGENTS.md for reviews and checks. Each checkbox covers one independently verifiable increment. Keep the old host reader available at its pinned revision. Never deploy an intermediate firmware.

## 0. Confirm the integration baseline

- [ ] 0.1 Have safety-reviewer check D2–D4 against the merged config and firmware-update specs after architectural review. Resolve findings on Off, limits, authorization, energy and rollback. Verify strict validation and record the disposition of each finding.
- [ ] 0.2 [L1] Pin the merged revision in a separate host checkout. Run its historical fixtures, including MQTT v5 with both flags and distinct topics. Verify the source reader independently of the new workspace.
- [ ] 0.3 [L1] Capture ConfigManager size, relevant buffer sizes and a baseline release size from the merged build. Verify the page assertion in nvs-map and MQTT exact-fit and 98-byte overflow cases.

## 1. Prepare the host handover and readable schema

- [ ] 1.1 Build the offline export helper against the pinned checkout per D5. Verify all seven kinds, absent records, invalid input and redaction using synthetic images [L1].
- [ ] 1.2 Move user, installer and nested declarations into schema.rs with units, default provenance and required fields. Verify schedule, session_limit, shedding and solar tests [L1].
- [ ] 1.3 Move MQTT, system, credentials, provisioning and energy declarations into the same schema. Preserve secret redaction and validation boundaries. Verify mqtt, provisioning, energy_record and records tests [L1].

## 2. Build the bounded codec

- [ ] 2.1 Implement the 0x80 envelope and exact prefix decoding in codec.rs. Verify CRC, key mismatch, unknown major and truncation tests [L1].
- [ ] 2.2 Implement checked tail iteration, the seen set and opaque entry copying. Verify duplicate, zero ID, reordered, truncated and unknown entries with valid CRCs [L1].
- [ ] 2.3 Implement the typed extension declaration and single sizing/encoding path. Verify two test schemas differ by one declaration, defaults decode, known trailing bytes fail and ID collisions fail at compile time [L1].
- [ ] 2.4 Encode User and Installer baselines and explicit phase provenance. Verify current fixtures and all defaulted-phase cases [L1].
- [ ] 2.5 Encode the MQTT baseline and compare every topic and both flags to v5. Verify identical lengths at 559, 560, 561 and 658 bytes [L1].
- [ ] 2.6 Encode the remaining four baselines. Verify new golden fixtures, credential recovery and energy round trips [L1].
- [ ] 2.7 Derive per-kind mandatory size bounds and enforce tail budgets on read and write. Verify maximal User, Installer, Energy and credential writes with full valid tails [L1].

## 3. Carry extensions through persistence

- [ ] 3.1 Add bounded retention to ConfigManager load and erase paths. Verify no retained bytes leak through debug or survive successful reset, and a failed erase keeps the bytes [L1].
- [ ] 3.2 Thread retained bytes through staging, retries and coalescing. Verify repeated edits across simulated restart with independent older and newer readers, including Off and a failed then retried reduction of the installer maximum [L1].
- [ ] 3.3 Include retained bytes in MQTT validation for both halves and API error reporting in crates/api/tests/handlers/installer_measurements.rs. Verify a 563-byte save reports 3 excess bytes without changing runtime or flash [L1].
- [ ] 3.4 Measure manager and task memory against 0.3 and check target build headroom with the new paths linked. Verify no unbounded allocation or page geometry changes.

## 4. Switch the writer and integrate

- [ ] 4.1 Delete historical DTOs, readers, writers and version selectors from firmware and config. Route every save through one codec. Verify the firmware dependency graph excludes the export helper and no boot or confirmation writes occur [L1].
- [ ] 4.2 Reject pre-transition and mixed maps before writes or confirmation. Simplify formats.rs and manager.rs for same-major trials. Verify rejection without writes and rollback after Off, schedule, ended limit, installer reduction and refused MQTT edit [L1].
- [ ] 4.3 Use the shared codec in tools/nova-nvs and firmware adapters. Verify provisioning, inspection without values and restored current images through RamFlash [L1].
- [ ] 4.4 Extend fuzz and nvs-map interruption tests to valid-CRC malformed tails and interrupted replacements and resets. Verify no panic, stale fallback or mixed record, user Off, installer gate closed and credential recovery without claim [L1].

- [ ] 4.5 [L1] Implement the host importer and per-device manifest checks. Verify mismatched identity, stale digest, changed geometry or missing secrets block restoration.
- [ ] 4.6 [L1] Pipe synthetic exports to the importer and independently decode both images. Verify equality for every field in D5, including nonzero counters, PIN verifier, defaulted phases and MQTT options. Verify no private values appear in output.

## 5. Verify and document

- [ ] 5.1 [L2] Extend test_config_storage.py with a seeded extensible record, edit and restart. Verify unknown bytes in the captured partition and unchanged Discovery flags.
- [ ] 5.2 [L2] Exercise test_ota_rollback.py with a rejected old map and separately with two compatible images. Verify byte-identical old storage and no confirmation on rejection, then persisted Off, limits and retained fields after compatible rollback.
- [ ] 5.3 Run release esp32 and test esp32s3 size gates. Compare flash and memory with 0.3 and verify target budgets. Record results with their verification level.
- [ ] 5.4 Document the one-field example, permanent ID rules, capacity and downgrade boundary. Verify strict OpenSpec validation and relevant project checks per AGENTS.md. After group 6, sync both specs at archive and update README.md in the same commit.

## 6. Test hardware handover after host and emulation checks

Agent owns backup, conversion, reinjection into each target image and verification. The owner explicitly authorizes the agent to flash firmware and matching NVS on both verified test devices for this group only, including same-device recovery per D5. The owner supplies the L3 report. Exclude production. Never mark L3 complete on simulation alone.

- [ ] 6.1 [L3] Agent identifies the test charger, captures its fresh quiescent backup and recovery reference per D5. Verify identity, table, digest and complete readable record inventory.
- [ ] 6.2 [L3] Agent repeats independently for the test board. Verify two distinct IDs and separate private backup paths before either device changes.
- [ ] 6.3 [L3] Agent reinjects each configuration into its own new-format image. Verify both logical comparisons pass, sources remain current, and swapped manifests fail before deployment.
- [ ] 6.4 [L3] Test board first. Agent rechecks identity and partition table, follows AGENTS.md power precautions and flashes the matched firmware and NVS pair. Agent verifies readback, reboot, access, limits, networking and energy with the owner. Stop on any mismatch and use only that board's recovery pair.
- [ ] 6.5 [L3] After board acceptance, the agent repeats the identity and power checks and flashes the test charger with its own firmware and NVS pair. Verify restored settings, Off behavior, access, counters and HA options after restart. Record the owner's report without secrets.
