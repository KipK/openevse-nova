# Design

## Context

The mockup was built from the real UI at `9673c044`, outside the repository, and approved as version A:

- pictures of every state, light and dark: private page of the owner, <https://claude.ai/artifact/5ivP4RfPjgdvReva1XqgB5>;
- its code as a patch: `.local/docs/ui-charge-gauge-mockup.patch` (not versioned). It is a sketch to learn from: it has nested ternaries, no unit tests, and differs from D2 below.

On the mockup, `e2e/charge.spec.ts` and `e2e/solar.spec.ts` gave 69 of 70 in Chromium, with simulated data [L1]. The one failure looks for the drawing of the cable, removed on purpose. In the component tests, only `scenario_cable_limit_below_the_user_limit` expects the old colour of the allowed maximum.

Only `web-ui` is touched; no Rust crate.

## Goals / Non-Goals

**Goals:** the progress and the state read from across a room; the same rule as the Home Assistant card, so that both show the same thing; the page keeps fitting every screen of the e2e matrix.

**Non-Goals:** sharing code with the card (another repository, other icons and data); animating the fill.

## Decisions

### D1. Two pure functions in `lib/charge.ts`
`progress(state)` returns `{ percent, mark }` or null, and `scene(state, ...)` returns the name of the icon. `Charge.svelte` only draws them. The order of priorities is then tested as a table, without mounting a page. Alternative: `$derived` in the component as in the mockup; shorter by a few bytes, but each case would need a mounted screen.

### D2. No progress without a connected car
The mockup drew the use of a time or energy limit also while unplugged. It counts from plug-in, so it would be an empty gauge that looks like a problem. The gauge needs `vehicle_connected === true`.

### D3. An old battery value still fills the block
A car often sends its battery level rarely, and a retained value has no known age. Hiding the gauge each time would make it come and go during a charge. The figure in words is already marked as old, and remains the reference.

### D4. The dashed line is Nova's limit, not the car's
It shows the target of Nova's limit; an old or repeated value can go past it (`session-limits`). The car's own limit stays on the slider, where it is explained.

### D5. A new token for the empty part of the green
`--limerest`: `#ebf9cb` light, `#84a446` dark, with the pair `limeink` / `limerest` in `tokens.pairs.json`. A `color-mix` of the lime and the dark paper gave an unreadable "kW" in the dark theme. The other states keep light text on a dark ground, so their empty part is a `color-mix` of 38 % of their colour with the paper. The contrast script reads only plain colours: a browser test measures these.

### D6. Six more outline icons in `Icon.svelte`
Unplugged, pause, Boost, fault, missing data, limit reached, in the style of the others. The rest already exist. The Material icons of the card would cost about 1 KB more and mix two styles.

### D7. The icon is a decoration
`aria-hidden`, behind the text, opacity 0.2 (0.1 on the dark green and on the greyed block, where text over the icon would fall under 4.5:1), in a frame with `overflow: hidden` at the bottom right. The symbol and the words stay: colour and picture are never alone.

### D8. The accent tone of the allowed maximum goes away
`allowedMaxTone` loses `accent`. Two green blocks side by side would hide which one is the gauge.

### D9. The words of the tile decide what is drawn
With a range limit whose range is lost, the tile shows "–" of the target and not the battery: the block stays plain rather than draw a figure that is nowhere in words.

### D10. No icon of a stop while power flows
Mode Off, a reached limit or a slot that ends close the gates before the relay opens. Until then the heading says "Charging", and so does the icon. An unplugged car is neutral even with a warning, as in the approved mockup: the banner carries the warning.

### D11. A notice does not colour the state (owner, 2026-12-26)
A warning such as the default password of the access point can last for weeks, and would hide the green of every charge. The block takes the warning colour only for what limits or blocks the charge. The banner still counts every notice, in its own colour.

## Failure modes

| Case | Behaviour |
|---|---|
| Browser lost Nova, controller lost, Nova stalled or connecting | no progress; icon of missing data; colours of today |
| Battery value missing with a limit on it | plain colour; the target stays in words |
| Old battery value | gauge kept, words marked as old (D3) |
| Value above the target, or a target of 0 | percent held between 0 and 100; a target of 0 gives no gauge |
| Nova restarts | the next state redraws everything; nothing is stored |

## Risks / Trade-offs

- [The page grows on a small phone] → version A is shorter during a charge; the e2e matrix checks every state.
- [The dashed line at 100 % goes 2 px past the block] → seen on the mockup; `box-sizing: border-box`, and a scenario.
- [The icon goes past a very short block] → seen on the mockup in "connecting"; clipped in its frame, and a scenario.
- [Size] → about +400 B expected; a larger difference is looked into before the review.
- [Firefox and WebKit were not run on the mockup] → task 3.1.
