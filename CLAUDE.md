## Status

`EXECUTION_PLAN.md` is the source of truth for scope, design, phases and acceptance criteria. Read the relevant phase before starting work on it. Phase 0 (reference data, workspace, tooling) and Phase 1 (tetrahedral geometry) are done; Phase 2 (renderer and CLI) is done; Phase 3 (land and sea detection) is done; Phase 4 (solver) is done; Phase 5 (web viewer) and Phase 6 (land detection and solving in the browser) are done but for the first download's size and trying other browsers; Phase 6b (Goldberg and Gott's six measures) and Phase 6c (fewer cuts) are done; so is Phase 7 (the other six projections in the library, CLI and viewer, with their searches). Phase 8 is next: it improves the tetrahedral rectangle itself and the download sizes. Phase 9 is the release.

Update this file as the workspace appears, particularly the Commands section.

## What it is

A Rust + WebAssembly port of the map code in the Vesper project (`maps/projections.py` and `maps/render_projections.py`, which are not in this repo, but can be found in ~/git/vesper/maps). Given an equirectangular image of any world, it detects land, solves for the orientation that keeps land off the map's cuts and out of its distortion, and draws the map. It ships as a library, a CLI and a static web page.

## Commands

Reference fixtures, from the repo root (`fixtures/README.md` describes the files and what a port must match):

```sh
uv run --project tools/reference python tools/reference/make_fixtures.py [--check] [--only GROUP] [--jobs N]
uv run --project tools/reference python -I tools/reference/make_worlds.py --check   # needs fetch_sources.py and refs/
uv run --project tools/reference python -I tools/reference/make_netcdf.py --check  # same
uv run --project tools/reference pytest tools/reference/tests
uv run --project tools/reference python -I tools/reference/measures_forward.py   # six measures of the formula projections
uv run --project tools/reference python tools/reference/check_published.py   # needs refs/
```

