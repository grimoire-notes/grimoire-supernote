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

Lifecycle and storage
- Sleep: `onPause`, `onStop`, `SCREEN_OFF`. Wake: `USER_PRESENT`, `onStart`, `onResume`,
  `SCREEN_ON`. The app is not destroyed.
- Plain file calls in `Document/` need all-files access (EPERM on open without it). With it, the
  temp-fsync-rename save works.
