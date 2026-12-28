# Design

## Context

The following findings come from source inspection. L1 means host, L2 emulated and L3 hardware. Levels below identify planned verification. No build, test or device measurement was performed for this proposal.

| Constraint | Evidence | Check |
|---|---|---|
| One cumulative snapshot can replace a session and close another. Only the last plug boundary survives. | `crates/evse-core/src/charger/energy.rs:17–39,129–157,185–212`, `src/energy.rs:140–211,305–353` in the same crate | L1 |
| A Boolean records a close. Dirty meter saves use 300 s and 60 s timers. Staging and completion are separate. | `crates/config/src/manager.rs:695–755,1347–1360,1890–1940`, `crates/config/tests/energy_jobs.rs:719–725`, `openspec/specs/energy-meter/spec.md` | L1, L2 |
| Energy has a fixed part and optional entries, 128 B maximum. The map budgets one page for all maximum records. | `crates/config/src/{codec.rs:3–29,schema.rs:27–48,277–289}`, `crates/nvs-map/src/map.rs:213–238` | L1 |
| The clock starts unset. The charger can obtain UTC at an observation. | `openspec/specs/wall-clock/spec.md:9–16`, `crates/evse-core/src/charger/user.rs:125–136` | L1 |
| Both tables have five NVS sectors. The data partition starts at different offsets. Test churn uses its last sector. | `partitions/{min_spiffs,openevse_16mb}.csv:2–7`, `crates/nvs-map/src/partition.rs:174–222`, `firmware/esp32/src/hooks.rs:965–1002` | L1, L2 |
| The config task owns flash. Reads also hold control. The erase estimate is about 47–50 ms, without a worst-case guarantee. | `firmware/esp32/src/{config_task.rs:295–407,flash.rs:1–31,68–82,172–204,storage.rs:281–291}` | L2, L3 |
| Request targets fit 64 B. The last documented worst state used 3328 of 3344 B. History already has a tab. | `crates/api/src/{guard.rs:9–15,route.rs:1–21,54–62,render.rs:33–46}`, `web-ui/src/App.svelte:35,187–225`, `web-ui/README.md:30–43` | L1 |
| Exact flash endurance, safe call intervals, new NVS wear, RAM and remaining compressed UI bytes are unverified. | Initial probes in tasks 0 and 5, then size gates. The 3000 B UI margin is a planning estimate. | L1–L3 |

## Goals / Non-Goals

One estimated summary per useful observed charge. Keep `evse-core` (meter observations), `config` (checkpoint and list), `nvs-map` (range, slot codec and recovery) and `api` (wire contract) `no_std` and independent of ESP-IDF. Only `firmware/esp32` schedules flash and wires the handlers. No second meter, time series, extra poll, user accounts or new settings.

## Decisions

### D1. Capture the meter edge (L1, L2)

In `evse-core` return fixed close values from the same observation that closes the meter, before any replacement. Keep save_now unchanged. Include the implicit close on a changed plug_ins counter. For a single new plug, assign the plausible pre-boundary portion of the window to the old row using at_plug_in and the remainder to the new meter as today. Allow both an old and a new close in one observation. On multiple unseen plugs or implausible boundaries keep only attributable values, flag incomplete and never double count. Never derive rows from save callbacks or sampled open flags. They collapse transitions. Stale, unsynced or boot-locked observations supply no new edge. A single absent reading does nothing.

Use integer `session_mwh / 1000` rounded down and `session_time_s` (charging only, with the existing 3000 ms cap per fresh interval and no link-loss gap). Drop values below 100 Wh to filter brief pilot faults, accepting the loss of small top-ups. A 1 Wh threshold would admit seconds of charging. At 3.68 kW, 100 Wh takes about 98 s. Two short qualifying charges still count separately. A debounce beyond the meter's two readings would merge real charges. Plugged time would include scheduled waits and need another clock across outages.

Take UTC at the observed plug edge from the existing wall clock. Carry it with that boundary to the network side so a late snapshot cannot adopt a later sync. Unknown at that instant, already present on first observation without a saved start, or outside the stored range means null permanently. Reject backdating from charge seconds, which omit pauses. Close order survives clock steps.

