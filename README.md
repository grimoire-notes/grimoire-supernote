# Grimoire for the Supernote Manta (private, work in progress)

The Supernote port of Grimoire, on the library model: this repo holds the Android shell, the
e-ink presenter and the Android platform code, and takes Grimoire's Rust core as a dependency.
The core is never copied in here.

Status: Phase 0 (probes on the device). Nothing here is released, and this repo stays private
and local until the owner says otherwise.

## Layout

| Path | What |
|---|---|
| `probe/` | The Phase 0 probe app: reads device facts, records what the pen delivers, and can draw test patterns and ink through the e-ink driver. Every action past reading waits for a tap. |
| `third_party/fasteink/` | The vendored MIT e-ink region-update core (plain C), unchanged. See `VENDORED.md` there. |
| `docs/` | Notes for this repo. |

## Building

Needs JDK 21, the Android SDK (platform 34, build-tools 34.0.0), NDK 27.3.13750724 and CMake 3.22.1.

```
export JAVA_HOME=/opt/homebrew/opt/openjdk@21
export ANDROID_HOME=/opt/homebrew/share/android-commandlinetools
./gradlew :probe:assembleDebug          # probe/build/outputs/apk/debug/probe-debug.apk
third_party/fasteink/scripts/test_core.sh   # the e-ink core's desktop checks, no device
```

## Rules

- Every action on the tablet goes through the owner first.
- Nothing that identifies the device (serial, pairing data) is committed.
- No pushes, no remotes and no new collaborators without the owner's explicit yes.

## Licence

GPL-3.0-or-later, as Grimoire (see `LICENSE`). `third_party/fasteink` is MIT (its own `LICENSE`).
