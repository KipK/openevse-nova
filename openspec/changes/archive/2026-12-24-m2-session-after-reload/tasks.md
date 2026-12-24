# Tasks

Levels: [L1] host and local browsers, [L3] real device (owner only; agents never tick it).

## 1. Page

- [x] 1.1 `prefs.ts`, `api.ts`, `installer.svelte.ts` as in D1 to D4; lint with the one new key; contract paragraph and `web-ui/README.md`. Verify: "Token never persisted", "Reload keeps the session", "Reload after the session ended", "Storage refused", "Reload mid-setup", "Setup continued in another browser"; an erased unit drops the token; a wrong key or storage fails the lint [L1]
- [x] 1.2 In a real browser, behind a proxy login: reload, "Another tab", "Locked, then reloaded" (`e2e/https.spec.ts`) [L1]
- [x] 1.3 Size: signed difference of `tools/ui-size.sh origin/main` written here: +74 B, 98,144 B of 102,400 B [L1]
- [x] 1.4 Read-only review by `safety-reviewer` (installer access). Verify: findings fixed or answered. 2026-12-23: no high; two medium fixed with tests (Lock while a request is under way, update after the session ended), three texts corrected

- [x] 1.5 Padlock in the header (D5), both guides. Verify: "Lock from any page"; not in the first setup nor during an upload; seen at 360 px and 1280 px in both themes; +229 B with 1.6, 98,373 B of 102,400 B [L1]
- [x] 1.6 "Skip this step" on the Wi-Fi step (D6). Verify: "Wi-Fi step skipped", "Setup asked for again" [L1]
- [x] 1.7 Second review by `safety-reviewer` (1.5 and the fixes of 1.4). 2026-12-23: one medium (D6) and one low (padlock during a factory reset) fixed, one low written in D5

## 2. Owner

- [x] 2.2 The padlock, on the phone: seen from any page once logged in, locks at once [L3]. Owner, 2026-12-24, `c0a3ab6` on the test charger: works
- [x] 2.1 On the test charger, by its address and through the proxy: log in as installer, reload, no password asked; Lock, reload, password asked [L3]. Owner, 2026-12-23, b84fb00 on the test charger: works