Restore the saved open meter and its date. If still connected, continue even if an unseen swap was possible. Two fresh synced absences close the saved amounts. A cut before a checkpoint can lose the unsaved tail or the entire new start. A closed meter alone creates no row. Import changes no row. Reset keeps completed rows and the open date. If a close races a staged reset, hold that close in order with the pre-reset and post-cut values until the job resolves. On success use only the post-cut portion, on failure the full amount. Test eligibility afterwards. Match the staging session so a new plug keeps its own figures. Splitting on reset would invent a departure.

### D2. Two raw sectors and one checkpoint (L1, L2)

Use the first two 4096 B sectors of the actual data/spiffs partition, located from the boot table. The ranges are [0x3D0000, 0x3D2000) and [0xC90000, 0xC92000) on the two CSVs. Require a unique supported unencrypted range, alignment, checked ends within detected flash, no overlap with any other entry, table, boot area or churn sector. Refuse ambiguous layouts. No mount, table change or full-partition format. The 4 MB board keeps 120 KiB outside history. Allowing 8 KiB for the two proposed TLS banks (`plans/2026-12-27-tls-github-ota.md:40`) and 4 KiB for test churn leaves 108 KiB for languages and other data. A filesystem adds allocation and recovery work. An NVS list exceeds even the 560 B general record limit and would compete with Off during collection.

**Checkpoint before append.** Use optional Energy entry 1, fixed 16 B payload plus 3 B entry framing. It carries a random nonzero 64-bit history generation assigned outside control, a 32-bit highest qualifying close number (initially 0) and a 32-bit open start in Unix s (0 unknown or closed). Reuse it across saves, import and meter reset. Omit the default before any history or known open date. Use a fixed byte array so integer encoding cannot enlarge the payload. The existing worst-case fixed record plus envelope is at most 33 B by field widths, hence at most 52 B with metadata. Preserve the existing version, validation and CRC rules. A metadata encoding failure must fall back to saving the meter alone and degrading history.

Number qualifying closes in RAM, even when the next plug arrives before storage wakes. Snapshot the high number with the **exact** meter record at staging. Release only that prefix to the journal after successful completion. Never infer it from the newer running meter at completion. A failed, skipped or unchanged save leaves rows pending for the next existing save. No metadata-only save, change to meter dirty checks or new restart flush. A power cut before the next permitted checkpoint can erase the sole evidence of a pending close. Show it as pending while running. After reboot, only gaps evidenced by durable numbers are detectable. A row is durable only after its slot validates. This ordering avoids the replay of a durable close against a still-open saved meter. An append directly on unplug would need another persistent identity and reconciliation across reboots.

**Slot layout.** Use 128 independent 32 B little-endian slots per sector without a mutable head. The first 28 B hold magic and version (4 B), generation (8 B), close number, UTC start, charge seconds and Wh (4 B each). A final 4 B CRC-32 over the first 28 B commits the slot. Map an all-ones checksum to zero so erased never means committed. Write the body once, then the check word separately after successful programming, then verify. No rewrite of nonblank bytes. This costs two short programs but a torn body has no commit. Check ranges and version as well as CRC. Use null beyond the timestamp range and flag incomplete instead of wrapping an unrepresentable count, Wh or sequence. Even 4 billion Wh greatly exceeds normal sessions.

Scan both sectors in fixed slices. Freeze the boot generation and close number separately from running saves. Compare every stored number against that original checkpoint. Keep new rows provisional in observation order. Ordinary meter saves can cover those closes during the scan. Use the covered count only to authorize later appends, never to accept pre-existing slots. Assign no permanent slot until scan completion. The specified recovery of an older meter latches storage read-only (`energy-meter`, “The total energy never decreases”). In that case neither advance the durable checkpoint nor write the journal.

If no generation exists, start fresh without adopting journal contents. Before first use check for a generation collision and refuse reuse. Match the durable generation and numbers 1 through its boot checkpoint.

Deduplicate by generation and number, reject conflicting copies and retain the newest 50 in descending number order. A bad slot costs only its row. Treat a recognizable torn or corrupt slot as consumed and continue checking its neighbors. Mark missing numbers in the expected recent window incomplete, including a cut after checkpoint but before commit. No substitutes synthesized from current totals.

If the boot checkpoint predates a journal number in the same generation, quarantine the ambiguous rows, keep new rows volatile and issue no further numbers or appends for that generation. Report incomplete. Never advance the checkpoint to make suspect rows appear valid. On ambiguous completion rescan before reuse. Skip dirty slots. Suspend after I/O failure until reboot. Ignore unrelated generations. Unknown formats or unrecognized data disable writes and signal incomplete, without automatic formatting.