Rust:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p mapalicious -p mapalicious-wasm -p mapalicious-wasm-searches   # without rayon, which the CLI turns on; clippy likewise
cargo test -p mapalicious-cli --no-default-features   # without NetCDF; clippy likewise
cargo test --release -p mapalicious --features rayon --test render -- --ignored   # full size, needs refs/
cargo test --release -p mapalicious --features rayon --test large -- --ignored    # memory on a 21600-wide source
cargo test --release -p mapalicious --features rayon --test solve -- --ignored --nocapture    # solver quality over seeds, about 70 s
cargo test --release -p mapalicious --features rayon --test detect_many -- --ignored --nocapture    # confident mistakes over made worlds, about 3 min
cargo test --release -p mapalicious --features rayon --test nets -- --ignored --nocapture    # Dymaxion against the Python over 10 seeds, about 40 s
cargo test --release -p mapalicious --features rayon --lib every_unfolding -- --ignored    # no net overlaps itself, about 45 s
cargo build --release --target wasm32-unknown-unknown -p mapalicious -p mapalicious-wasm -p mapalicious-wasm-searches
```

Web app (`web/`, no packages). The viewer needs no build; finding land and solving need `scripts/build-web.sh`, which needs the wasm32 target, `wasm-opt` and the `wasm-bindgen` version pinned in `crates/mapalicious-wasm/Cargo.toml`. Tests need Node 22 or later and Firefox:

```sh
scripts/build-web.sh                          # writes web/pkg/, not committed
python3 -m http.server -d web 8000            # then open http://localhost:8000
node --test 'web/tests/unit/*.test.mjs'
node --test --test-concurrency=1 web/tests/gpu.test.mjs web/tests/flow.test.mjs   # shaders, pictures and the page
node web/tests/quality.mjs                    # the browser's solver against the native one, 2 minutes
node web/tests/breakages.mjs                  # the tests catch every listed shader breakage
node web/tests/size.mjs [first|wasm]          # download size
MAPALICIOUS_WRITE_WEB=1 cargo test --workspace web   # rewrite web/table.bin, generated.*, projections/{generated.*,format.js}, tests/nets.json and tests/frames.json
```

`MAPALICIOUS_VK_DRIVER=FILE.json` picks the Vulkan driver, and `MAPALICIOUS_REQUIRE_GPU=1` makes a missing WebGPU browser an error instead of a skip. Don't edit the generated files by hand.

Mutation testing and scripts:

```sh
scripts/mutants-diff.sh [--allow-no-mutants] [BASE]   # changed lines, the usual case
scripts/mutants.sh [crate ...]                        # whole crates
python3 scripts/check_mutant_anchors.py [--fix]       # exclusions still match
uv run --no-project --with pytest==9.2.0 pytest scripts
git config core.hooksPath .githooks                   # enable the pre-commit hook
```

On `main` with no remote, `mutants-diff.sh` sees only uncommitted changes, so run it before committing or give it a BASE.

`mapalicious render world.png --orientation o.json -o map.png` draws PNG, JPEG and NetCDF input, and `mapalicious info FILE` says what a file holds and how to draw it. `mapalicious mask FILE -o land.png --preview overlay.png` makes a land mask from a mask, transparency, `--sea-level`, `--sea-color`, a NetCDF variable or, failing those, the look of the picture; when unsure it stops and writes only the preview. Ice counts as land unless it fades into the water; `--ice land|sea` overrules that. `mapalicious solve world.png -o o.json` finds land the same way and writes the orientation that `render` reads. The tetrahedral rectangle has two frames, classic (`sqrt(3)` by 1) and wide (2 by `sqrt(3)/2`, slid sideways): `solve --frame auto|classic|wide` (default `auto`) records the frame and slide in the file, which `render` and `measure` follow; without a file they take `--frame` and `--slide`. `solve` slides a wide frame to leave the least land near its two ends, cutting at most half a percent more of the border than the least any slide does. The map draws things much too large only near the four corners of the tetrahedron: `solve --max-missized N` sets the most missized land, in percent, and `--missized-scope local|global` says whether that is how much of the worst of those areas may be land (the default, 9) or how much of all the land may be missized (3). `solve --priority shapes|cuts` (default `shapes`) says what leads among answers within the limits: true shapes, or the fewest cuts across land. The limits still come first; the whole order of concerns is on `SearchOptions`. The page offers the same two choices beside its slider, numbered and defaulted by `web/ondemand/generated.js`. Of an answer and the same upside down, `solve` gives the one with north more nearly up over the land. `mapalicious measure [world.png --orientation o.json]` judges a map by Goldberg and Gott's six measures, over the globe and over the land; the solver does not use them. `render`, `solve` and `measure` take `--projection` (`tetra-rect` by default, `equal-earth`, `lambert`, `lambert-polar`, `winkel-tripel`, `butterfly`, `dymaxion`), and `render` and `solve` take `--all`; `render --transparent` leaves what is off the map clear.

The wasm build needs `rustup target add wasm32-unknown-unknown`.

## Planned architecture

- `crates/mapalicious`: geometry, land detection, solver, renderer. **No file I/O and no knowledge of file formats**; callers pass plain arrays.
- `crates/mapalicious-cli`: turns PNG, JPEG and NetCDF into those arrays. NetCDF is CLI-only.
- `crates/mapalicious-wasm`: thin wrapper over land detection, mending the mask, and the solver's search.
- `crates/mapalicious-wasm-searches`: the other six projections' searches, a second wasm file loaded only to run one, so that the first stays under its limit.
- `web/`: static HTML, JS and WGSL, with no framework or bundler. `web/ondemand/` is loaded only when finding land, solving or saving a picture, and must not import the viewer's modules. `web/projections/` holds the other six projections and the orientation file's reader, loaded when first wanted, under the same rule.
- `fixtures/`: committed reference data generated by the Python in `tools/reference/`.

Ideas that span these parts:

- **An orientation is a rotation applied last.** Each projection is one fixed inverse function, `plane point -> unit vector`, in a rest position. Dragging changes one shader uniform, and the solver only rotates a fixed set of sample points. The Dymaxion is the exception: it also stores a per-world net.
- **The inverse is implemented twice**, in Rust (`f64`) and WGSL (`f32`), and so is the score of one orientation. Unfolding a Dymaxion's net is also written in JS (`web/projections/net.js`), because the viewer has no wasm; `web/tests/nets.json` holds it to the Rust. So is the step from the wide frame's plane to the classic one's (`web/projections/frame.js`, for dragging), held by `web/tests/frames.json`. Nothing else should be: the search, limits, sample points and tables all come from Rust. A change to one needs the same change in the other; a parity test guards this.
- **The viewer must work without WebAssembly.** WebGPU draws and solves, with no WebGL2 fallback; wasm is loaded only to detect land or solve, where it runs the search. Nothing uses `SharedArrayBuffer`, so the page needs no special headers.
- **The solver is deterministic per target.** Each refinement chain's random stream comes from `(seed, chain index)`, so thread count must not affect results. Compare the CPU with a GPU by score, not exact quaternion.
- **Match the Python's geometry closely, but only its solver quality**, not its random numbers. The solver gives up a little shape for fewer cuts (`CUT_WEIGHT`), and far more of it under `--priority cuts` (`CUTS_FIRST`), which the Python does not, so compare them on tier and on `shape + 0.1 x cut`. The Python also weighs its samples wrongly (one over the area scale, and as many border places on a short side as on a long one), which the Rust does not, so score both sets of answers with the Rust's weights.
- **The Python is a starting point, not a standard.** Reach parity first, so that differences are understood, then improve on it where we can. Make each improvement a separate, deliberate change with a measurement showing it is better, and say which fixtures it no longer matches and what checks it instead. Don't copy a known flaw just to match.
- **Never guess silently.** Land detection reports a confidence and an overlay, and `solve` stops when confidence is low. NetCDF handling follows the file's metadata, allows overrides, and explains unsupported layouts instead of drawing them wrongly.

## Conventions

- Unit vectors are `(cos lat · sin lon, sin lat, cos lat · cos lon)`: **y is north**.
- Quaternions are `(w, x, y, z)`.
- Input images have north at the top and run from longitude -180 to 180.
- Plane coordinates have y pointing up. The tetrahedral rectangle is `0..sqrt(3)` by `0..1`. Its wide frame is `0..2` by `0..sqrt(3)/2`; the slide is `0..2`, and sliding by 1 is a half turn of the globe.
- Compare projected points as vectors, not longitudes, which are meaningless at the poles and jump at the antimeridian.
- Do not call the projection AuthaGraph in the crate, CLI or UI. Use "tetrahedral rectangle" and credit AuthaGraph as the inspiration.
- `Cargo.lock` is committed on purpose.

## Testing rules

- A phase is not done until its new code has tests and every surviving mutant is dealt with: a test for a real gap, or an exclusion with a one-line reason if it can't be caught or is trivial. A wrong sign or term in the arithmetic is never trivial.
- Run mutation tests once, at the end of a phase, over the changed lines; then only over the functions changed since. Not while building, and not on ideas that may be thrown away.
- Expected values come from the Python, a closed formula or a known fact, never from the Rust being tested.
- Break the code to confirm a new test fails. Keep tolerances as tight as the math allows.
- Exclude mutants one by one, never a whole file.
- Keep the default test run fast; mark long quality runs `#[ignore]`.
- Enforce clippy pedantic with only targetted exceptions.

## Reference data (`refs/`)

`refs/exoplasim-T42/` is about 4.8 GB, git-ignored, and present only on some machines. Tests that need it must skip when it is missing, and CI uses `fixtures/` instead. The key files are in `basemap/`: the input image, its true land mask, the published map to reproduce, and that map's orientation (`provenance.json`).

- `cargo-mutants` copies ignored folders by default, so `.cargo/mutants.toml` must set `gitignore = true` or each run copies all of `refs/`.
- In the reference `planet.nc`, the variable `land_mask` is **not** the land mask; `surface_class == 1` is.
