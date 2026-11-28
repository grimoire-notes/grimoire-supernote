# Grimoire for the Supernote Manta (private, work in progress)

The Supernote port of Grimoire, on the library model: this repo holds the Android shell, the
e-ink presenter and the Android platform code, and takes Grimoire's Rust core as a dependency.
The core is never copied in here.

Status: it runs on the owner's Manta with his notebooks (writing, the flash that clears ghosts,
rotation, import, the Graph). Nothing here is released. The repo is private; the public Grimoire
repo does not mention it, and nothing from here goes there.

## Layout

| Path | What |
|---|---|
| `app/` | The shell: a thin Kotlin app. It starts Grimoire's program, forwards pen, touch and lifecycle to it, and repaints its screen when the system asks. |
| `crates/grimoire-tablet/` | Grimoire's program for the tablet: the core's main loop on the tablet's platform, as its own native executable (packaged as `libgrimoire.so`). |
| `crates/platform/` | The tablet's platform: the core's `platform::Platform` implemented with the e-ink presenter (`screen.rs`) and the shell's input stream (`pens.rs`, `wire.rs`). |
| `crates/fasteink-sys/` | The vendored e-ink core compiled and bound for Rust. |
| `crates/inkchild/` | The probe's child program (pipe-fed ink, with timings). |
| `crates/fetch/` | The `curl` stand-in the core runs (the tablet has no curl): the core's two argument lists only, its widget fetcher's (https only, the body on stdout) and its app requests' (http and https, the answer in a file, the status code on stdout), curl's exit codes and error line, stdin never read. Packaged as `libgrimoire_fetch.so`; the shell links `filesDir/bin/curl` to it. |
| `probe/` | The Phase 0 probe app. Every action past reading waits for a tap. See `docs/PROBES.md`. |
| `third_party/fasteink/` | The vendored MIT e-ink region-update core (plain C), unchanged. See `VENDORED.md` there. |
| `core` | A submodule: the public Grimoire repo, at the commit this builds against (below). |
| `docs/` | Notes for this repo. |

## The core

Grimoire's core is a dependency, never a copy: `core` is a submodule of the public repo
(`ganten1998/grimoire-scribe`).

```
git clone --recurse-submodules <this repo>      # or, in a clone made without: git submodule update --init
```

`crates/platform` and `crates/grimoire-tablet` depend on `core/rust` with the core's
`external-platform` feature. Everything the port needs is in the core (its pull requests 68, 69, 72
and 73, merged 2026-11-13; 284, 288, 290, 294, 296, 298, 305, 310 and 327, merged for 2.3). While 2.3 is
in beta the submodule sits on a commit of the core's `release/2.3.0`; otherwise it follows `main`.

A change the port needs in the core is made in the public repo, by its rules (an issue, a branch, a
pull request), in words that name no platform. Then the submodule moves to the commit that has it.

Each time the submodule moves, run `cargo test -p grimoire-fetch` as well as the platform's tests.
Two of its tests read the core's source and fail if the core no longer runs `curl` with the
argument lists `crates/fetch` takes: `widgetpkg.rs`'s for widget packages, and `apphost.rs`'s
`http_args` for apps' HTTP requests (`network:http`). On the tablet a changed list would end every
widget fetch with "curl exited 2", or every app request with a "curl: (2)" error.

## How it runs

