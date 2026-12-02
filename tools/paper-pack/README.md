# The paper pack

Grimoire's papers as page templates for the Supernote's own notes app, for the assets of a release of this
port. Each page is drawn by the core's `paper_render` (`core/rust/src/paper.rs`) at 300 dpi, the dpi the port
draws its pages at on both tablets, so a page in the pack is the paper Grimoire shows on that tablet.

    tools/paper-pack.sh [out-dir]

builds this crate with the pinned toolchain and writes `<out-dir>/grimoire-papers-<date>/` and its zip
(`build/paper-pack` when no folder is given; `PAPER_PACK_NAME` sets another name). It needs only the core
submodule, which the script checks out when it is missing. A run replaces a folder and zip of the same name
only when the folder is an earlier pack, holding `.made-by-paper-pack`; it refuses anything else of that
name and leaves it alone. `cargo test --manifest-path tools/paper-pack/Cargo.toml` runs the tool's tests.

## What it writes

| Path | What |
|---|---|
| `Manta/Grimoire/NN <name>.png` | 1920 x 2560, 8-bit gray, marked 300 dpi |
| `Nomad/Grimoire/NN <name>.png` | 1404 x 1872, the same |
| `PDF/Grimoire papers, <device>.pdf` | every paper as one page: the PNG's pixels, page size at 300 dpi, labelled with the paper's name |
| `contact-sheet.png` | the Manta pages shrunk six times (`canvas_blit_fit`), named |
| `README.txt` | `README.txt` here, with the list of papers filled in |
| `.made-by-paper-pack` | marks the folder as this tool's (not in the zip) |

The papers are the built-in ones less Blank (the notes app has its own) and the image papers (pictures kept in
a notebook), plus three custom music layouts (`PAPERS` in `src/main.rs`). A custom layout gets fewer systems
on a page too short for its staff spaces to be written in (`music_max_systems`, as the Custom music sheet
does): Staff and tab has 5 on the Manta and 4 on the Nomad. Seyes is drawn at the layout's millimetres
(`paper_set_panel_ppi(0)`), as the port draws it.

The crate is its own workspace (the empty `[workspace]` in `Cargo.toml`): the port's workspace, its
`Cargo.lock` and `tools/build-native.sh` never build it. Its `Cargo.lock` was seeded from the port's, so the
core's dependencies are the versions the tablet's build uses.

## What the notes app takes (checked 2026-12-01, Chauvet 3.31.45 current)

- Pictures in PNG, JPG, JPEG or WEBP. The size is recommended, not required: 1920 x 2560 for the Manta,
  1404 x 1872 for the Nomad. A picture of another size or shape is centred and may not cover the page.
  [How to create a custom note template](https://support.supernote.com/how-to-create-a-custom-note-template)
  (updated 2024-12-15); [Layers and templates](https://support.supernote.com/layers-and-templates)
  (updated 2023-12-04: the size limit was removed in Chauvet 2.10.25).
- The folder is MyStyle. A subfolder of MyStyle is shown as a group under the Customization tab (same
  pages). File names may not contain `\ / : * ? " < >`.
- PDFs in MyStyle can be templates: a page or pages of the PDF are chosen and applied. A PDF cannot be the
  default template for new notes.
  [Using PDFs as templates](https://support.supernote.com/using-pdfs-as-templates) (updated 2023-09-01).
- A custom picture can be chosen when a note is created (Chauvet 3.14.27); template snapping (3.22.31).
  [Changelog for Manta and Nomad](https://support.supernote.com/changelog-for-manta-and-nomad) (newest
  entry Chauvet 3.31.45, 2026-10-20; nothing on templates in 3.30 or 3.31).
- Landscape notes use a horizontal template chosen when the note is made; an upright template applied to a
  landscape note is adapted to the page.
  [Take notes in landscape mode](https://support.supernote.com/take-notes-in-landscape-mode) (updated
  2024-02-02). The pack is upright only.
- Copying files: USB (a Mac needs an MTP app), Browse & Access over Wi-Fi, or the tablet's cloud sync.
  [Transfer files](https://support.supernote.com/transfer-files) (updated 2026-07-15).
- None of these pages says whether a picture must be gray or may be in colour; the pack's are 8-bit gray.
