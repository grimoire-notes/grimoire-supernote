# Phase 0: the probe app and what it found

The probe (`probe/`) is a one-screen Android app that answers the questions the port could not
answer from documentation. It was run on the owner's Manta on 2026-11-11, firmware build
`Chauvet.E103.2610191001.2559_release` (Android 11). The full record, with the owner's own
observations, is in the handoff log; this page is the short form for whoever works in this repo.

Nothing that identifies a device (serial, pairing data) belongs in this repo or in a probe log.

## Running it

```
export JAVA_HOME=/opt/homebrew/opt/openjdk@21
export ANDROID_HOME=/opt/homebrew/share/android-commandlinetools
tools/build-native.sh                      # the Rust child program, into probe/src/main/jniLibs
./gradlew :probe:assembleDebug
adb install -r probe/build/outputs/apk/debug/probe-debug.apk
adb shell am start -n io.github.ganten1998.grimoire.probe/.ProbeActivity
adb shell run-as io.github.ganten1998.grimoire.probe cat files/probe-log.txt   # its log
```

Starting the app only reads (build facts, the screen, the input devices) and writes its own log
in its private folder. Everything else waits for a tap.

## The buttons

| Button | What it does |
|---|---|
| Nodes + display info | Opens `/dev/ebc` and asks the driver for its layout; tries to open the raw input nodes. Reads only. |
| Input devices | Lists Android's input devices and their axes. |
| Samples | Per-sample dump into the log file, on or off. |
| Unbuffered | `requestUnbufferedDispatch` at pen-down, on or off. |
| Ink | off, android (plain Android drawing), fast (the driver, drawn inside the app), child (the driver, drawn by a separate Rust program fed over a pipe). |
| Settle | A forced gray update over the stroke's box at pen-up, on or off (fast ink). |
| Keep warm | A tiny unchanged update every 150 ms while the pen hovers, on or off. |
| Clear pad | White everywhere, through each open driver session and then through Android. |
| Gray ramp: driver / Android | The 16 gray levels through a gray region update, or through ordinary drawing. |
| Binary patch / erase | Black, a checker and stripes through the fast binary mode, and white over them the same way. |
| Android layer | Makes the Android layer draw plain white instead of the pad: what stays on the panel is the driver's. |
| Full frame | Calls the firmware's `EinkManager.sendOneFullFrame()` and redraws the pad's layer once, so the firmware has a frame to send. |
| Driver matrix | Ten squares, each two forced updates of the same pixels (fast then gray, gray then fast, fast then fast, 1.5 s apart or at once). For one photo before "Full frame" and one after. |
| Refresh: picture / A: no data / B: with data | A ramp, text and four squares through the driver only, over an Android layer that is plain white. A and B then call the firmware's `EinkManager.screenRefresh(false, 1)` or `(true, 1)` 3 s later (build 0.6). |
| Refresh A, timed | The same picture and call A, then a square a second through the driver for ten seconds, four quiet seconds, a bar, and one Android frame: when the flash comes, and whether it needs that frame (build 0.7). |
| Driver flash: mode 2 | The same picture, then its top 800 rows again as one region update in driver mode 2, sent by the probe's own native code (the vendored core sends 7 and 9 only). A second ramp below a line must not change (build 0.7). |
| Close sessions | Closes the driver sessions. |
| Lifecycle mark | Writes a mark line: the signal that a probe run is finished. |
| All-files access | Opens the Settings page for the permission. |
| Storage: write / delete | One small file in `Document/GrimoireProbe` (temp file, fsync, rename), and its removal. |
| Process probe | Starts a native program from the library folder and forks a child; each queries the display node. Reads only. |

## What it found

Access
- adb needs only the Sideloading switch; the device never asks to authorize a computer.
- An ordinary app opens `/dev/ebc`. The driver answers 1920x2560, stride 1920, plane 4,915,200
  bytes: the layout the vendored core knows. Fast binary uses plane 0 on this firmware.
- The raw input nodes are closed to apps (SELinux). Input comes from Android's MotionEvents.
- A separate native program started from the library folder, and a child forked without exec,
  both keep the app's access to `/dev/ebc`.

Pen
- Android delivers every digitizer sample (about 482 Hz), batched with history, in contact and in
  hover, with nanosecond stamps through the hidden `getEventTimeNano` /
  `getHistoricalEventTimeNano`.
- Pressure 0..1 (raw 0..4095), sub-pixel positions, tilt in degrees (X lean in
  `AXIS_ORIENTATION`, Y lean in `AXIS_TILT`). No hover height.
