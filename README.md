# Grimoire for Supernote

[Grimoire](https://github.com/grimoire-notes/grimoire-scribe), the handwritten-notebook app for the
Kindle Scribe, running on the Supernote Manta and Nomad. The notebooks, pens, papers, Files, Share,
Live view, apps and widgets are Grimoire's own: this repo holds only the Android shell around it,
the e-ink presenter and the Supernote's platform code, and builds against Grimoire's core as a
dependency.

**Status: stable on the Supernote Manta.** The latest stable release is 2.3.1, built on Grimoire's own
2.3.1. The latest beta is 2.4.0-beta.1, built on Grimoire's own 2.4.0-beta.1. The first public
release was 2.3.0-beta.1.

**Supported devices:** the Supernote Manta, confirmed and stable. The Supernote Nomad is included
but not yet considered stable: it has not been tested on a Nomad yet, and feedback is welcome in
this repo's issues.

## Installing

1. Download `grimoire-supernote-<version>.apk` from the
   [Releases](https://github.com/grimoire-notes/grimoire-supernote/releases) page.
2. Put it on the tablet (over USB, or with the tablet's browser) and open it there to install. The
   tablet must allow installing apps from outside its store (sideloading).
3. Start Grimoire with the tablet upright. On the first start it asks for access to all files: its
   notebooks live in `Document/Grimoire` on the tablet's shared storage, where the Files app and
   USB see them.

Releases are signed with the project's release key. Its certificate's SHA-256 fingerprint is

```
BA:E7:D6:BC:DA:09:66:3B:E5:5D:0A:0F:8E:EB:F8:0E:CC:56:C4:05:8D:F7:A6:2F:40:0F:89:CC:CE:31:52:20
```

(`apksigner verify --print-certs` on the APK shows it). An update installs over the previous
release in place. A build signed with another key (one you built yourself, for example) must be
uninstalled first; your notebooks in `Document/Grimoire` are kept either way.

### Known limitations

- The tablet's own system keeps Wi-Fi, Bluetooth, sleep and installing apps: Settings shows only
  what Grimoire controls here. The Manta has no front light, so there is no light control.
- Turning the tablet redraws the screen in two steps: the tablet's own redraw (which clears what
  the old layout left on the glass), then Grimoire's clean.
- Now and then, after a wake, the tablet's side sliders take taps but not slides until you leave
  Grimoire and come back. This is the tablet's own gesture handling; it is being looked into.
- A pen with an eraser end (the Kindle Scribe's) is reported as an eraser only with the tablet's
  stylus Compatibility Mode on; Supernote's own pens need nothing.
- Small marks where the pen did not touch, mostly just after a lift, come from the tablet's pen
  reading. The tablet has its own setting for them, and it works in Grimoire too: Settings >
  Display & Input > Stylus > Calibration > Non-Contact Writing, the value "For Behavior 1 and 2".
  Raise it by 10 and write a few lines; repeat until the marks stop, and no further, as a value too
  high can drop the start of light strokes.

Problems and questions about the Supernote build go to this repo's issues; Grimoire itself is
[grimoire-notes/grimoire-scribe](https://github.com/grimoire-notes/grimoire-scribe).

## Layout

| Path | What |
|---|---|
| `app/` | The shell: a thin Kotlin app. It starts Grimoire's program, forwards pen, touch, keys and lifecycle to it, and repaints its screen when the system asks. |
| `crates/grimoire-tablet/` | Grimoire's program for the tablet: the core's main loop on the tablet's platform, as its own native executable (packaged as `libgrimoire.so`). |
| `crates/platform/` | The tablet's platform: the core's `platform::Platform` implemented with the e-ink presenter (`screen.rs`) and the shell's input stream (`pens.rs`, `wire.rs`). |
| `crates/fasteink-sys/` | The vendored e-ink core compiled and bound for Rust. |
| `crates/fetch/` | The `curl` stand-in the core runs (the tablet has no curl): the core's two argument lists only, its widget fetcher's (https only, the body on stdout; Settings > Updates' release list goes through it too) and its app requests' (http and https, the answer in a file, the status code on stdout), curl's exit codes and error line, stdin never read. Packaged as `libgrimoire_fetch.so`; the shell links `filesDir/bin/curl` to it. |
| `crates/inkchild/` | The probe's child program (pipe-fed ink, with timings). |
| `crates/noteimport/` | Supernote `.note` notebooks as Grimoire notebooks: the reader, the conversion (strokes with their pressure, the template as a paper, titles and links), the `noteimport` CLI for a computer, and the tablet's way in: a `.note` dropped into `Document/Grimoire/import` becomes a notebook at Grimoire's next start, made by the program's `--note-import` child. Its `README.md` has the format as read and what is left out. |
| `lablauncher/` | The "Grimoire Lab" icon: opens the display lab (below). Not part of the releases. |
| `probe/` | The probe app used to learn the tablet's display and input. Every action past reading waits for a tap. See `docs/PROBES.md`. |
| `third_party/fasteink/` | The vendored MIT e-ink region-update core (plain C), unchanged. See `VENDORED.md` there. |
| `core` | A submodule: Grimoire's repo, at the commit this builds against (below). |
| `docs/` | Notes for this repo. |

## The core

Grimoire's core is a dependency, never a copy: `core` is a submodule of
[grimoire-notes/grimoire-scribe](https://github.com/grimoire-notes/grimoire-scribe), at its release
tag (2.4.0-beta.1 here).

```
git clone --recurse-submodules https://github.com/grimoire-notes/grimoire-supernote.git
# or, in a clone made without: git submodule update --init
```

`crates/platform` and `crates/grimoire-tablet` depend on `core/rust` with the core's
`external-platform` feature. A change the port needs in the core is made in Grimoire's repo, by its
rules (an issue, a branch, a pull request), in words that name no platform; then the submodule
moves to the commit that has it.

Each time the submodule moves, run `cargo test -p grimoire-fetch` as well as the platform's tests.
Two of its tests read the core's source and fail if the core no longer runs `curl` with the
argument lists `crates/fetch` takes: `widgetpkg.rs`'s for widget packages, and `apphost.rs`'s
`http_args` for apps' HTTP requests (`network:http`). On the tablet a changed list would end every
widget fetch with "curl exited 2", or every app request with a "curl: (2)" error.

## How it runs

Two processes. The shell is the Android app the user starts; it has one full-screen view. The
program (`libgrimoire.so`, started from the app's library folder) is Grimoire itself: it reads
input records on its standard input, draws to the e-ink driver directly, says a few words on its
standard output (`@ready`, `@damage`, `@refresh`, `@relayer`, ...) and logs on its standard error,
into `grimoire.log`. Both map one file for the screen, so the shell can repaint Grimoire's picture
whenever the system redraws. Without the driver (an unknown firmware) the program draws into that
file only and the shell shows it.

Android draws the shell's window when it likes, and each time that frame goes onto the panel over
what the program drew: when a Bluetooth keyboard connects or goes, for one, it makes the window's
surface anew and draws it whole. It puts such a frame together from what each view recorded last and
does not ask the views. So just before every frame of the window the shell looks whether its copy of
the screen is still the newest, and takes it anew if not (`LayerFrames.kt`, `ScreenView.kt`). It goes
by a counter behind the pixels in the shared file, which moves with every write
(`crates/platform/src/screen.rs`, `Shared`). After a frame that the shell did not ask for it tells the
program (`LIFE_REDRAWN`, `wire.rs`): the panel holds the system's gray tones then, and the program
draws its picture again, once, 250 ms after the last of several such frames, and waits for the pen and
for a finger as the flash does (`crates/platform/src/redrawn.rs`). The picture after the tablet's
toolbar or side menu closes waits the same 250 ms, since Android draws the window then too. A pen near
the glass or a hand resting on it does not hold that one. The pen's tip on the glass does until its
lift, and touches do for a second at most: a finger that landed at the top or right edge less than
500 ms ago, a touch at the right edge that ended less than 500 ms ago, and any finger lifted less than
300 ms ago. Where the pen or a finger is what ended the cover, the picture goes at once. `grimoire.log`
has a line for each such frame, "shell: Android drew the window by itself", with the reason and the age
of the copy (60 a run, and 40 more for those that came while the app was away or under the system's
window).
What a window of the system's that leaves Grimoire's alone puts on the panel (a heads-up notification,
a toast) is not covered: the app hears nothing of it.

The battery, Wi-Fi and Bluetooth in Grimoire's status bar are what the tablet's system says: the
shell passes them on (the battery and `RADIOS` records, `wire.rs`), and the platform answers the
core's `sys_status`.

Settings > Updates says when a newer release of this port is out. The platform names the
repository's releases on GitHub as the core's release feed (`RELEASE_FEED`, `crates/platform`); the
core asks it through `crates/fetch` when the page opens (at most once a day, unless the owner taps
Check or Retry, and never while the system says Wi-Fi is off) and shows the newest release the
branch takes, with the first lines of its notes. Its Open is the word `@open <address>` to the
shell, which starts the system's browser on the release's page (`Links.kt`, an `ACTION_VIEW`
intent). Only pages of this repository's releases (`RELEASE_PAGES`) are ever shown or opened, by
the core, the platform and the shell each: the core keeps the feed's last answer in the data
folder, which USB and other apps can write. The shell says whether the system has a browser at the
program's start (`GRIMOIRE_LINKS`), before every resume and after an open that failed (the `LINKS`
record); without one, the card shows the page's address and its QR code instead.

Renaming or moving the repository: GitHub's API then names every release's page under the new place
(its old address still answers, by redirect, with the new pages), and a build refuses pages under no
start of its `RELEASE_PAGES`: its Settings > Updates says it couldn't check, and its log says how many
releases it passed over and names the first one's page, which shows the new place. So, before the move, publish a release whose `RELEASE_PAGES` (`crates/platform`)
and `Links.PAGES` (`Links.kt`, held equal by `the_shell_lists_the_same_release_pages`) list the new
place beside the current one; its owners then see the releases after the move. A later release can drop
the old place. Builds older than that release are updated by hand from the new release page.

"Grimoire Lab" (`LabActivity`, Grimoire's icon in negative, a task of its own) holds the display
lab, for trying the display's settings: how live ink goes (by the core's rule, the default: only
the pixels the pen changed move, toward what the panel shows, so the paper, the rulings and
earlier ink stay as they are; the dots; or the split) and the flags of the pen's requests (1, or
the notes app's 5), how ghosts are cleaned (a region update in a chosen driver mode, the
firmware's flash, or both), and a tone curve on the grays. How the pens' strokes are drawn is
Grimoire's own Ink edges setting (Settings > Pen > Ink edges: Solid, the default, or Smooth). The
tablet's launcher shows one icon per package, so the Lab's icon is a tiny app of its own
(`lablauncher/`, `io.github.ganten1998.grimoire.lab`) with no screen: it opens Grimoire's
`LabActivity` by name and is gone. The Lab's Done keeps the choice and tells the program at once;
its Restore and any reboot put the defaults back: live ink by the rule in flags 1, a region clean
in mode 3 flags 0, no tone. `crates/platform/src/lab.rs` has what each does and what the probe saw
per mode. Only driver modes 1 to 15 are sent: never 16 to 21 (they change the driver's state), nor
0, 22 and 23 (the driver refuses them).

With Ink edges at Solid, Grimoire's settle after writing asks the platform which part of the
strokes' rect the panel shows at another level than its screen holds, and refreshes only that
(`display_settle_area`). The program answers from its record of what it told the panel
(`crates/platform/src/screen.rs`), and answers the whole rect wherever that record may not hold:
after a turn, inversion, a sleep, the system's drawing, a large fast frame, a tone change or a
refused update, until a whole gray picture. `grimoire.log` counts the answers ("display: settles
so far: quiet N, part N, whole N", with the reasons and the Ink edges in force).

The Supernote Nomad's display driver scans its panel sideways: the buffer is 1872x1404 under the
upright 1404x1872 screen (`third_party/fasteink/DEVICES.md`). The platform asks the driver for its
buffer before it opens anything, places the window on it turned a quarter (`place` and
`SCAN_TURN` in `crates/platform/src/screen.rs`), and draws Grimoire's screen through that quarter
and the tablet's own turn together. The shared screen is in the buffer's pixels too, and the shell
paints its layer turned the same way (`Layer.kt`; the platform says the turn in its `ready` word).
The Nomad's digitizer reports the pen's lean in the buffer's frame while its place comes upright,
so the lean is turned by the same quarter (`pens.rs`). The Manta's buffer is its screen's, so
nothing turns there. `grimoire.log` says "the driver scans the panel sideways" when it applies.
This has not run on a Nomad yet.

## Building

Needs JDK 21, the Android SDK (platform 34, build-tools 34.0.0), NDK 27.3.13750724, CMake 3.22.1,
rustc 1.97.1 and `cargo-ndk`.

```
export JAVA_HOME=<JDK 21>
export ANDROID_HOME=<Android SDK>
tools/build-native.sh                   # the Rust programs, into the apps' jniLibs
./gradlew :app:assembleDebug            # app/build/outputs/apk/debug/app-debug.apk (Grimoire)
./gradlew :app:assembleRelease          # signed only where the Gradle property grimoireSigning names a key (app/build.gradle)
./gradlew :lablauncher:assembleDebug    # the Grimoire Lab icon
./gradlew :app:testDebugUnitTest        # the display lab's refusal lists and defaults against the platform's, the layer's turn and its frames
./gradlew :probe:assembleDebug          # the probe app
cargo test -p grimoire-platform         # the platform's host tests (the presenter, wire format, pen and touch)
cargo test -p grimoire-fetch            # the curl stand-in's host tests (both argument lists, exit codes, local http and https servers)
cargo test -p grimoire-noteimport       # the .note import's host tests (synthetic .note files, the CLI's round trip, the drop folder)
third_party/fasteink/scripts/test_core.sh   # the e-ink core's desktop checks, no device
```

## Contributing

- Nothing that identifies a device (a serial, pairing data) is committed.
- Changes the port needs in Grimoire's core go to Grimoire's repo, in generic words; this repo
  holds only what is the Supernote's.
- `crates/fetch/src/testdata` holds a throwaway certificate and key for the fetch tests' local
  TLS server; they secure nothing.

## Licence

GPL-3.0-or-later, as Grimoire (see `LICENSE`). `third_party/fasteink` is MIT (its own `LICENSE`).
