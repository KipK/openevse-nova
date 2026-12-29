# Design

Crate touched: `api`. The firmware only calls its tables.

## Decisions

**D1. The values are those of the state document.** `rfid` writes `StateDoc::rfid` and `remote_start` writes its boolean as `ON` or `OFF`. A second rule could disagree with the web page.

**D2. One condition, `rfid` other than `off`.** Like the other options, the topics and the entities exist only while the option is on. It holds with a broken reader and with damaged badge settings, when a reader of the topics needs them most.

**D3. Two topics, not one "may start" flag.** A card also has to say why no charge can start: a badge to present, or a reader that does not answer. Whether a start is possible now also depends on the car, the gates and the limits, which have their topics.

**D4. The access settings are no "Setting" of the topic table.** No MQTT command writes them.

## Failure modes

- Reader failed: `rfid` is `reader_error` while no permission is given. Nova refuses a remote start then.
- Core 1 stopped publishing or the controller link is down: `rfid` keeps the last value, as over HTTP, and `status` is `unknown`. A card must look at `status` first.
- `unknown_badge` lasts 5 s and a topic is published at most every 5 s: MQTT may not show it. Accepted, since the wait for a badge goes on either way.
- The option is turned off: the entities are removed at the next pass, as for the other options. The topics are not retained.
- Nova or the broker restarts: the values are published again after the connection.