Two processes. The shell is the Android app the user starts; it has one full-screen view. The
program (`libgrimoire.so`, started from the app's library folder) is Grimoire itself: it reads
input records on its standard input, draws to the e-ink driver directly, says a few words on its
standard output (`@ready`, `@damage`, `@refresh`) and logs on its standard error. Both map one file
for the screen, so the shell can repaint Grimoire's picture whenever the system redraws. Without
the driver (an unknown firmware) the program draws into that file only and the shell shows it.

"Grimoire Lab" (`LabActivity`, Grimoire's icon in negative, a task of its own) holds the display
lab: how live ink goes (by the core's rule, the default: only the pixels the pen changed move,
toward what the panel shows, so the paper, the rulings and earlier ink stay as they are and a
Solid stroke goes black as it is drawn; the dots; or the split) and the flags of the pen's
requests (1, or the notes app's 5; erasing, the lasso and the keyboard keep 1), how ghosts are
cleaned (a region update in a driver mode of the owner's, the firmware's flash, or both), and a
tone curve on the grays. How the pens' strokes are drawn is Grimoire's own Ink edges setting since
2.3 (Settings > Pen > Ink edges: Smooth, or Solid: black and hard edged); the Lab's Ink
(`crisp.rs`) and live ink Solid's own threshold, the port's tries at that in 0.31 and 0.32, were
retired in 0.33, and live ink Solid without its threshold is the rule. The tablet's launcher shows one icon
per package, so its icon is a tiny app of its own (`lablauncher/`, `io.github.ganten1998.grimoire.lab`)
with no screen: it opens Grimoire's `LabActivity` by name (exported, no intent filter) and is gone,
or says by a toast that Grimoire is not installed. The Lab's Done (or Back) keeps the choice and
tells the program at its start (`GRIMOIRE_LAB`) and at every resume (the wire's `LAB` record), so it
applies without a restart; its Restore and any reboot put the defaults back: live ink by the rule
in flags 1, a region clean in mode 3 flags 0 (no ghosts in the 0.30 Lab, as the flash leaves none),
no tone.
`crates/platform/src/lab.rs` has what each does and what probe 0.9 saw per mode. Only driver modes
1 to 15 are sent: never 16 to 21 (they change the driver's state), nor 0, 22 and 23 (the driver
refuses them); 13 and 1, and 8 with flags 9, go with a warning while the region clean is picked
(probe 0.9 saw 13 and 8 with flags 9 blacken the area, and 1 blank it). Flags are the firmware's
own only (0, 1, 5, 9, 16); live ink's are 1 or 5 only, the two the notes app's pen sends. Live ink
in gray (mode 12) is gone since 0.31: the driver refused it with ENOMEM at every pen update.

With Ink edges at Solid, Grimoire's settle after writing asks the platform which part of the
strokes' rect the panel shows at another level than its screen holds, and refreshes only that
(`display_settle_area`, 2.3). The program answers from its record of what it told the panel
(`crates/platform/src/screen.rs`), and answers the whole rect wherever that record may not hold:
after a turn, inversion, a sleep, the system's drawing, a large fast frame, a tone change or a
refused update, until a whole gray picture. `grimoire.log` counts the answers ("display: settles
so far: quiet N, part N, whole N", with the reasons and the Ink edges in force), and the "display
lab:" line names the Ink edges too.

## Building

Needs JDK 21, the Android SDK (platform 34, build-tools 34.0.0), NDK 27.3.13750724 and CMake 3.22.1.

```
export JAVA_HOME=/opt/homebrew/opt/openjdk@21
export ANDROID_HOME=/opt/homebrew/share/android-commandlinetools
tools/build-native.sh                   # the Rust programs, into the apps' jniLibs (needs rustc 1.97.1, cargo-ndk)
./gradlew :app:assembleDebug            # app/build/outputs/apk/debug/app-debug.apk (Grimoire)
./gradlew :lablauncher:assembleDebug    # lablauncher/build/outputs/apk/debug/lablauncher-debug.apk (the Grimoire Lab icon)
./gradlew :app:testDebugUnitTest        # the display lab's refusal lists and defaults against the platform's
./gradlew :probe:assembleDebug          # probe/build/outputs/apk/debug/probe-debug.apk
cargo test -p grimoire-platform         # the platform's host tests (wire format, pen and touch)
cargo test -p grimoire-fetch            # the curl stand-in's host tests (both argument lists, exit codes, local http and https servers)
third_party/fasteink/scripts/test_core.sh   # the e-ink core's desktop checks, no device
```

## Rules

- Every action on the tablet goes through the owner first.
- Nothing that identifies the device (serial, pairing data) is committed.
- The repo is private (GitHub, mirrored to Codeberg). Making it public, or adding anyone to it,
  is the owner's decision.
- Nothing about this port goes into the public Grimoire repo: no code, no file, no commit message.

## Licence

GPL-3.0-or-later, as Grimoire (see `LICENSE`). `third_party/fasteink` is MIT (its own `LICENSE`).