- A side button (Kindle Scribe Premium Pen) is `BUTTON_STYLUS_PRIMARY` in `buttonState`.
- That pen's eraser end sends no eraser signal in the default stylus setting: it is a plain tip.
- Fingers: about 70 Hz, 10 slots. The system cancels finger contacts while the pen is near.
- The side strip reaches the app as key events (vendor codes 309 and 310, and `KEYCODE_F23`).

Display
- Gray region updates (driver mode 7) and fast binary ones (mode 9) are accepted and look right.
  The 16-level ramp matches the same ramp drawn by Android.
- Fast ink (mode 9 while the pen moves, a forced mode 7 settle at pen-up) feels like the Manta's
  own Notes app. An update costs 0.15 to 0.5 ms on the caller's thread.
- From the kernel's stamp on a pen sample to the driver accepting the update that shows it: about
  1.2 ms in the app's process, about 1.3 to 1.4 ms through a separate process over a pipe.
- Fast binary pixels survive an Android redraw; gray pixels are replaced by it. Faint ghosts stay
  after fast ink until a refresh. The pen-up settle does not flash.
- The second update of a stroke blocks for 41 to 59 ms when the stroke follows an earlier stroke's
  settle by 0.3 s or more. Under study (settle timing).
- `EinkManager.sendOneFullFrame()` is callable by plain reflection. It only marks the next Android
  frame to go out whole.
- Driver matrix (build 0.5): a forced gray update removes what fast binary drew and the reverse,
  1.5 s apart and back to back. No pixels persist between the two direct modes.
- After `sendOneFullFrame()` and a layer redraw, the grays came out in other tones: mid gray dark,
  the ramp's lower five steps black. The firmware's frame and the driver's gray update do not
  agree on a gray picture.
- The vendored core skips an update equal to what the same session last sent. Two sessions that
  draw the same pixels must force every update, or one leaves the other's picture on the panel.
- Driver mode 7 never flashes: it moves the pixels that changed and no others. Faint ghosts of
  earlier screens stay on the panel (the owner's photos of build 0.10, and the pad's background
  in the picture test).
- `EinkManager.screenRefresh(false, 1)` ("no data") flashes and the driver's picture is on the
  panel after it, in the driver's tones. It comes by itself, within a second of the call, with
  no Android frame (build 0.7, the timed test). `(true, 1)` ("with data") flashes and puts the
  Android layer back. Grimoire's flash is the first.
- The second update of a stroke waits 43 to 58 ms whenever the stroke begins more than about a
  quarter of a second after the last update, with the pen-up gray update ("Settle") on or off
  (build 0.7, 12 strokes). The keep-warm rounds of that run gave no data: the toggle moved the
  pad, the sessions closed, and every update was refused.
- The side strip sends keys for any touch of it (310 with repeats while held, 301, 300). Its
  two slides are the system's: up is its full refresh, down its side menu.
