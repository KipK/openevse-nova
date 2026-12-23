# Tasks

Levels: [L1] host and local browsers, [L3] real device (owner only; agents never tick it).

## 1. Page

- [x] 1.1 `prefs.ts`, `api.ts`, `installer.svelte.ts` as in D1 to D4; lint with the one new key; contract paragraph and `web-ui/README.md`. Verify: "Token never persisted", "Reload keeps the session", "Reload after the session ended", "Storage refused", "Reload mid-setup", "Setup continued in another browser"; an erased unit drops the token; a wrong key or storage fails the lint [L1]
- [x] 1.2 In a real browser, behind a proxy login: reload, "Another tab", "Locked, then reloaded" (`e2e/https.spec.ts`) [L1]
- [x] 1.3 Size: signed difference of `tools/ui-size.sh origin/main` written here: +74 B, 98,144 B of 102,400 B [L1]
- [x] 1.4 Read-only review by `safety-reviewer` (installer access). Verify: findings fixed or answered. 2026-12-23: no high; two medium fixed with tests (Lock while a request is under way, update after the session ended), three texts corrected

## 2. Owner

- [ ] 2.1 On the test charger, by its address and through the proxy: log in as installer, reload, no password asked; Lock, reload, password asked [L3]
