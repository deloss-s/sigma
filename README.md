<p align="center"><img src="docs/icon.png" width="128" alt="The Sigma icon"></p>
<h1 align="center">Sigma</h1>
<p align="center">A local design editor for Macs with Apple silicon, in the manner of Figma.</p>

<p align="center"><img src="docs/auto-layout.webp" width="800" alt="A frame with auto layout, the layers on the left and the properties on the right"></p>

Sigma works without an account, a server or the network: every document is a file on the disk. Written in Rust, drawn by the graphics card (`egui`, `vello`), with no browser inside.

## What it does

- **Files and pages.** Several files in tabs, several pages in a file, a start screen with previews. Changes are saved by themselves about a second after they are made. New files go to the drafts, `Save as…` puts them anywhere.
- **Canvas.** Pan and zoom, rulers and guides, pixel grid, layout guides, snapping to objects and pixels, distances with ⌥.
- **Objects.** Frames, groups, rectangles, ellipses, polygons, stars, lines, arrows, pictures, text, pen and pencil. Move, resize, rotate, scale, flip, align, distribute, tidy up, round corners, masks.
- **Paths.** Points and curves can be edited. Union, subtract, intersect and exclude stay editable; flatten and outline stroke make plain paths.
- **Looks.** Several fills and strokes on one object: solid colors, linear, radial and angular gradients, pictures. Shadows, layer and background blur, blend modes, dashes, arrow heads, an eyedropper.
- **Text.** Any font of the system, styles for parts of a text, alignment, line height and spacing.
- **Layout.** Auto layout with wrapping, fixed, hug and fill sizes, gaps and padding; constraints in ordinary frames.
- **Components.** Main components and their instances, with changes of an instance kept.
- **In and out.** Import of SVG, PNG, JPG, GIF, WebP and BMP, also by dropping or pasting. Export to PNG, JPG, SVG and PDF, and copying as SVG or PNG.

The shortcuts are those of Figma and work in any keyboard layout. ⌃⇧? shows them, ⌘K searches all actions.

## Install

Open `Sigma-<version>-macOS.dmg` and drag Sigma to Applications.

The app is not signed with a paid Apple certificate, so macOS refuses to open it the first time. Try to open it once, then go to System Settings → Privacy & Security and press **Open Anyway**.

## Where the data is

- `~/Library/Application Support/Sigma/Drafts`: files that were not saved anywhere else
- `~/Library/Application Support/Sigma/settings.json`: settings and recent files

A `.sigma` file is a ZIP archive with `document.json`, a preview and the pictures.

## Build

Needs Command Line Tools (`xcode-select --install`) and Rust (`brew install rustup && rustup default stable`). Xcode is not needed.

```sh
cargo run --release              # start it
scripts/installers.sh            # all installers, to installers/
scripts/installers.sh macos      # only one
```

## Test

```sh
cargo test
```

The tests of the window (`tests/ui.rs`) press keys and move the mouse in a window that is not shown. With `SIGMA_SHOTS=<folder>` they save pictures of it. `SIGMA_DATA=<folder>` starts the app with other data, and `SIGMA_PAINT_HIDDEN=1` makes it draw while other windows cover it.

## Release

1. Raise `version` in `Cargo.toml`, the only place that has it, then commit and push `main`.
2. `scripts/installers.sh`
3. `scripts/release.sh` puts the installers on the git server (remote `origin`, Forgejo) and on GitHub (remote `origin-gh`, needs `gh`) as release `v<version>`, checks them, and only then removes the older releases. Tags stay.

## Known limitations

- `.fig` files cannot be opened. Bring things over from Figma as SVG or pictures.
- No plugins, prototyping, comments, shared libraries, variables, shared styles or component variants.
- Mesh gradients, filters and other rare parts of SVG are not imported.
- There is no Windows version yet, and none for Macs with Intel.
