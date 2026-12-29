# Tasks

## 0. Evidence and review before implementation

- [ ] 0.1 Identify GPIO0 wiring, polarity, pull, boot and USB interactions for each intended board revision from board documents and available bench reports. Record supported variants and how unsupported builds leave the input unused. If evidence is missing obtain the owner's separate 5.1 report before enabling the driver.
- [ ] 0.2 [L2] Probe AP plus station transitions in a test image. Record AP startup time, station interruption, retries and memory minima. Revise D2 if the 10 s bound fails.
- [ ] 0.3 [L1] Trace the post-Off numbered read, vehicle and relay flags, reset latch and restart on the merged HTTP-input and reader changes. Record the admission point shared with restore and show which evidence survives each yield.
- [ ] 0.4 Independent architect review followed by safety review of the design and deltas. Record findings, reconcile the restore contract and close blocking issues before implementation.

## 1. Gestures and feedback

- [ ] 1.1 [L1] Implement D1 with injected levels and time. Test every threshold on both sides, bounce, gaps, startup held, stuck input, late confirmation and reordered samples. Property-test I1 on arbitrary traces.
- [ ] 1.2 [L1] Render D4 in both languages. Check all stage transitions, 16-character rows, rest, zero brightness, expired prompts, controller ownership and I5 with faults and badge events.
- [ ] 1.3 [L2] Wire board sampling and a test-only source of levels. Verify the release build excludes injection, controller-button handling is unchanged and neither a remote request nor a tap can confirm a reset.
- [ ] 1.4 Document the supported boards, gestures and visual cues in both installation guides. Verify all boundaries and translations against D1 and D4.

## 2. Temporary network access

- [ ] 2.1 [L1] Extend the Wi-Fi policy for D2. Verify I2, repeat requests, expiry with and without a station, scan and join races, failed transitions, setup restart and fallback using a virtual clock.
- [ ] 2.2 [L2] Exercise AP activation with a connected station, loss and recovery, existing page permissions and a custom password. Check no scheduled restart from the gesture alone and normal meter expiry on disconnect.
- [ ] 2.3 Explain the temporary window, possible station interruption, password and open-page exposure in both guides. Verify the documented path through setup and a successful join.

## 3. Physical reset

- [ ] 3.1 [L1] Add local admission and exclusive Off. Test I3 with both race orders against restart, upload, HTTP reset and restore, including a simulated restore owner if that change lands later. Assert no later action from a rejected gesture.
- [ ] 3.2 [L1] Add post-Off proof and erase handoff. Test stale or reordered answers, relay closed, plug-in, full queue, timeout, link loss, cancellation and retention of Off. Verify HTTP reset still needs its PIN.
- [ ] 3.3 [L1] Exercise I4 with cuts and failures at each ordered step, including token, RFID, history and restart. Check every prefix, retries, stalled warning and the restore lock if present.
- [ ] 3.4 [L2] Drive a complete physical reset and first setup. Verify former credentials and input token fail, badges, energy and history are cleared and no charge is requested before commissioning.
- [ ] 3.5 [L2] Run refusal and concurrency cases on the firmware. Include stale state, connected car, OTA, HTTP reset, restart and stuck reader. Verify no erase on refusal and no second order on acceptance.
- [ ] 3.6 Update password-loss and reset sections in both guides. Check they distinguish the HTTP and physical paths, destructive consequences, USB fallback and immediate reclaim.

## 4. Integration

- [ ] 4.1 [L1] Check formatting, clippy and tests of touched crates. Record build sizes for release ESP32 and test ESP32-S3 and verify the existing gates.
- [ ] 4.2 [L2] Verify existing setup, reset, authorization, OTA and RFID suites plus the combined restore race when available. Assign that race to the later change if restore is pending.
- [ ] 4.3 Record code review per group and safety review of reset, authorization and concurrency changes. Map I1–I5 to passing checks and close high findings.

## 5. Hardware checks by the owner only

- [ ] 5.1 [L3] On a spare board, confirm board revision and button identity, release level, pressed level and normal startup after release. Record which builds can safely enable the input.
- [ ] 5.2 [L3] With a configured test charger and no vehicle, observe the LED and LCD stages, cancel a reset and verify no settings changed. Measure AP start, password enforcement, expiry and station recovery with a phone.
- [ ] 5.3 [L3] On a disposable test configuration, confirm a full reset and reclaim. Record reader response, first setup, cleared settings, no automatic charge before commissioning and free heap with MQTT reconnected.

## Workflow follow-up

- At archive, update the README roadmap and supported boards, working recovery paths and measured size in the same commit.
