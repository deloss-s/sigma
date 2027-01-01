<p align="center"><img src="docs/icon.png" width="128" alt="The Sigma icon"></p>
<h1 align="center">Sigma</h1>
<p align="center">A local design editor for Macs with Apple silicon, in the manner of Figma.</p>

<p align="center"><img src="docs/auto-layout.webp" width="800" alt="A frame with auto layout, the layers on the left and the properties on the right"></p>

Sigma works without an account, a server or the network: every document is a file on the disk. The one thing it loads is fonts: the samples in the list when you look through Google Fonts, and the families you choose. Written in Rust, drawn by the graphics card (`egui`, `vello`), with no browser inside.

## What it does

- **Files and pages.** Several files in tabs, several pages in a file, a start screen with previews and folders. Changes are saved by themselves about a second after they are made. New files go to the drafts, `Save as…` puts them anywhere.
- **Canvas.** Pan and zoom, rulers and guides, pixel grid, layout guides, snapping to objects and pixels, distances with ⌥.
- **Objects.** Frames, groups, rectangles, ellipses, polygons, stars, lines, arrows, pictures, text, pen and pencil. Move, resize, rotate, scale, flip, align, distribute, tidy up, round corners, masks.
- **Paths.** Points and curves can be edited. Union, subtract, intersect and exclude stay editable; flatten and outline stroke make plain paths.
- **Looks.** Several fills and strokes on one object: solid colors, linear, radial and angular gradients, pictures. Shadows, layer and background blur, blend modes, dashes, arrow heads, an eyedropper.
- **Text.** Any font of the system or from Google Fonts, styles for parts of a text, alignment, line height and spacing.
- **Layout.** Auto layout with wrapping, fixed, hug and fill sizes, gaps and padding; constraints in ordinary frames.
- **Components.** Main components and their instances, with changes of an instance kept.
- **From Figma.** ⌘C in Figma and ⌘V here, or whole `.fig` files with their pictures.
- **In and out.** Import of SVG, PNG, JPG, GIF, WebP and BMP, also by dropping or pasting. Export to PNG, JPG, SVG and PDF, and copying as SVG or PNG.

The shortcuts are those of Figma and work in any keyboard layout. ⌃⇧? shows them, ⌘K searches all actions.

## Install

Open `Sigma-<version>-macOS.dmg` and drag Sigma to Applications.

The app is not signed with a paid Apple certificate, so macOS refuses to open it the first time. Try to open it once, then go to System Settings → Privacy & Security and press **Open Anyway**.

## Bring things over from Figma

- **A few objects:** select them in Figma, press ⌘C, then ⌘V in Sigma. Frames, texts, paths, masks, effects and auto layout stay editable. Figma puts only the names of photos on the clipboard, so their places stay gray until Sigma has the file.
- **With photos, or a whole file:** in Figma choose File → Save local copy…, then open the `.fig` file in Sigma. Photos that were missing in files open at that moment are filled in as well.

Text in a font that is not installed keeps its look but becomes shapes, and Sigma offers to install the font from [Google Fonts](https://fonts.google.com). After that the shapes turn into text. Fonts installed this way are listed in the settings and only Sigma uses them. A font that is not in the collection has to be installed in macOS; then paste again. Copies of components become ordinary frames.

## Where the data is

- `~/Library/Application Support/Sigma/Drafts`: files that were not saved anywhere else
- `~/Library/Application Support/Sigma/settings.json`: settings, recent files, folders and the size and place of the window

Folders on the start screen only sort the files: on the disk every file stays where it is.

A `.sigma` file is a ZIP archive with `document.json`, a preview and the pictures.

## Build

Needs Command Line Tools (`xcode-select --install`) and Rust (`brew install rustup && rustup default stable`). Xcode is not needed.

```sh
cargo run --release              # start it
ci-cd-exec/build.sh              # the installer, to installers/
```

It installs the tools that are missing, **deletes the old build first**, builds a new one from `main` and cleans up after itself. Downloaded packages and compiled libraries stay for the next build.

## Test

```sh
cargo test
```

The tests of the window (`tests/ui.rs`) press keys and move the mouse in a window that is not shown. With `SIGMA_SHOTS=<folder>` they save pictures of it. `SIGMA_DATA=<folder>` starts the app with other data, and `SIGMA_PAINT_HIDDEN=1` makes it draw while other windows cover it.

## Release

Raise `version` in `Cargo.toml`, the only place that has it, commit, then:

```sh
ci-cd-exec/push.sh             # or: ci-cd-exec/push.sh "Notes"
```

It pushes `main` and publishes the installer as release `v<version>` on both git servers, `origin` (Forgejo) and `origin-gh` (GitHub). If `installers/` has no build of this commit, it builds first. Without new notes, the message of the commit that set the version is used. If the version is out already and the app has not changed, only the code is pushed. It needs `jq` and a signed-in `gh`.

Forgejo and this Mac keep only the latest release, GitHub keeps all of them.

## Known limitations

- The format of Figma is not public and may change. Not taken over: prototypes, comments, variables (their current values are), grid layouts, the smallest and largest sizes of objects, diamond gradients (they become radial) and other rare paints.
- Pasting from Figma is tested with public samples of its clipboard and of `.fig` files, not with every kind of design.
- No plugins, prototyping, comments, shared libraries, variables, shared styles or component variants.
- Mesh gradients, filters and other rare parts of SVG are not imported.
- There is no Windows version yet, and none for Macs with Intel.