Fill one sector before switching. Reclaim only a sector outside the retained committed window, when a pending eligible row needs space. After damage, if neither sector is safe, defer and report incomplete. A cut during erase leaves the survivor intact. A partially erased target with uncertain ownership stays unused. No background scrubbing. Compared with alternating full-list copies this avoids an erase per close.

**Wear estimate.** At four charges/day, eight slot programs/day and about 4/128 sector erases/day give about 115 erases per sector over 20 years (4 × 365.25 × 20 / 256, rounded up). At ten/day the estimate is 286.

Pace attempts at least 60 s apart, independently of meter saves, with no catch-up burst. Bound sustained abuse to 32 attempts per rolling 24 h of uptime using a RAM queue of monotonic times. Excess stays pending within the 50-row window. At the cap this projects about 914 erases/sector over 20 years, excluding reboot resets of the limiter, failures and foreign writes. No wear-counter writes. Compare to the fitted part before release. NVS still pays extra bytes on existing saves. Re-measure collection using the plan's typical 37 saves/day and mixed traffic (`plans/2026-12-08-plan-openevse-nova.md:140–145`). Do not reuse the smaller record's historical wear ratio.

### D3. Isolation and resources (L1–L3)

One fixed RAM ring covers both display and pending writes. Drain oldest pending first. Budget 50 × 20 B for four u32 fields and status including padding, 256 B for rate limiting, 32 B slot scratch and 760 B for indices, generation, arrival and reset state, for a 2048 B target. Reuse slot scratch for the scan and existing HTTP response space. Budget a separate bounded five-row copy of at most 100 B per concurrent request. Measure static task growth, stack and heap including concurrency. On pressure, sacrifice history. Evicting an unwritten row, losing transitions, corruption or failed persistence makes `incomplete` true for the boot. A gap still detectable on the next boot sets it again.

Use the existing storage owner and paced `ParkedFlash` path. No second handle, control lock during I/O or wait on a network reader. Never make control startup depend on a scan. Recover in bounded slices under the same admission rule and mark the result incomplete until ready. A reboot while plugged can delay recovery until unplug. Show the incomplete state and provisional live rows in the meantime, then merge by close order once and bump the revision. A client can still read new sessions while recovery is deferred. HTTP never reads flash.

Admit runtime I/O only after image confirmation, with a fresh synced disconnected idle controller, no pending command, setting, meter job, reset, restart or OTA. Recheck **after** spacing and the turn wait, immediately before *each* call. Demand an actual completed turn, even where ordinary flash pacing can time out and proceed. At most one read, program or sector erase, then yield and reconsider all higher priorities. Respect the shared 20 ms write/erase spacing. No history latch may trip config read-only, alter validity or request a pause to make time.

**Release condition.** Idle checks alone cannot exclude an arrival during a non-preemptible hold. Probe targets are ≤5 ms for a short read or program and ≤50 ms for an erase. These are investigation thresholds, never extra latency allowances. Establish a worst-case safe interval against the control schedule including new requests on both layouts. Measurements alone cannot prove zero delay. Without proof, do not start that call. Keep rows volatile, signal the limitation and block acceptance of durable history. Shared runtime flash cannot guarantee zero processor stall for an arbitrary arrival during a call. An asynchronous worker alone would still park control. Include the larger NVS record in the proof. More frequent collections or extra flash calls can cost control time even with the journal idle. Without evidence for the entire persistence path, disable the optional checkpoint on new histories as well as journal I/O. Preserve already stored metadata on compatible images. No relaxation is assumed. The existing Off bounds still apply, including storage within 1000 ms, or 5000 ms only under the current low-heap exception (`config`, lines 9–71).

### D4. Read and erase policy (L1, L2)

Use the existing open local route policy for `GET /api/v1/history`, with normal Host and Origin checks and `Cache-Control: no-store`. This lets drivers read History without an installer password. Installer-only reading would conceal occupancy patterns on shared LANs but would also lock out those drivers. No session identifier or per-vehicle data leaves the unit.