- The system decides those slides from the strip's own reports (the kernel's
  `ratta_report_slide_updown` codes 183 to 198, each "no_function": none reaches an app). The four
  keys an app gets (300, 301, 309, 310) stream for any contact, 309 down and up about ten times a
  second for as long as a hand rests on the strip, with no slide; a refresh followed a plain 310
  tap. So no key, and no sequence of them, marks a slide (the system's log, 2026-11-25).
- The side menu and the status bar are announced by the launcher's broadcast
  `com.ratta.supernote.launcher.slidebarstatusbarstate` (a boolean extra `show`: true as the
  window is added, false as it is removed), which the system's notes app and keyboard receive.
  The side menu's window (type 2002) takes the app's focus and gives it back when it closes, as
  the toolbar does (Grimoire's "window focus false/true" lines against the system's show and
  hide, 2026-11-26). The full refresh (the launcher's `refreshScreen`) adds no window and takes
  no focus. It does send a broadcast: the system's log shows `GestureService.refreshScreen`
  calling `sendBroadcast` at each of the six refreshes it holds (2026-11-13 to 25). Its action is
  not known: it is in neither the framework's nor `services.jar`'s strings, the system's keyboard
  (which logs every broadcast it gets) logs none at those moments, and no copy of the launcher
  has been read. The system's notes app was in front for the three of 2026-11-25, and its page
  loader ran within 5 to 7 ms of each; the last is logged in full (it loads its main layer,
  redraws its page view and syncs its pen service's background buffer). Whether it answers the
  broadcast or the refresh itself, the log does not say. Until the action is known and heard,
  Grimoire learns nothing of the full refresh and keeps its record of the panel through it.
  (One more of the launcher's screen refreshes came 0.9 s after a power-key wake with Grimoire in
  front, 2026-12-01: one sighting, so whether one follows every wake is not known.)
- The two slides' timing, from the system's log and Grimoire's of 2026-12-01 (30 of the system's
  slides: 12 side menus, 17 status bars, 1 full refresh; issue #10). The strip reports its place
  about every 30 ms, and the side menu is decided at the first report at least 150 ms after the
  strip's press with about 90 units of travel (61 to 64 were not enough), so a slower slide is
  decided later, with no fixed limit. The finger on the strip touches the panel's right edge too:
  every side menu with Grimoire in front had contacts at x 1882 to 1912 of 1920 (y 565 to 1215)
  before the decision, which reach the app as short finger touches, the first 66 to 283 ms before
  it. Key 310 was down at every decision with the strip's keys in the log, and came up 9 to 111 ms
  after. The launcher's broadcast reached Grimoire 2 to 5 ms after the decision, the menu's window
  came 42 to 92 ms after it, and the focus went 81 to 121 ms after it. The status bar was decided
  53 to 103 ms after a finger landed at the top edge (y 3 to 19), while it was still moving; its
  window came 4 to 7 ms after. Grimoire's flash gate holds a flash or a clean through both
  (`crates/platform/src/flash.rs`, note 4). The full refresh (one, with another app in front)
  added no window and no broadcast Grimoire hears; key 310 was down from 578 ms before it to 103 ms
  after.
- The framework's two lists of mode names (`EPD_*` and `EINK_SHOW_MODE_*`) both call 2 the full
  gray update and 7 a partial or automatic one. A region update in mode 2 is accepted and does
  not flash (build 0.7): the picture stays as a mode 7 update leaves it. Those names do not
  describe the region update's mode number.

Lifecycle and storage
- Sleep: `onPause`, `onStop`, `SCREEN_OFF`. Wake: `USER_PRESENT`, `onStart`, `onResume`,
  `SCREEN_ON`. The app is not destroyed.
- Plain file calls in `Document/` need all-files access (EPERM on open without it). With it, the
  temp-fsync-rename save works.
- Frames Android draws of the app's window by itself (framestats, the system's log and Grimoire's,
  Manta, Android 11). A paired Bluetooth keyboard makes two configuration changes as it connects and
  two as it goes ("Config changes=30", then "60"), 100 to 130 ms apart, for the keys and for the arrow
  keys. In the case recorded, the window drew three frames as the keyboard came and two as it went,
  with its surface made anew before each (the EGL disconnect and new buffers in the log). They took
  0.2 to 0.4 ms to record and 0.2 to 0.6 ms to sync. A frame in which `ScreenView.onDraw` copies the
  screen is slow in both, and the ten in the same record that were took 2.6 to 20 ms and 4.9 to 29 ms.
  So the five were drawn from the copy of the last `onDraw`, and the screen of an app that was closed
  since came over the main menu, while Live view, which reads the program's own picture, showed the menu.
- The same two changes do not always bring a frame. In Android 11's source the window hears of a
  configuration change twice, from the activity (`updateConfiguration` asks for a forced relayout,
  which makes the surface anew) and from the window manager (`MSG_RESIZED`, which takes that ask back
  when it comes with `forceRelayout` false). If the second is handled before the next traversal,
  nothing is drawn. So it is a matter of the order in which two messages come. (From the source; the
  log has no line that says it.)
- After the system's own windows: as the side menu or the toolbar closed and the focus came back,
  Android drew one frame of the app's window each time (three of three), while the repaint that
  Grimoire sent at once on the focus was still being made. After a cover that the next touch on the app
  ended (two fingers from the top, and the toolbar never took the focus) it drew none (two of two).

## The display lab

Probe 0.9's sweep of the driver's modes (2026-11-26) is in `crates/platform/src/lab.rs`, mode by
mode, beside what each Grimoire Lab build taught; the Lab (`LabActivity`) switches live ink, its
flags, the cleaning and a tone on the grays without a new build. Its Ink option (crisp, crisp +
extrude, binary, binary with no second pass) and the port's own Solid threshold for live ink were
retired in 0.33, because the core's Ink edges setting (Settings > Pen > Ink edges, Smooth or Solid,
2.3) does it: the solid pens drawn black and hard edged, on every platform. Live ink Solid without
its threshold is the core's rule across the whole width, the Lab's default since then.
