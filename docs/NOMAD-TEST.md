# Testing Grimoire on a Supernote Nomad

Thank you for trying this. Grimoire runs on the Supernote Manta, and this test build is the first
one meant to run on the Nomad. Nobody working on it has a Nomad, so your report decides whether
Nomad support ships.

What it changes: it installs one app, Grimoire. Its notebooks live in `Document/Grimoire` on the
tablet. Nothing else is touched. Uninstalling removes the app; the notebooks folder stays until
you delete it.

## Install (about 5 minutes)

1. Allow apps from outside the store: Settings > Security & Privacy > Sideloading.
2. Copy the test build's `.apk` file to the Nomad over USB (or download it with the tablet's
   browser), then open it on the tablet and install it.
3. Hold the tablet upright and start Grimoire. The first time, it asks for access to all files:
   allow it.

## Checks (about 20 minutes)

Use a finger for menus until step 3 is done. Note what you see at each step.

1. **The home screen.** Is it upright, filling the screen, and readable? Not sideways, not
   mirrored, not cut off at an edge?
2. **A notebook.** Open one (make a new one if there is none).
3. **The lean test.** As your first pen strokes since starting Grimoire, draw four short lines,
   holding the pen clearly leaning toward: the right edge, then the bottom edge, then the left
   edge, then the top edge.
4. **Writing.** Write a few words in each corner and in the middle. Does the ink appear right
   under the tip, at once? Does it stay when you lift the pen?
5. **Sideways.** Turn the tablet a quarter turn. Does the screen follow? Write again: is the ink
   under the tip?
6. **Sleep.** Put the tablet to sleep, then wake it. Does Grimoire come back as it was?
7. **Around the app.** Look through Settings, the pen picker on the toolbar, and the notebook's
   page list. Is anything cut off, overlapping, or too small to use? Grimoire was made for larger
   screens, so this is its first look at the Nomad's.
8. **Palm and fingers.** In a notebook, with the pen put down out of reach:
   - rest the side of your hand on the glass for a few seconds, as when writing, then let it slide
     a little;
   - then drag the page with two fingers, and pinch.

   Did the page move while only your hand was on it? Do the two-finger drag and the pinch work?
   The log notes how large each touch was, which tells a palm from a fingertip.

## What to send back

- The files `grimoire.log` and `grimoire.log.1` from `Document/Grimoire` (copy them over USB).
  Before you copy them, press Home, or put the tablet to sleep and wake it. These two files are
  copies of the app's log: test builds up to 2.3.1+nomadtest.1 bring them up to date only when
  Grimoire starts, ends or leaves the screen, so with Grimoire in front they miss what it did
  since. Later builds also keep them current while the tablet is connected to a computer.
  They are the app's own notes on what it did: how it drove the screen, how the pen leaned, and how
  large the first touches were.
  They may name notebooks you made. They hold nothing that identifies your tablet.
- A photo of anything that looks wrong, with its step number.
- A line per step on what you saw ("fine" is a good answer).

## If something goes wrong

- If the screen stays blank or garbled for more than 20 seconds, restart the tablet. Then open
  Grimoire once, press Home, and copy the log files before starting Grimoire again: the run that
  went wrong is in `grimoire.log.1`. Each start of Grimoire sets the last run's log aside under that
  name, so a second start would replace it.
- To remove the test build, uninstall Grimoire in the tablet's app settings. Your notebooks in
  `Document/Grimoire` are kept until you delete that folder.
