<div align="center">

<img src="branding/survivatica.svg" alt="Survivatica" width="128">

# Survivatica

**Get your Litematica schematics ready to build in survival.**

Inspect · clean up · simplify · track progress · split into steps that fit in your shulkers

[![Build](https://github.com/Survivatica/Survivatica/actions/workflows/build.yml/badge.svg)](https://github.com/Survivatica/Survivatica/actions/workflows/build.yml)
![Rust](https://img.shields.io/badge/Rust-stable-orange?logo=rust)
![Windows · Linux](https://img.shields.io/badge/Windows%20%C2%B7%20Linux-supported-4ade80)
![Minecraft 1.21](https://img.shields.io/badge/Minecraft-1.21-60a5fa)

<img src="docs/screenshots/inspector.png" alt="Survivatica's inspector: the build in 3D with the real textures" width="900">

</div>

---

A nice schematic found online is often hundreds of thousands of blocks: buried terrain nobody will ever see, forty kinds of stone, rare blocks you can't farm, and no idea where to start. **Survivatica** is a desktop app that takes your `.litematic`, shows it in 3D with Minecraft's real textures, and helps you turn it into a realistic survival project.

Everything can be **undone** (Ctrl+Z) and your original file is never touched: you export a new schematic when you like the result.

## The workflow

The left rail follows the order you work in.

| | Step | In short |
|:-:|---|---|
| 🧊 | **Inspect** | The build in 3D, its size, its blocks **by type**. Click a type to show only it, 🗑 to delete it in one click. |
| 🧹 | **Clean up** | Remove what nobody will see (buried terrain, dark caves, the core of solid walls), everything below or above a height, or whole block types (all the water…). **Interiors**: empty the buildings down to their shell. **Upscale ×2**: the build twice as big, walls still one block thick. |
| 🔁 | **Replace** | Fewer block types to farm: variants, material families, rare blocks, keeping shapes, orientations and block data. |
| 🏁 | **Progress** | Follow the build straight from your world save (live), or from a Litematica capture: what's built, what's left, what's wrong. |
| ✂️ | **Split** | Regions that fit in 64, 27 or 1 shulker(s), **walkable**, in build order, each with its list of materials. |

## The tools

### 🧹 Clean up

<img src="docs/screenshots/clean-up.png" alt="Clean up: the buried blocks about to go" width="900">

Four tabs, with the same preview (*schematic* / *after* / *removed*) and one button pinned at the bottom.

- **Smart**: removes the blocks nobody will ever see, whatever their type. Everything touching **visible** air (sky, paths, tunnels, rooms, lake beds) is kept, over the chosen thickness. Caves left in the dark and the terrain under an island cut out of its world go.
- **By height**: everything below and/or above a Y, typed or picked by clicking a block in the 3D view (eyedropper).
- **By type**: all the water, all the vegetation, all the terrain…, with quick groups.
- **Interiors**: empties the buildings, keeping only their shell (outer walls, roof, lowest floor) so nothing changes from outside: furniture, stairs, inner walls and floors between storeys go, entities inside (item frames, armour stands) too. A space reached through an opening at least *n* blocks wide and tall (3 by default) counts as outside, so big halls under arches (a throne room) are kept. Large interiors and those with wide openings are *unsure*: they stay until you include them, from the list or by clicking them in the 3D view; the **Unsure** view shows what they would take (tinted while kept) and boxes outline them. Options: shell thickness, inner walls and floors (up to 3 thick), keep containers.
- **Upscale ×2**: the build twice as big in every direction, with its shape kept but **walls, floors and roofs still one block thick** (a plain ×2 makes them 2 thick), and no hole: seams between slabs, diagonal walls and glass with a light behind it stay closed. Odd and even builds keep their symmetry (the doubled build is 2n−1 wide, so a one-block centre line stays one block). Slabs and stairs keep their role, fences, walls and panes reach what they touch, torches and flowers stay on their support, doors and beds keep both halves, containers keep their contents. Optionally hollows out the solid masses.

On *Atlantide* (527,000 blocks), the smart clean-up removes **83,000 buried blocks in 0.6 s**, without touching the quay, the boats or the bridge. A 181×80×181 Nether castle (127,000 blocks) doubles in 4 s into 573,000 blocks, 44 % of a plain ×2.

<details>
<summary><b>How the smart clean-up decides</b></summary>

1. **Ground around**: the bottom and the sides of the schematic count as terrain, so stone cut by the selection is not exposed. For a build cut out of its terrain (an island with nothing around, down to the bottom), the air around it below the **ground level** counts as terrain too. This fill starts from the empty columns and only goes through covered air (under an opaque block): the surface is never buried, even under trees. The level is automatic (median height where the build meets the void), chosen by hand, or none for a floating build.
2. **Visible air**: each column is open from the top down to its first opaque full block, then air spreads through anything that is not an opaque full block (air, water, glass, leaves, doors, slabs, plants…). With "Ignore dark caves" (the default), only air **lit like in the game** counts: sky light (−1 per block away from an opening, −1 more under water and leaves) or a placed light source (torch, lantern, glowstone, lit lamp…). Lava, magma, glow lichen and other natural lights don't count.
3. **Skin**: blocks within N blocks of visible air are kept (cube distance, diagonals count). Everything else goes.
4. **Safeguards**: blocks with contents are kept (chests, signs, spawners…), sealed cavities of at least N air blocks count as rooms, nothing is removed above a chosen height, and the column under a falling block (sand, gravel…) is kept so it stays up.

</details>

### 🔁 Replace & simplify

<img src="docs/screenshots/replace.png" alt="Replace: what each block type becomes, and why" width="900">

A dedicated page to farm fewer block types. Three presets (*Light*, *Balanced*, *Aggressive*), your own saved presets, or custom rules, then the list of what each block becomes and **why**, filterable into *Settled*, *To review* and *Special blocks*. For each block without an automatic stand-in: use the suggested block, keep it or delete it. The 📍 marker shows where a block is in the build, before and after.

<details>
<summary><b>The rules, in order</b></summary>

1. **Manual choices**: "replace with" or "never replace". They come first.
2. **Decorative variants**: `cracked_stone_bricks` → `stone_bricks`, `stripped_oak_log` → `oak_log`, `mossy_cobblestone_wall` → `cobblestone_wall`… only if the base block exists in the same shape.
3. **Families**: wood, leaves, stone & masonry, colors (wool, concrete, terracotta…), glass. You pick the materials to keep; every other material goes to the most similar kept one, shape by shape (birch stairs become spruce stairs). Logs, wood and their stripped versions are matched on their own bark texture.
4. **Rare blocks**: a type used fewer than N times becomes the most similar block of the list: color compared in OKLab from the real textures, same shape, same matter if possible, same light, never a falling block in place of one that holds.

Functional blocks (chests, redstone, furnaces, shulkers…), plants and special shapes are never replaced automatically. Everything that can be kept is: orientation and properties, translated connections (a fence becomes a wall), block data within a family (sign text, banner patterns, shulker contents).

</details>

### 🏁 Progress

<img src="docs/screenshots/progress.png" alt="Progress: the capture aligned and the percentage built" width="900">

Load a Litematica capture of what's already built in survival (or drop it on the window): Survivatica **aligns it on its own** (offset, rotation, mirror) and shows the position found with how reliable it is. Other positions only show up when they are almost as good (symmetric builds). Then: percentage built, blocks left, wrong blocks outlined in red, and "Keep only what's left" to split what remains.

**From the world save.** Pick the world (the ones of the Minecraft Launcher, Prism, MultiMC, Modrinth and CurseForge are listed, or browse / drop the folder), say roughly where the build is — or let Survivatica take the position of your **Litematica placement** — and it reads that area of the save, aligns it and compares. **Refresh** reads only what the game saved since; **Live** checks every few seconds by itself. The game writes a changed chunk within about 10 seconds; opening the pause menu (singleplayer) saves everything at once.

The world is only ever **read**: nothing is created, written, locked or deleted in its folder (`session.lock` included), files are opened in shared read mode so the game keeps saving normally, and a chunk caught while the game is writing it is simply read again. Worlds from 1.13 to 26.x are supported (all region compressions, including LZ4).

Three views: **Built**, **Everything** (blocks still to place tinted blue) and **Left to build**, with or without the wrong blocks outlined in red. A session summary shows the blocks placed since you started, the pace and the time left at that pace; every reading is also recorded locally in `stats/progress.jsonl` in Survivatica's data folder, for future statistics (nothing is sent anywhere).

### ✂️ Survival split

<img src="docs/screenshots/split.png" alt="Split: three regions shown, framed in isometric view" width="900">

Splits the build into regions that each fit in **64, 27 or 1 shulker(s)** (or a custom capacity), in build order: you never build above a region that isn't done yet.

- **Sectors, walkable** (default): each region is a piece of the map from the ground up, so you build without flying. Cuts go through streets rather than through buildings. On *Atlantide*, 3.5 separate groups per region instead of 42.7 when splitting into floors.
- Remaining **floating islands** (blocks touching neither the ground nor a region already built) are flagged ⚠ and outlined in orange.
- Click a region: only that one; checkbox: add it to what's shown; the view frames it in isometric view.
- Combined materials (copyable), exact rebuild verified, export of everything, of the shown regions, or one file per region.

### Everywhere

- **Undo / redo** (Ctrl+Z / Ctrl+Shift+Z), a clickable **history** to jump back to any step, and **export** of the edited schematic (Ctrl+S).
- **Middle click** (or **I**) on a block in the 3D view: show only that block type, or stop showing it. Filters add up and show as chips in the status bar.
- Layer view (Page Up / Page Down), preset viewpoints, orbit or fly, double-click a block to orbit around it.
- **Ctrl+F** searches the current page, **Ctrl+1…6** switches pages, **F1** lists the shortcuts.
- **Updates**: Survivatica checks for a new release at start-up and can download and install it itself, then restart.

## Install

### Windows

Download `Survivatica.exe` from the latest [Release](https://github.com/Survivatica/Survivatica/releases). Nothing to install: run the executable. New versions are offered inside the app.

### Linux

Download `Survivatica-linux-x86_64.tar.gz` from the latest Release, then:

```bash
tar xzf Survivatica-linux-x86_64.tar.gz && cd survivatica && ./packaging/linux/install.sh
```

The script installs the binary in `~/.local/bin`, the icon and the application menu entry. You need Vulkan drivers, on Wayland or X11.

### From source

```bash
git clone https://github.com/Survivatica/Survivatica.git
```

```bash
cd Survivatica && cargo run --release -p litestudio
```

You need [Rust](https://rustup.rs) stable (1.95 or newer) and a GPU supporting Vulkan, Metal or DX12. You can also open a file directly:

```bash
cargo run --release -p litestudio -- path/to/build.litematic
```

### Minecraft textures

Survivatica ships **no Mojang assets**. At start-up it looks for your Minecraft installation (official launcher, Prism, MultiMC, Modrinth, Flatpak, Windows, macOS). In *Settings* (Ctrl+,) you can also pick a client `.jar`, download an official client from Mojang's servers (checked with SHA-1), add resource packs, or go back to flat colors.

## Controls

| | |
|---|---|
| **Orbit** (default) | left click to rotate, right click or middle drag to pan, wheel to zoom, double-click a block to orbit around it |
| **Fly** | WASD or ZQSD, Space / E up, Shift / C down, drag to look, Ctrl to go faster |
| `V` · `F` · `1`–`4` | orbit ↔ fly · frame · isometric / top / front / side view |
| Middle click · `I` | show only the hovered block's type (or stop) |
| `Page Up` / `Page Down` | layer view |
| `Ctrl+Z` · `Ctrl+S` · `Ctrl+F` · `F1` | undo · export · search · help |

## For developers

<details>
<summary><b>Architecture</b></summary>

```
app/                      the application (eframe + egui), binary `survivatica`
  app.rs                  shell: rail, toolbar, status bar, jobs, undo/redo, export
  document.rs             open document: current Structure, derived 3D view, history, preview
  resources.rs            Minecraft textures (detection, loading, download), icons, logo
  update.rs               new releases: check, download, swap the executable
  pages/                  Home + Inspector, Clean up, Replace, Progress, Split + Settings
  viewport/               3D view: camera, ray picking, mesh streaming, eyedropper
crates/
  nbt/                    NBT reader/writer (gzip/zlib, Modified UTF-8)
  schematic/              .litematic format, sparse Structure, edits by palette and by position
  materials/              stack sizes and block catalog generated from minecraft-data
  prune/                  smart clean-up: virtual ground, visible air and light, skin, safeguards
  upscale/                smart ×2: octant thinning that keeps one-block walls and closes every seam
  interiors/              interior removal: cube probe for the outside, rooms, shell, inner walls and floors
  substitute/             smart replacement: families, variants, shapes, rare blocks
  compare/                capture/base alignment (Hough voting over 8 orientations), what's left
  world/                  read-only world saves: region files, chunks (1.13 → 26.x), live areas, Litematica placements
  split/                  sector split, build order, islands, export, verification
  assets/                 Minecraft resources: blockstates, models, textures, tints, icons, logo
  mesh/                   32³ chunks, baked models, meshing (hidden faces, merging, AO)
  render/                 wgpu renderer: quads read in the shader, texture array, paged pools
branding/                 logo (SVG, PNG, ICO), generated by the `logo` example
packaging/linux/          menu entry and install script
tools/                    regeneration of the Minecraft data (minecraft-data)
```

The crates don't depend on egui and are tested without a window. Only `assets` reads Mojang resources, and only at run time. The crates keep the historical `litestudio-` prefix.

</details>

<details>
<summary><b>Rendering performance</b></summary>

- Cube faces as 8-byte quads expanded in the shader; identical faces merged, texture repeated per block without mipmap seams.
- Only the textures in use are loaded, in a texture array with mipmaps.
- Frustum culling per chunk, face groups facing away from the camera skipped, reversed depth, 4x MSAA.
- Parallel meshing and streaming with an upload budget per frame; partial re-meshing when the layer or a filter changes.

| Schematic | Load + bake + mesh | Frame |
|---|---|---|
| Pyramid Temple (79k blocks, 1.21.11 textures) | ~60 ms | ~4.5 ms |
| Synthetic city, 8.3M blocks (6.2M visible faces) | < 1 s | ~26 ms |

Measured on an Intel Raptor Lake-U iGPU, at 1600×900, 4x MSAA.

</details>

<details>
<summary><b>Tests and tools</b></summary>

```bash
cargo test --workspace
```

Tests that read real schematics look for them in a local `samples/` folder (not in the repository) and are skipped when it is missing.

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test -p litestudio --release -- --ignored ui_snapshot
```

The last one renders every screen of the app offscreen into `target/ui-snapshots/` (the screenshots of this README come from there).

| Tool | Command |
|---|---|
| Render a schematic to PNG | `cargo run --release -p litestudio-render --example snapshot -- in.litematic out.png` |
| Command-line clean-up | `cargo run --release -p litestudio-prune --example prune -- in.litematic --skin 2 --ground auto --light 1 --out out.litematic` |
| Split | `cargo run --release -p litestudio-split --example split -- in.litematic out.litematic --capacity 1728` |
| Islands and groups per region | `cargo run --release -p litestudio-split --example islands -- in.litematic --capacity 1728 [--floors]` |
| Progress | `cargo run --release -p litestudio-compare --example progress -- base.litematic capture.litematic left.litematic` |
| Replacement (presets) | `cargo run --release -p litestudio-substitute --example simplify -- in.litematic` |
| Item icon sheet | `cargo run --release -p litestudio-assets --example icon_sheet -- client.jar icons.png` |
| Logo (SVG, PNG, ICO) | `cargo run --release -p litestudio-assets --example logo -- branding` |

With `LITESTUDIO_ASSETS=path/to/client.jar`, the rendering tools use the real textures.

</details>

<details>
<summary><b>Branches and releases</b></summary>

`main` holds the stable versions and `dev` the integration. Each feature gets its own branch, merged into `dev`, then `dev` into `main`. CI checks each commit only once: format, clippy and tests on pull requests into `dev`; Windows and Linux executables (and the release) on `main`, since `dev` is already tested. A manual run (*Actions → Build → Run workflow*) does everything.

**Publishing a version**: change `version` in `[workspace.package]` of `Cargo.toml` (for example `0.2.0`) on `dev`, then merge `dev` into `main`. On `main`, CI then creates the `v0.2.0` tag and a GitHub Release with `Survivatica.exe`, the Linux archive, the bare Linux binary (used by the in-app update) and notes generated from the pull requests. As long as the version doesn't change, no new Release is published.

</details>

## Known limitations

- **Specially rendered blocks** (chests, signs, beds, banners, heads…): approximate geometry, the game draws them with entity renderers.
- **Textures**: no biome tints or animations (first frame).
- **Clean up**: an underground room with no opening and no light is seen as filler (tick "Keep sealed cavities" or put a light in it). A redstone contraption buried in a solid wall can be removed. Below the chosen ground level, what touches the void (quays, hulls, pillars) counts as buried.
- **Interiors**: a basement merges with the ground floor (the floor between them is an inner floor). A doorway as wide as the opening setting makes the building a hall (kept): raise it. Small rooms right behind a wide opening may be taken for a recess of the outside.
- **Upscale ×2**: the player does not grow with the build, so a half-block step of slabs becomes a one-block step (a jump), and a one-block step becomes two. Exposed edges sit half a block in from an exact ×2. Entities (item frames, armour stands) are not copied.
- **Split**: a few floating islands remain (small parts attached to something built later); they are flagged.

<div align="center">
<sub>Survivatica · MIT license · Minecraft is a trademark of Mojang; this project is not affiliated with it.</sub>
</div>
