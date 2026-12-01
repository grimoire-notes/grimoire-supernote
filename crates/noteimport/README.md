# noteimport: Supernote `.note` notebooks as Grimoire notebooks

A notebook written with the Supernote's own notes app comes into Grimoire as real strokes: every stroke
still on its pages, with its pressure and lean, in the closest Grimoire tool and width, on a picture of the
page's template, with its titles and keywords as named sections and its links to its own pages and to the
web. The library is host-testable and links nothing the tablet does not already build: the core (for its own
page, notebook and picture writers) and the platform crate (for the pressure fit).

- `noteimport` (the CLI) writes notebooks into a Grimoire data root on a computer.
- On the tablet, a `.note` dropped into `Document/Grimoire/import` (or a folder in it) becomes a notebook
  at Grimoire's next start (`src/scan.rs`, below).

## The file, as read here

Little-endian throughout. The facts below were checked against one Manta file written by firmware
`SN_FILE_VER_20260016` (a page of ink pen, needle point pen and marker strokes, erased, lassoed and
written again) and its own layer bitmaps; what no file has shown yet is marked unverified.

### The container

- Bytes 0 to 3 are `note` (a `.mark` file, a document's annotations, says `mark`), 4 to 23 the signature
  `SN_FILE_VER_` and eight digits. The first models' `SN_FILE_ASA_` files are not read.
- The last four bytes are the footer's offset, after the four bytes `tail`. Every block is a u32 length and
  that many bytes. Metadata blocks are runs of `<KEY:VALUE>`; a key may repeat.
- The footer names the header (`FILE_FEATURE`), the pages (`PAGE1`, `PAGE2`, ... in their order), the
  templates' bitmaps (`STYLE_<name>`), and the titles (`TITLE_<page, 4 digits>...`), keywords
  (`KEYWORD_...`) and links (`LINKO_`, `LINKI_<page, 4 digits>...`).
- The header's `APPLY_EQUIPMENT` names the model: `N5` is the Manta (A5 X2), whose page is 1920 x 2560;
  every other X-series model's page is 1404 x 1872 (the Nomad, A6 X2). `FILE_ID` names the file, which
  its links to its own pages name.
- A page names its layers (`MAINLAYER`, `LAYER1` to `LAYER3`, `BGLAYER`), its strokes (`TOTALPATH`),
  its template (`PAGESTYLE`), its id (`PAGEID`), its orientation (`ORIENTATION`: 1000 upright, 1090 and
  1270 sideways) and the layers' names and visibility (`LAYERINFO`: JSON with `#` for `:`).

### Bitmaps (RATTA_RLE)

Each layer's `LAYERBITMAP` is runs of (colour code, length) over the page's pixels, row by row: a length
below 0x80 is a run of length + 1; 0xff a run of 0x4000 (0x400 in a white page's background); a length with
its top bit set is the high part of a longer run, 1 + the next pair's length + ((high & 0x7f) + 1) x 128
when the next pair has the same colour. Codes: 0x61 black, 0x62 transparent, 0x65 white, 0x9d and 0xc9 the
two grays (0x63 and 0x64 in files before 20230015), 0x66, 0x9e and 0xca a marker's; files from 20230015 keep
any other value as its own gray (antialiased edges). A custom template's background is a PNG. The sample's
main layer decodes to exactly 1920 x 2560 pixels.

### Strokes (TOTALPATH)

A u32 count of records, then each record as a u32 length and its bytes, in drawing order:

| offset | what |
|---|---|
| 0 | u32 pen type (below) |
| 4 | u32 colour (0 black; below) |
| 8 | u32 size: hundredths of a pixel of the page (the stored outlines of needle point strokes of size 400 are 3.7 px wide, of a marker of 3800, 28 to 38 px) |
| 12 | nine u32 that did not change between strokes |
| 48 | 52 bytes: what the tablet took the stroke for (`others`, `fiveStarsSignal`) |
| 100 | six i32: the stroke's box in page pixels (least x, least y, middle, greatest x, greatest y) |
| 124 | u32 (26) |
| 128 | two u32: the digitizer's range along the page's height and along its width: 21632 and 16224 on the Manta (15819 and 11864 on the Nomad), 10 um a unit, so 8.45 units a pixel |
| 136 | 52 bytes `superNoteNote`, then five u32 |
| 208 | u32 n, then n areas of six u32 (a lasso's record: the screen's own bars) |
| | u32 k, then k points of two u32: (along the height, along the width from the page's right edge), so x = W - b x W / range_b, y = a x H / range_a |
| | u32 k, then k u16 pressures, 0 to 4095 (the pen's raw pressure x 4095) |
| | u32 k, then k pairs of u16: the pen's lean, in hundredths of a degree (whole degrees in the sample, 0 to 43 each) |
| | u32 k, then k flag bytes (1 at every point of every stroke seen) |
| then | two u32, the i32 state, a u32, the u32 number of the stroke on the page (from 1), ten u32, then u32 n and n u32: the numbers of the strokes an eraser or lasso took |
| then | the outline the tablet drew (contours of float points with their hierarchy) and constants |

Pen types: 16 the ink pen (pressure-led), 1 the earlier pressure pen, 10 the needle point pen, 11 the
marker, 15 the calligraphy pen (14 on earlier firmware), 3 the eraser (colour 255), 4 the lasso, 5 a
five-pointed star the tablet drew for its mark (two pixels wide). 10, 11, 15 and 16 are the numbers the
Supernote's plugin interface gives these pens; 3, 4 and 5 are from the sample.

### Erasing

A stroke whose state is not 0 is not on the page: in the sample every stroke with state 0 lies on its main
layer's ink (all of its points), and every other one is gone from it (-16 for the strokes a lasso deleted,
-99 for the erased ones). An eraser's record lists the strokes it took; erasing whole strokes sets their
state. An eraser whose record names strokes still on the page erased part of them: it becomes a Grimoire
erase stroke over them, as wide as its size reads (unverified: no file has shown a partly erased stroke).

## Into Grimoire

| the file | Grimoire |
|---|---|
| ink pen (16, 1) | Ink pen: 0.18 to 0.65 mm at size 600 (the Ink pen's own 0.15 to 0.55 x 1.175), in proportion at other sizes. Drawn by the core, the sample's strokes are then as wide as its own main layer has them: the median width across a stroke is the same to the pixel at sizes 600 and 900, each tenth of the pressure range within 0.5 px |
| needle point pen (10) | fineliner: one width, size / 100 + 0.7 pixels. The tablet draws its lines about that much wider than the outlines it stores for them (estimated from the stored outlines: no needle point stroke of the sample is on its page) |
| marker (11) | highlighter: size / 100 + 0.7 pixels, its broad vertical edge |
| calligraphy pen (15, 14) | fountain pen: thick and thin by direction, size / 100 + 0.7 pixels at its widest (unverified) |
| any other pen (5, the star) | fineliner, size / 100 + 0.7 pixels (counted) |
| colour 0, 1 or 157, 2 or 201, 3 or 254 | black, dark gray, light gray (the pen's opacity), white (an erase stroke in the pen's texture). Only 0 has been seen on ink (1 on a marker); the rest are unverified |
| pressure | raw / 4095 through the tablet's pressure fit (`grimoire_platform::pressure_fit`), as the tablet's pen gives Grimoire its own |
| lean | the two components as degrees (tilt x, tilt y): the order and signs are unverified (the Ink pen does not use the lean) |
| a page's points | the file's page placed on the notebook's: its own size, or scaled to fit (a Nomad page on a Manta notebook: x 1920 / 1404), widths scaled with it |
| `style_white` | Blank |
| any other template | a picture of its background layer, as a template paper (role 0: a page added after it is on it too) |
| a custom template (`user_...`, PNG) | the core's picture reader (its sandboxed worker on the tablet), fitted to the page |
| titles | named sections, "Title 1", "Title 2"... (a title is a picture of handwriting, without text) |
| keywords | the page's section is named by its keywords |
| links to its own pages | links (`links.ini`) with their areas |
| web links | web links (`weblinks.ini`) where the address is one Grimoire keeps |

Left out, and counted in the report: erased and deleted strokes, eraser and lasso records (but an eraser
over strokes still on the page), links to other files, links coming in (each is kept at its start), links
past what the core keeps (4000 to its own pages; 256 web links a page and 4000 in all), titles on a page named
already, keywords read but left out of their page's name (it holds 95 bytes; a repeated keyword is passed
over), titles, keywords and links past 10000 of each, the template of a sideways page (its strokes are kept as
written: unverified), a hidden background (Blank), and what does not read in a file that otherwise does: a
title, keyword or link whose block does not read, a layer whose block does not read, a page whose strokes do not
read (it comes in without them) and a page whose own block does not read (it comes in blank).

Left out and not counted: the visibility of the other layers (a hidden layer's strokes are drawn), recognized
text, the cover, and points' timing (the file keeps none: 4 ms apart).

## A file that is not what the tablet writes

A dropped file is read as untrusted. Metadata parses in time linear in its length, a block is parsed once
however many entries name it, a metadata block over 4 MB is refused, and one file's metadata is held to 32 MB
read and 400,000 pairs (a block is never parsed past the pairs left; a 2000-page notebook uses about a fifth of
each). Two pages naming one block of strokes, or blocks that overlap, refuse the file, so the strokes read are at
most the file's own bytes. What refuses a file, then: no signature, a footer or header that does not read, more
than 2000 pages, these limits, and overlapping blocks of strokes. Anything else that does not read is left out
and counted, as listed above.

Pages are converted and written one at a time, and a template's picture is made once for all the pages on it:
an import holds one page and one picture besides the file's metadata (14.7 MB in all for 40 Manta pages on one
template, measured in `tests/memory.rs`). The metadata is held for the whole import: within the limits above,
it is a few MB for a notebook the tablet wrote, and at most about 100 MB for a crafted file of invalid text,
which the child's address-space limit covers. On the tablet the child carries the core's caps for a background
child (`oom_score_adj` 500 and an address-space limit, childcaps.rs).

## The way in on the tablet

`src/scan.rs`. The tablet's program, at its start and before the core's main loop, starts a child of its
own (`libgrimoire.so --note-import`) when a `.note` waits in `import/`. The child looks at `import/` and its
folders one level down (but `done/`, in any letter case), takes the core's import lock with the core's own
`pdfimport::lock_take` (where `GRIMOIRE_LOCKS` names a folder, as the tablet's shell does because the shared
storage has no file locks, the lock is the core's file in that folder), and makes each file that has held still
for 5 seconds a notebook at the device's page: built in `notebooks/.import-<id>/`, `notebook.ini` last,
renamed into place. The file then moves to `import/done/<name>-<YYYYMMDD-HHMMSS>.note`. A file in
`import/<Folder>/` goes into Library folder `<Folder>`. A file being copied waits (the child looks again every
5 seconds for 2 minutes). A lock held by another import, a lock that cannot be taken, and a file that does not
read are said in `grimoire.log`, which names no file and no notebook (ids, counts and reasons, as the core's
own lines). The core is not changed: it skips `.note` files in `import/`, and the Library lists each notebook
made the next time it reads its list (as it comes in front again, or opens a folder).

Each import is recorded in `import/.note-marks/<hash of the file's path>`, in the core's mark form: `making`
with the notebook's id once its work folder is whole, `done` once the notebook is in place, removed once the
file is in `done/` (a `done` mark with `page=1` says a move to `done/` failed). A mark is for one path and the
file's size and time there (whole seconds): a copy at that path with the same size and time counts as the same
file, and only a file of another size or time, or one at another path, is a new one. A file with a `done` mark is
not made a notebook again, also when its move fails (a name too long for `done/`) and when the owner deletes the
notebook made of it; to import it again, rename it. A file with a `making` mark has its work folder put in place
if it was not; when its notebook is found neither in place nor whole in its work folder, none was finished (or the
owner deleted it before the next look), and the file is imported afresh. Either way the file is moved when it can
be. A later start starts a child for a marked file until one move fails; after that the file stays in `import/`,
and a child started for another file, or `noteimport --scan`, tries the move again. One window is left: a child
stopped in the milliseconds between its work folder becoming whole and its `making` mark being written leaves a
whole work folder with no mark, which the core puts in place, and the next start makes the file a notebook once
more.

A file dropped while Grimoire runs is made a notebook at its next start. A folder of `import/` that also holds
page pictures is the core's picture import's: the core makes its pictures a notebook and moves the whole folder
to `done/`, a `.note` in it too, which is then not imported. Keep `.note` files out of folders of pictures.

## The CLI

```
cargo run -p grimoire-noteimport -- [--page WxH] [--folder NAME] [--name NAME] [--layers DIR] IN.note... ROOT
cargo run -p grimoire-noteimport -- --scan ROOT
```

ROOT is a Grimoire data root (made if missing); `GRIMOIRE_ROOT=ROOT` opens it, in the simulator too.
`--layers DIR` also writes each page's own picture (background and layers, as the tablet drew them), for a
side-by-side look; the report says how many of the points made lie on the page's own ink.

## Tests

`cargo test -p grimoire-noteimport`. The `.note` files they read are made by `src/testnote.rs` from the
format as described here: strokes with pressure and lean, both models, two pages, erased and lassoed strokes,
an eraser over a stroke still on the page, white and gray ink, a ruled template, a shared one and a custom one,
a hidden background, titles, keywords, links. `tests/convert.rs` also covers files no tablet writes: metadata
that would parse in quadratic time, one block named by 12,000 entries, two pages on one block of strokes, a
header that does not read (each refused); a title, keyword or link whose block does not read, a page whose
strokes or whose own block does not read, a layer that does not read (each left out and counted, the notebook
made, and counted once); a page value or a strokes value that is no number; keyword names and caps, web link
caps, a page id on two pages, link areas and records with numbers too big for the page. `tests/cli.rs` runs the CLI and opens what it wrote with the core, and runs the drop folder:
the core's lock where `GRIMOIRE_LOCKS` puts it (held: nothing imported, said once in the child's log), a file
that cannot move to `done/` (made once, and not made again after its notebook is deleted), an import cut off
after its notebook was made (finished, not made again), a `making` mark whose notebook is gone (imported
afresh), a done mark left before the move (a later start moves it), `done/` in any letter case. `tests/memory.rs` measures the memory of a 40-page import.

## Credits

The container, the bitmaps' runs and the model sizes follow [supernote-tool](https://github.com/jya-dev/supernote-tool)
(Apache-2.0), read as a description; no code is taken from it. The pen and colour codes are the Supernote
plugin documentation's; the digitizer's range and the order of the points were first described in
"Inspecting the Supernote note format" (walnut356.github.io).