Return five newest-first rows per request from RAM. Use `?offset=5&revision=<token>` for the next page. The response has `revision`, `total` (0–50), `pending` (the newest still volatile prefix, included in total), `incomplete` and `items`. The token is 16 lowercase hex digits of boot randomness and 8 of a change counter, renewed before reuse. The longest normal request target is 59 B. The current ordinary HTTP dispatch passes an empty query (`firmware/esp32/src/http.rs:616–628`). Pass the raw bounded query for this route, preserving other route behavior and guard precedence. Copy the page, revision and counts under one short guard, encode outside into ≤1024 B. A stale token gets 409 `history_changed`. Only `history_rev` goes in state and the existing WebSocket change comparison. Re-budget state and WebSocket buffers because even this field exceeds the last documented 16 B margin. Reject polling, a second socket and a full-list JSON allocation.

A future graph can walk at most ten pages at one revision and plot integer `energy_wh` or `charge_time_s` per session. Use `started_at_s` for calendar grouping by plug-in day. Equal timestamps remain separate. Undated rows have no time-axis position. Keep the date even across a meter reset, so that row measures only the post-reset portion. No daily aggregate, graph-specific samples or claim of exact energy per calendar day across midnight.

Only confirmed installer factory reset clears history. Freeze capture and discard pending work when reset starts. At the existing Energy erase after durable Off, invalidate the generation before installer and credential removal. Empty the RAM list, change the revision, cancel unsent responses and fence late scan and write completions on the old generation. Data already sent cannot be recalled. Never adopt a generation from journal bytes. A new meter gets a fresh generation distinct from the old ones. Failure to obtain a new generation leaves history volatile. An unreadable or absent meter exposes no old rows. This logical clear leaves raw bytes until normal reuse. Physical erasure could stall the reset on a bad sector. A separate clear action would add another destructive operation and access policy.

### D5. Existing History tab (L1)

Replace the `#history` placeholder in `App.svelte`. A new settings page would bury the list. Fetch only while visible, on entry, reconnect, revision change or navigation. Coalesce changes, discard stale replies and return to page one after a conflict. Reuse `formatDuration` (m:ss below one hour and h:mm:ss thereafter, no day wrap), `formatNumber` for kWh up to three decimals, locale keys and shared buttons. Show a short date and time in the browser zone, identified as phone or computer time in the guides. The charger may have no configured zone. Stack the date above time and energy at 320 CSS px. Keep Charge unchanged. Target less than 3000 B added gzip and meet the absolute 131072 B gate. No new dependency, font, picture or chart.

| EN | FR |
|---|---|
| History | Historique |
| Plugged in | Branchement |
| Charging time | Temps de charge |
| Energy | Énergie |
| Unknown date | Date inconnue |
| No charges yet | Aucune charge |
| Saving pending | En attente d’enregistrement |
| Incomplete history | Historique incomplet |
| History unavailable | Historique indisponible |
| Newer / Older | Plus récentes / Plus anciennes |

## Risks / Trade-offs

The table applies to L1 fault injection and L2 integration. Hardware timing needs L3. History never feeds a control decision.

| Step | Error | Power cut | Restart request | Concurrent work | Client gone | Stale or reordered input |
|---|---|---|---|---|---|---|
| Capture and checkpoint | Keep pending, meter wins | Last saved meter only | Existing flush rules | Stage binds exact prefix | Independent of UI | Ignore stale counters, flag lost boundaries |
| Program and verify | Suspend, signal gap | Accept only valid commit | No drain | Finish admitted call only, recheck | No dependence | Match generation and number |
| Reclaim | Stop on uncertainty | Other sector intact | No forced erase | Recheck before erase | No dependence | Refuse unsafe target |
| Factory reset | Existing config retry only | Old generation before Energy erase, inaccessible after | Existing reset order | Freeze, suppress late completion | Existing confirmed reset proceeds | Reject old generation |
| Page read | Report unavailable | Discard partial response | Fetch fresh state | Snapshot once, unlock | Release buffers on timeout | Discard stale revision |

## Migration Plan

First upgrade starts empty, with no backfill or write just for boot. Read only the current compatible format. Preserve the region across Nova OTA. A rollback reader ignores the optional entry and may drop it when rewriting Energy (`config`, “An older image drops the options it does not know”). Returning after that rewrite starts a new history for privacy. A downgrade that leaves the entry intact preserves committed rows. Switching to foreign firmware can overwrite the partition. Document these limits alongside the loss window before checkpoint and commit.
