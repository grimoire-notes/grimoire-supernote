# fasteink (vendored)

The plain C core of fasteink: direct region updates on the tablet's e-ink driver.

- Upstream: https://github.com/mpdairy/fasteink
- Commit: 7daef8f78fc907bc9058fa9a1d585a7cd563e549 (2026-10-15)
- Licence: MIT, see LICENSE in this folder.
- Taken: `core/` (include, src, tests), `docs/DEVICES.md` as DEVICES.md, `scripts/test_core.sh`.
- Not taken: the Android library (`android/`, Java API and JNI shim). This repo calls the C core from its own code.
- Local changes: none. Keep it that way where possible; record any change here with its reason.

Run the core's desktop checks (a fake driver, no device): `third_party/fasteink/scripts/test_core.sh`.
