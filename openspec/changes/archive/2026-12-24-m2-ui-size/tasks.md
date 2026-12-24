## 1. Production build
- [x] 1.1 Pack minified CSS and deterministic short scopes. Check reproducibility and failure on missing CSS [L1].
- [x] 1.2 Share repeated styles, form elements and formatters. Check sizes and UI tests [L1].
## 2. Feedback
- [x] 2.1 Report base and current gzip sizes in CI and locally. Check positive, negative and missing baselines [L1].
- [x] 2.2 Regenerate assets and verify budget, UI checks and Chromium suite [L1].

## L1 results

At fa95c86d the six assets totalled 102,074 B. Packing the styles brought that to 98,263 B and sharing styles, form markup and formatters to 98,070 B. The local GitHub summary simulation reported a 4,004 B reduction and 4,330 B available. Both builds in separate paths matched byte for byte. Removing the expected CSS output failed the build.

Chromium passed 106 of 107 tests on the first run. The slow-load light theme test missed the initial boot animation while app.js was held and passed on its own. No hardware run.
