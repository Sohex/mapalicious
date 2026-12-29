# Execution plan: Rust + WebAssembly port

Turn the map code from the Vesper project into a standalone tool: give it an
equirectangular image of any world, and it works out where the land is, finds the
orientation that keeps land off the cuts and out of the distortion, then draws the
map. It ships as a Rust
library, a command-line tool, and a web page where you can drag the globe around
inside the projection.

**Source of the port:** Vesper `maps/projections.py` (last changed in `870d9b9d`)
and `maps/render_projections.py` (last changed in `a3a1ea85`). Function names
below refer to those files.

## Scope

**v1**

- All seven projections. The tetrahedral rectangle is built first, end to end, and
  the other six follow once it works (Phase 7).
- Input is a plain equirectangular image. Land and sea are detected from it, and
  the user can correct the result or supply a mask.
- The CLI also reads **NetCDF** (`.nc`) files on a latitude-longitude grid, for
  both the picture and the land mask. It must work with other people's files, not
  only Vesper's, so nothing about a file's names or layout is assumed. The web app
  takes images only.
- CLI for full-resolution output, web app for interactive use. Both read and
  write the same orientation file.
- Vesper and Earth as built-in demo worlds.

**Optional, after v1:** SVG export.

**Deferred:** `.nc` files stored per mesh region (see Deferred, near the end).

**Not being ported:** `build_basemap.py`, `frames.py`, `snapshot.py`. They are
Vesper's data pipeline and bookkeeping.

## Reference data

Everything the port is checked against is in `refs/exoplasim-T42/`. It is about
4.8 GB and git-ignored, so it exists only on the machine it was copied to.

| Path | What it is |
|---|---|
| `basemap/basemap_equirectangular.png` | **The main input**: Vesper unprojected, 5760x2880, no grid lines |
| `basemap/land_equirectangular.png` | Its true land mask, same size |
| `basemap/vesper_authagraph.png` | The published map, 4000x2309: what the port should reproduce |
| `basemap/provenance.json` | The published map's orientation and scores |
| `planet.nc`, `climatology/`, `vegetation/`, `hydrography/` | NetCDF test files in several layouts |
| `raw/`, `manifest.json`, `config/` | The original mesh and settings, needed only to rebuild the base map |

The base map was rebuilt with the original script from inputs matching the
published map's recorded hashes. Reprojecting it with the Python gives the
published map back: 0.004% of pixels differ, each by a single level.

CI has no access to `refs/`, so Phase 0 distils it into small files under
`fixtures/`, which are committed. Tests that need `refs/` skip when it is missing.

## Design decisions

The first three were checked numerically against the Python before writing this.

### 1. Orientation is a rotation applied last

The Python rebuilds the face vertices for each orientation. It doesn't have to:
projecting with the tetrahedron at rest and then rotating the result gives the
same answer (maximum difference 2e-14 over 400,000 points).

So there is one fixed function, `plane point -> unit vector`, and an orientation
is just a 3x3 matrix. Dragging the map changes one shader uniform, and the solver
only ever rotates a fixed set of sample points.

The other projections fit the same shape. The central meridian of Winkel tripel,
Equal Earth and the Lambert plates is a rotation about the polar axis, and so is
the butterfly's vertex longitude and choice of join. The Dymaxion is the one
exception: its **net** is chosen per world as well, so it needs that stored next to
the rotation.

### 2. The projection data is tiny, so it is compiled in

The shipped face mesh (`n = 16`, `area_weight = 0.5`) is 153 vertices with 3
weights each, and symmetry reduces those to 30 distinct groups. The rectangle
touches at most 6 lattice cells (two triangles each). Embed both as constants: no
cache file, no first-run optimisation (about 12 s in Python). The smooth map is worked out
from them at start-up, in about 5 ms.

### 3. 32-bit floats are enough for the shader

The complete inverse of the smooth map in WGSL `f32` is off by at most 6.1e-7 radians
(20,000 random points, AMD integrated graphics). One pixel of an 8192-wide source
image is 7.7e-4 radians. The CPU code uses `f64` anyway.

### 4. The browser uses WebGPU for both drawing and solving

Both jobs are the same small calculation done many times over, and one shader language
serves both. There is no WebGL2 fallback: a browser without WebGPU gets a message
saying so. WebAssembly runs land detection and the solver's search, and is loaded only when
someone wants one of them. The viewer must work without it.

A rough trial on a small integrated GPU (Radeon 610M, Firefox 162, the Vesper mask)
is what settled this:

| | Measured |
|---|---|
| Scoring 40,000 orientations | 0.35 s; 0.2 s with an approximate mask lookup |
| Scoring the same in plain JavaScript, one thread | about 30 s, from a run of 1,000 |
| A whole solve | 2.7 s, most of it probably waiting for Firefox to notice finished work |
| One 1920x1080 frame of the smooth map, no graticule | 2.4 ms |

Scored exactly, four solves had a shape excess of 0.292 to 0.295, against 0.293 to 0.296
for the Python's ten, and were in its usual limit tier. Lessons from it:

- Firefox reports finished work only about every 100 ms, so send work in a few large
  batches: 25 rounds of refinement cost about 2.5 s in waiting alone;
- the approximate lookup (an octahedral copy of the mask) put the cut off by up to 0.009,
  so finish with an exact score;
- keep each batch short, because the same GPU draws the user's desktop.

No `wgpu` in the web build: the page calls WebGPU itself, and `wgpu` would dwarf the
rest of the download.

**One solver, two scorers.** The aim is the least code that exists twice and can drift.
The search is Rust everywhere: random orientations, refinement, limits and the final
choice. It hands batches of orientations to a scorer, which is Rust on the CPU for the
CLI and WGSL in the browser, where the search runs as wasm. The browser's finalists
are scored again by the Rust, so what it reports is exact.

That leaves two things written twice, each held by a parity test:

- the inverse projection, for drawing (Phase 5);
- the score of one orientation: rotate, look up the mask, add up (Phase 6).

Everything they work from comes out of Rust: sample points, weights, limits and
the table of control points. The graticule and colour sampling are also in both
renderers, and are compared by drawing the same map.

The CLI could take the WGSL scorer too, through `wgpu`, as an optional extra. That would
add a path and not remove one, since the CPU is the fallback and the reference, so
only do it if solving on the CPU proves too slow.

### 5. Plain static hosting

The page needs no `SharedArrayBuffer`, and so no cross-origin isolation headers. The
wasm runs in one Web Worker so that the page stays responsive. WebGPU is only
available over HTTPS or from localhost.

### 6. Match the Python's quality, not its random numbers

Reproducing NumPy's generator is not worth it. The geometry must match the Python
closely; the solver must find orientations at least as good. Each refinement
chain gets its own random stream derived from `(seed, chain index)`, so the
answer does not depend on how many threads ran.

That guarantee holds on the CPU. GPUs differ in the last bits from one another and from
the CPU, and the browser refines in batches, so compare those by score, not by exact
quaternion.

### 7. Land detection proposes, the user confirms

The solver only needs to know land from sea, but a plain image doesn't say. A
quick test on the unprojected Vesper map, against its true land mask and weighted by
real area, shows what to expect:

| Rule | Area correct | Land missed | Sea called land |
|---|---|---|---|
| Blue is sea | 94.4% | 0.8% | 9.2% |
| Blue or pale bluish is sea, then remove specks | 97.6% | 2.6% | 2.2% |

Most of the first rule's error is **sea ice**, and it can't be fully solved by
colour: 7% of the pale bluish area really is land. The thresholds were also tuned by
hand on this one map, so treat 97.6% as encouraging and not as a general result.

So detection always produces an overlay, a confidence and an easy way to fix it,
and never silently feeds a poor mask to the solver. An exact mask isn't needed:
what counts is whether the solver still picks a good orientation.

### 8. The name

Don't call it AuthaGraph in the crate, CLI or UI. It is not Narukawa's
projection, whose subdivision is unpublished. Use "tetrahedral rectangle" and
credit AuthaGraph as the inspiration, as the Python docs already do.

## Layout

```
Cargo.toml                 workspace
crates/
  mapalicious/             library: geometry, land detection, solver,
                           renderer. No file I/O
  mapalicious-cli/         the `mapalicious` binary
  mapalicious-wasm/        thin wasm-bindgen wrapper: detection and the solver's search
  mapalicious-wasm-searches/  the same for the other projections' searches
web/                       static HTML, JS and WGSL. No framework or bundler
fixtures/                  reference data produced by the Python
tools/reference/           the original Python, trimmed, plus the fixture script
scripts/                   mutation testing helpers (see Testing)
.cargo/mutants.toml        mutation testing config
```

Dependencies, kept short on purpose:

| Crate | Where | For |
|---|---|---|
| `rayon` | library, optional feature, and CLI | native threads; off for wasm |
| `image` | CLI only | PNG and JPEG |
| `netcdf-reader` | CLI only, `netcdf` feature, on by default | NetCDF 3 and 4 |
| `clap`, `serde`, `serde_json`, `toml` | CLI only | arguments, orientation file, input config |
| `wasm-bindgen` | wasm crate only | JS bindings; no `web-sys` |
| `proptest`, `assert_cmd`, `peak_alloc` | tests only | property tests, running the CLI, memory limits |

`netcdf-reader` is pure Rust, so release binaries need no C libraries. It was tried
on seven variables from four files in `refs/`, classic and NetCDF-4, and matched
Python's `netCDF4` on every one. If it falls short later, the `netcdf` crate wraps
the official C library.

The library never sees a file format. The CLI turns any input into plain arrays
first.

### Core API

```rust
pub struct Orientation(/* unit quaternion, w x y z */);

pub trait Projection: Sync {
    fn extent(&self) -> Extent;
    /// Plane point to unit vector in the rest position. None if off the map.
    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]>;
}
pub struct TetraRect { /* mesh constants */ } // the first implementation

pub struct LandMask { /* bit-packed, equirectangular */ }

pub struct Detection {
    pub mask: LandMask,
    pub confidence: f64,
    pub doubt: Option<Doubt>, // what weighs most against the mask
    pub groups: Vec<ColourGroup>, // so a UI can flip one between land and sea
}
pub fn detect_land(image: &Image, options: &DetectOptions) -> Detection;

pub struct Score { pub cut: f64, pub shape_excess: f64, pub misscaled: f64 }

pub struct Samples { /* border and interior points and what each counts for */ }
pub struct Solver<'a> { /* mask, samples, fast land lookup */ }
impl Solver<'_> {
    pub fn score(&self, q: Orientation) -> Score;
    /// `ceilings`: the cost each has to beat, so that hopeless ones stop early.
    pub fn score_batch(&self, batch: &[Orientation], ceilings: &[f64]) -> Vec<Score>;
    pub fn solve(&self, options: SearchOptions, judge: &Samples, progress: impl FnMut(f64))
        -> Result<Solution, SolveError>;
}

/// The search alone: it asks for batches of scores and never waits, so a shader can
/// supply them. `Solver::solve` drives it on the CPU. Dropping it cancels.
pub struct Search { /* .. */ }
impl Search {
    pub fn next_batch(&mut self) -> Option<&[Orientation]>;
    pub fn supply(&mut self, scores: &[Score]);
    pub fn finish(self, judge: &Solver) -> Option<Solution>; // a solver on Samples::dense
}
```

### Conventions to preserve

- Unit vectors are `(cos lat · sin lon, sin lat, cos lat · cos lon)`: **y is
  north**.
- Quaternions are `(w, x, y, z)`.
- Input images have north at the top and run from longitude -180 to 180. Offer
  `--center-lon` for images centred elsewhere.
- Plane coordinates have y pointing up. The tetrahedral rectangle is `0..sqrt(3)`
  by `0..1`.

### Orientation file

```json
{ "version": 1, "projection": "tetra-rect", "mesh": "n16-w0.5-smooth",
  "quaternion": [1.0, 0.0, 0.0, 0.0],
  "score": { "cut": 0.0, "shape_excess": 0.0, "misscaled": 0.0 } }
```

`score` depends on the projection. The Dymaxion adds a `net` field holding the
unfolding tree and page rotation.

The web app also puts the quaternion in the URL hash, so a view can be linked to.

## Testing

Tests are part of each phase, not a later clean-up. **A phase is not done until its
new code has tests and every surviving mutant is dealt with** (see The gate).

### Kinds of test

| Kind | Covers |
|---|---|
| **Reference** | Geometry, scoring and rendering against `fixtures/` |
| **Property** (`proptest`) | Rules that hold for any input, listed below |
| **Unit** | Edge cases and errors: poles, antimeridian, points on cell edges, empty or full masks, corrupt files |
| **Command line** (`assert_cmd`) | Exit codes, messages, and files written |
| **Shader parity** | WGSL against Rust, in a headless browser |
| **Local only** | Full-size Vesper, using `refs/`; skipped when it is missing |

Properties worth testing:

- every projected point is a unit vector, and every point in the rectangle maps
  somewhere;
- crossing a cell or sub-triangle edge never causes a jump;
- rotating by an orientation and then its inverse gives back the start;
- turning the world and the orientation together leaves the solver's score
  unchanged, within the mask's resolution;
- shifting an image's starting longitude, or flipping a grid's latitude order,
  gives the same map;
- results don't depend on thread count or tile size;
- no input file, however damaged, causes a panic.

Rules for writing them:

- **Check against something independent.** The expected values come from the Python,
  a closed formula or a known fact, never from the Rust being tested.
- **See it fail first.** Break the code and confirm the test notices.
- **Keep tolerances as tight as the maths allows.** A loose tolerance is how a wrong
  sign or a dropped term survives.

### Mutation testing

`cargo-mutants` makes small breakages in the code and reports any that no test
catches. It suits this project, which is mostly arithmetic where a wrong sign can
still give a believable map. It shows that tests notice changes; it can't show that
the original formula was right. That is what the reference tests are for.

The tooling follows the setup in `musefs`:

| File | From musefs | Purpose |
|---|---|---|
| `scripts/mutants.sh` | adapt | Run a whole crate: `scripts/mutants.sh mapalicious`. Keep `MUTANTS_LIST`, `MUTANTS_CANARY`, `MUTANTS_SHARD` and `MUTANTS_TMP`, and the check that scratch space is outside the repo |
| `scripts/mutants-diff.sh` | new | One command for the usual case, mutating only the lines a branch changed. Fails if the diff is unexpectedly empty, since an empty diff passes silently |
| `scripts/check_mutant_anchors.py` and its tests | copy | Checks that every exclusion still matches exactly what it was written for, with `--fix` |
| `.cargo/mutants.toml` | same style | Every exclusion has a comment explaining it, and a `# guard:` tag where needed |
| `.github/workflows/mutants.yml` | adapt | On pull requests, changed lines only, about 50 mutants per shard. Weekly, everything |
| `.githooks/pre-commit` | adapt | Runs the exclusion check when relevant files are staged |

Settings specific to this project:

- [x] **Set `gitignore = true` in `.cargo/mutants.toml`.** `cargo-mutants` copies the
      source tree for its builds and, by default, includes ignored folders. That
      would copy all of `refs/`, 4.8 GB. Checked with version 27.1.0: the setting
      stops it.
- [x] Add a `mutants` build profile with optimisation on, and select it with
      `profile = "mutants"`. The numeric tests are slow without it.
- [ ] Keep the default test run fast: small images and a few hundred solver trials.
      Mark the long quality runs `#[ignore]`, and run them in CI separately.
- [ ] In scope: `mapalicious`, and the CLI's NetCDF, colour and argument-handling
      code. Out of scope: `main.rs`, the wasm wrapper and constant tables, which the
      reference tests cover as a whole.
- [ ] Some mutants can't be caught, such as `<` becoming `<=` where the two sides of
      an edge agree. Exclude those one by one with a reason. Never
      exclude a whole file to get past them.
- [ ] Some mutants will loop forever or eat memory. Cap memory on full local runs, as
      the `musefs` notes describe.

`cargo-mutants` can't see the WGSL or JavaScript. For the shader, keep a short list
of deliberate breakages (a flipped sign, a swapped index, a missing clamp) and a
script that confirms the parity test catches each one.

**When to run it.** It takes hours of CPU and mostly finds gaps in tests, not bugs: 2 to 3%
of mutants survived in Phases 7a and 7b. Comparing with the Python, scoring results a second
way and looking at the pictures find more. So:

- while building a phase, run the normal tests only;
- at the end of a phase, run it once over the changed lines, then again only over the
  functions changed to deal with survivors;
- while trying out ideas, such as the candidate maps in Phase 8a, don't run it. Run it on the
  one that is kept;
- before release, run everything once, on a quiet machine.

**The gate:** every survivor is looked at, in changed lines at the end of a phase or on a pull
request, and in all in-scope code at release. A real gap gets a test. One that can't be
caught, or is too trivial to deserve a test (the wording of a title, `<` for `<=` where it
changes nothing that matters), is excluded on its own in `.cargo/mutants.toml` with a one-line reason. A
wrong sign or term in the arithmetic is never trivial.

## Phases

Each phase ends with something that runs. Phases 3 (land detection) and 5 (viewer)
can be built alongside the solver, since the solver can be tested with known masks.

Every "Done when" below also includes the gate from Testing: new code has tests, and
every surviving mutant in it has been dealt with.

### Phase 0: Reference data

Do this before writing any Rust. It is the only thing that proves the port right.

- [x] Copy the needed Python into `tools/reference/`, without the `frames`
      dependency.
- [x] Write a script that produces, with a fixed seed:
  - the 153x3 face weights, as `f64`;
  - 10,000 plane points and their unit vectors, including points on cell edges,
    sub-triangle edges, the border, and near the four pinch points;
  - the solver's border and interior sample points with their weights, and
    `metrics()` for 100 orientations on a test mask;
  - the solver's final result and score on each test mask;
  - 1000-wide renders of a synthetic test image, with and without graticule.
- [x] Do the same points-and-vectors fixtures, renders and chosen orientations for
      the other six projections now, while the Python is at hand.
- [x] Collect test worlds, each with a **true land mask**:
  - Vesper, from `refs/exoplasim-T42/basemap/`;
  - Earth, as satellite imagery (NASA Blue Marble) and as Natural Earth's shaded
    map, both public domain, with Natural Earth's land polygons;
  - synthetic worlds in styles that will be hard to detect: flat political
    colours, sepia parchment, a greyscale height map, a map with labels and grid
    lines.
- [x] Get Vesper as an equirectangular image, with its true land mask. Both are in
      `refs/exoplasim-T42/basemap/`.
- [x] Commit reduced-size copies of those two for tests and the web demo.
- [x] Commit a few small `.nc` files covering the layouts listed in Phase 2. Include
      some **not made by Vesper**, cut down from public datasets with licences that
      allow it, such as a reanalysis land-sea mask and a global elevation grid.
- [x] Set up the workspace, plus CI running `fmt`, `clippy`, tests and a wasm
      build. The `wasm32-unknown-unknown` target needs installing first:
      `rustup target add wasm32-unknown-unknown`.
- [x] Bring in the mutation testing scripts, config, workflow and hook described
      under Testing, so Phase 1 starts with them working.

**Done when** one command regenerates the fixtures identically, and
`scripts/mutants-diff.sh` runs on a trivial change without copying `refs/`.

### Phase 1: Geometry of the tetrahedral rectangle

- [x] The `Projection` trait, with `TetraRect` as its first implementation.
- [x] Lattice cell lookup. The Python develops a table of cells (`_build_table`), but
      none is needed: the parity of a lattice point's two coordinates says which
      tetrahedron vertex it is. A test develops the lattice by walking across shared
      edges and confirms the rule, and the fixture table agrees.
- [x] Sub-triangle lookup and interpolation. The subdivided faces form one finer
      lattice that repeats every two faces, so a single table of sphere points,
      wrapped, serves the whole plane. It has no special case at grid vertices, and in
      the shader it can be a repeating texture.
- [x] Quaternion to matrix; vector to and from longitude and latitude.

**Done when**

- every tetrahedral fixture point matches to 1e-9. Compare **vectors**, not longitudes, which
  are meaningless at the poles and jump at the antimeridian;
- a property test finds no jump across interior cell or sub-triangle edges;
- uniform points in the rectangle cover the sphere exactly once.

### Phase 2: Renderer and CLI

- [x] Bilinear sampling with longitude wrap (`BaseMap.sample`), 2x supersampling,
      graticule and outline.
- [x] Render in small square tiles across threads, holding only the source image, the
      output, one tile per thread, and an averaged copy when the source is shrunk. Each
      tile overlaps its neighbours by enough samples for the graticule's derivatives and
      the erosion of the map's edge, so the picture never depends on tile size.
- [x] `mapalicious render world.png --orientation o.json --width 4000 -o map.png`
- [x] After parity passes, fix what the Python gets wrong, in both the Rust and the
      reference Python so that each still checks the other:
  - the antimeridian line is mostly missing, because the longitude gradient is
    halved before it is wrapped and then reads as a seam;
  - colours are truncated instead of rounded, which darkens the map by about 0.4 of
    a level.
  - the 20-degrees-a-sample rule for cuts depends on image size and erases lines near
    the poles. A cut is now a step far longer than its neighbour on the sphere.
- [x] After parity passes, add proper filtering for small outputs. The Python
      takes only 2x2 samples per pixel, so a thumbnail of a large map will alias.

- [x] Smooth the tetrahedral rectangle itself. The Python stretches each small triangle
      separately, so every line on the globe, coastlines included, bent where it
      crossed a triangle's side. Now the mesh map is averaged over a small disc that
      shrinks towards the four vertices, tabulated at 128 to a side, and drawn with a
      box spline; `fixtures/README.md` has the recipe. The sharpest turn over 4 pixels
      at 8000 wide, away from the vertices, fell from 67 degrees to 1. Mean anisotropy
      went from 1.301 to 1.278, the grossly mis-scaled share from 5.9% to 6.4%, and
      `inverse` from about 15 ns to 35. The reference Python has the same map, and
      only a test-only copy of the old one still reproduces the published picture.
- [x] Use less memory on very large sources. Drawing in small square tiles, and averaging
      the source in place, a 21600x10800 picture drawn 4000 wide peaks at about 730 MiB
      on any number of threads, nearly all of it the source, and takes 2.4 s on 32
      threads and 10 s on 4. Fewer samples from a source shrunk first would be faster
      still, but would change the picture.
- [x] Thinner graticule lines on maps under 1000 pixels wide, by the square root of
      the width.

NetCDF input, wherever the CLI takes an image. Files vary a lot, so the rule is:
**read what the file says about itself, let the user override any of it, and never
guess silently.** Most tools follow the CF conventions, which define how a file
describes its axes, units, missing values and packing.

Finding things:

- [x] `mapalicious info world.nc` lists the variables with their sizes, units and
      descriptions, says which can be drawn, and suggests the options to use.
- [x] `--var NAME` picks the variable and `--at time=3` a slice of any extra
      dimension. If a choice is needed and missing, list the options and stop.
- [x] Find the axes from CF metadata, then by common names (`lat`, `latitude`, `y`
      and so on). Some of the reference files give their latitudes no units.
      `--lat-var` and `--lon-var` override both.
- [x] `--input-config world.toml` saves these choices, so a set of files made the same
      way needs setting up once.

Reading correctly:

- [x] Use the real coordinates: longitudes starting anywhere, latitudes in either
      order, and uneven (Gaussian) spacing. The reference files alone include two
      starting longitudes and uneven latitudes. Treating a grid as a plain image
      shifts or bends the map.
- [x] Accept latitude and longitude in either dimension order.
- [x] Apply `scale_factor`, `add_offset`, `_FillValue` and `missing_value`.
- [x] Show missing values as background, not as zero.
- [x] A grid that doesn't cover the whole globe still draws, with the rest as
      background and a warning. The solver should warn too (Phase 4).

Drawing:

- [x] `--colormap NAME` and `--range MIN,MAX` turn numbers into colour. Blend
      between cells for continuous data and never for categories, where halfway
      between class 1 and class 3 is not class 2. A variable is categories if it has
      `flag_values`, or no units and at most 32 distinct whole numbers;
      `--values` overrides that.

Choices the samples in `fixtures/netcdf/` already assume (change them together):

- `--at` counts from 0;
- a grid with no coordinate variables is refused, not assumed to cover the globe;
- a truncated file is an error. The netCDF C library opens a cut-short classic file
  and returns zeros for the rest, so check the length;
- a `land_area_fraction` in percent is land at 50 and above, and two variables that
  both claim by `standard_name` to be land are ambiguous.

Not supported in v1, but **recognised and explained** instead of drawn wrongly:
curved grids with two-dimensional latitudes and longitudes, rotated poles, and
per-region mesh files. The message should suggest regridding first, with a tool such
as CDO.

**Done when**

- the output matches the Python fixtures to within 2 levels per channel anywhere
  and 0.1 on average;
- the full-size Vesper base map, with the orientation in `provenance.json`,
  drawn with a test-only copy of the unsmoothed map,
  matches `vesper_authagraph.png` to within one level everywhere but beside the
  antimeridian and poles, where the published lines were wrong (local only). Before
  those fixes the port reproduced it exactly;
- the same field saved in every supported layout draws the same map;
- the files not made by Vesper draw correctly, and each unsupported kind gives its
  own clear message.

### Phase 3: Land and sea detection

Where the mask comes from, in order:

1. a mask, if given, as an image or as a NetCDF variable (below);
2. transparency, if the image has a meaningful alpha channel;
3. `--sea-level N`, for greyscale height maps;
4. `--sea-color`, if the user names one;
5. automatic detection.

For NetCDF, **which variable means land, and which of its values, are both
configurable**. The mask can come from the same file as the picture or another one.

- [x] `--land-file`, `--land-var NAME` and `--land-when TEST`, where the test is a
      comparison or a list. These cover the usual ways files store it:

  | File stores | Options |
  |---|---|
  | Classes, as Vesper does | `--land-var surface_class --land-when "== 1"` |
  | Several land classes | `--land-var cover --land-when "in 1,2,5"` |
  | Land fraction, 0 to 1 | `--land-var lsm --land-when ">= 0.5"` |
  | Elevation | `--land-var z --land-when "> 0"` |
  | An ocean mask | `--land-var ocean --land-when "== 0"` |

- [x] The same keys work in `--input-config`.
- [x] With no `--land-var`, use a variable only if its CF `standard_name` says it is
      land (`land_binary_mask` or `land_area_fraction`) and there is just one. Print
      which was used. Otherwise list likely candidates and stop.
- [x] Never choose on an ordinary name alone. `planet.nc` has a variable called
      `land_mask` whose own description says it is not the land mask, and that
      `surface_class` is.
- [x] Always print the resulting land fraction, and warn if it is near 0% or 100%,
      which usually means the test is backwards or wrong.

Settled while building the explicit sources:

- a mask picture is grey and opaque, white for land, with at most 5% of its pixels away
  from black and white; anything else is refused with advice;
- transparency is meant if at least 5% of the globe is clear, 1% solid and at most 2%
  between; `--ignore-alpha` sets it aside;
- `--sea-level` compares the file's own levels, up to 65535 in a 16-bit picture;
- missing cells, and places a regional grid does not reach, are sea, and the output says
  so. A field missing over land, such as sea-surface temperature, therefore needs
  another land variable;
- explicit masks are used as given, lakes included.

Automatic detection:

- [x] Shrink to at most 2048 wide and sort colours into a 32-step RGB cube, weighting
      pixels by true area. Label each cell sea, land or **unsure** in Oklab: blue is
      sea, grey and pale are unsure, and where the sea is one flat colour only that is
      sea.
- [x] Remove thin lines and labels, then settle unsure areas region by region from what
      they border and how gently the colour changes there. This is where sea ice and
      polar land get separated.
- [x] Remove boxes and specks, and count small enclosed water as land, since tearing a
      map through a lake is as bad as tearing it through the shore. Regions join across
      the antimeridian and at the poles.
- [x] Confidence: the worst of a set of named warning signs (`Doubt`), 0 to 1. A mask is
      used unasked from 0.6 (`CONFIDENT`).
- [x] Up to 10 groups of like colour, for a person to flip.
- [x] Ice is land unless it fades into the water. `--ice land|sea`, or a choice in the page,
      overrules that. Invert swaps the choice.
- [x] Teal is water only where it behaves like water; see "Finding a sea that isn't blue".
- [x] `mapalicious mask world.png -o land.png --preview overlay.png`. Below the limit it
      writes only the overlay and stops, unless given `--accept-low-confidence`.
- [x] `solve` detects automatically when given no mask, and prints the land
      fraction and confidence. Below a confidence limit it stops and explains the
      options above, writing the overlay if given `--preview`.

How it does at the working size, weighted by area:

| World | Correct | Confidence |
|---|---|---|
| Vesper | 97.5% | 0.73, used |
| Earth, Blue Marble | 98.8% | 0.88, used |
| Earth, Natural Earth (held out) | 98.3% | 0.57, stops |
| Political | 99.7% | 0.81, used |
| Labelled (held out) | 98.7% | 0.41, stops |
| Parchment; height map (held out) | 29%; 34% | 0, stops |

What that leaves:

- on 1,488 generated worlds, 475 were used, 6 of them just short of 95% (the worst
  94.5%). The rule below is met by the test worlds, not strictly by these;
- it is cautious: nearly half of the right masks among them were refused;
- 32 more pictures were kept from whoever wrote the detector. Two of them were used and
  wrong, both with **blue land and a tan sea**, which comes out exactly inverted. No
  colour rule can know this, so the overlay must always be easy to see and to invert;
- grey, white, black, green, cream and red seas are refused, not solved;
- Vesper at 1024 wide is 96.4% right, under the 97% asked of the working size.

**Done when**

- at least 97% of the globe's area is correct on Vesper and both Earth images;
- the Earth mask counts the Antarctic ice shelves (about 0.3% of the globe) as sea,
  because Natural Earth's land polygons leave them out, though both pictures paint
  them white. Calling them land isn't a detection fault;
- on every test world, detection is either at least 95% correct or reports low
  confidence. Confidently wrong is the one unacceptable result;
- once Phase 4 exists: solving with the detected mask, then scoring with the
  **true** one, lands in the same limit tier as solving with the true mask, with
  `shape_excess` no more than 0.02 worse. So it does for Vesper, Blue Marble and Natural
  Earth, though `solve` still refuses the last unless told to accept it.

### Phase 4: Solver

- [x] Distortion field and sample points, computed once. The interior samples are an even
      110x64 grid, not the Python's 7,000 random picks.
- [x] `score`, then random search (40,000 trials), then refinement of the best 32, then
      selection. The search hands out batches and is given scores, so a shader can supply
      them. Refinement is 10 rounds of 128 tries for each of the 32: from 8 to 30 rounds,
      and 14 times the effort, made no difference over 0.0008 in shape.
- [x] The Python's selection rule: the best shape among results that meet the cut and
      mis-scaling limits, loosening the limits in two steps if nothing qualifies.
- [x] Threads via `rayon`; random streams come from (seed, purpose, index).
- [x] `mapalicious solve world.png -o orientation.json`, with `--mask` optional.
      Takes `.nc` files too.
- [x] Masks with under 0.1% land or sea are refused.
- [x] Look land up from the vector without `atan2` or `asin`. An exact lookup turned out as
      fast as a cube map copy, which put finalists up to 0.006 over the cut limit.
- [x] Score the cut first, and stop there if it alone rules an orientation out. Nothing is
      lost by this, so scoring on fewer samples first was not tried.
- [x] **Judge the answer on points the search did not use.** A search tunes itself to its
      samples, so its score on them flatters it, in the Python too: results given as within
      3% mis-scaled were nearer 3.3%. The search now aims for 2.5%, and the 32 finalists
      are scored, chosen and reported on every cell of the distortion grid and 16,000
      border points (`Samples::dense`), in Rust only. On fresh points over 10 seeds every
      world but Vesper is now truly within the usual limits, and all 60 reported tiers
      were true. This costs 0.0032 in shape on `synth-height`, which was over the limit
      before, and under 0.0006 elsewhere.

Vesper solves in 0.5 s on 16 threads and 7.6 s on one, on a busy machine; the Python took
28 s.

**Done when**

- `score` matches the 100 fixture orientations to 1e-3 using the fixture samples
  (points on a pixel boundary may round differently);
- across 10 seeds on each test world, the median result is at least as good as
  the Python's, in the same limit tier. Judge this on points neither searched with. The
  fixture samples are one random draw, on which either side can look up to 0.002 better
  by luck. On 150,000 fresh points the median shapes are within 0.0002 of each other on
  all six masks, in the same tiers. The test allows 0.0005 on every grid point and 0.002
  on the fixture samples, and lets a strictly better tier excuse a worse shape;
- 1 thread and 32 threads give identical results.

### Phase 5: Web viewer

No WebAssembly yet.

- [x] WGSL inverse: the 256x256 table of control points in a texture. The table and every
      number the shader shares with the Rust are written by a Rust test
      (`crates/mapalicious/src/web.rs`) into `web/table.bin` and `web/generated.*`, which
      are committed; `cargo test` fails if they are stale. The table holds one copy of
      what symmetry repeats and is 2.3 KB compressed.
- [x] Load an image by drop or file picker, decoded by the browser. Downscale if
      it exceeds the GPU's texture limit, and say so. Open and save orientation files.
- [x] Drag to rotate so the grabbed point follows the cursor; wheel or pinch to
      zoom; touch and keyboard support. Dragging looks points up in a grid that the same
      WGSL works out once at the start, so there is no third inverse.
- [x] Past the map's edge, its repeats are shown faded.
- [x] Graticule in the shader, using the same distance-over-gradient method.
- [x] Choose the texture detail level from the change in the **unit vector**.
      Automatic derivatives of longitude blow up at the antimeridian and draw a
      visible seam. The levels are averaged along each row by latitude, for the poles.
- [x] Redraw only when something changes, so an idle page uses no power.
- [ ] Meet the download target. It is the first TCP window: 10 segments, 14,600 bytes, so
      that the whole viewer arrives in the server's first burst. That means one
      self-contained page, compressed as a whole, of at most 13,200 bytes to leave room
      for headers. The 18.2 KB measured now is separate files added up, which also take
      several round trips. Joined into one page by a rough script it is 16.4 KB, or
      13.2 to 13.3 KB without comments and indentation, so within reach of a small build
      script. What is loaded on demand does not count towards it.
- [ ] Try it in Chrome and Safari, on a real phone, and with a screen reader. Only
      Firefox on Linux has been tried. The CI jobs have not run on GitHub yet.

Measured: vectors within 4.5e-6 of the fixtures, on an AMD GPU and on lavapipe; a frame at
1920x1080 with the graticule takes 8.9 ms on a Radeon 610M, 9.4 ms zoomed in on a vertex.
Still written twice, each with a test holding the two together: the inverse, the graticule
and sampling, the orientation file parser, and unpacking the table (whose Rust side is only
a test). The Rust's rules for lines beside a cut are not in the shader, since this
projection has none; Phase 7 will need them.

**Done when**

- a headless browser test computes the tetrahedral fixture points' vectors in a compute
  shader and they match the Rust to 1e-5. CI has no GPU, so it uses a software Vulkan
  driver;
- pictures drawn by the page match those of `mapalicious render`;
- the parity test catches every breakage on the shader list (`web/tests/breakages.mjs`, 45);
- dragging holds 60 fps at 1920x1080 on integrated graphics.

### Phase 6: Detection and solver in the browser

- [x] Wasm wrapper exposing land detection, mending the mask and Phase 4's search, run in a
      worker. Built for speed by `scripts/build-web.sh` into `web/pkg/`, which is not
      committed: deploying must build it and serve `.wasm` as `application/wasm`.
- [x] The scorer in WGSL, a compute shader that takes a batch of orientations. Its sample
      points and weights come from the Rust, and the Rust judges the finalists on
      `Samples::dense`.
- [x] Progress and cancel. Animate the map to the answer.
- [x] Detect land when asked for the best view, and show it as an overlay before anything
      else happens. To fix it: click a colour group to flip it, click a single region to
      flip only that, invert the lot, undo, or upload a mask. Below the confidence limit
      it asks for a check before solving.
- [x] PNG export, drawn in tiles, at 2000, 4000 or 8000 wide. Very large output is the
      CLI's job.
- [x] Everything here is loaded on demand from `web/ondemand/`, which imports nothing of
      the viewer's, and all its addresses are in `start.js`. It adds 0.6 KB to the first
      download.

Measured on a Radeon 610M in Firefox: detection 0.5 to 0.6 s, a solve 1.8 s (1.4 s scoring in
12 batches, 0.3 s judging). Over 10 seeds on each world the median shape is within 0.00001
of the native solver's, in the same tier. The wasm and its script are 63 KB.

- [ ] Detection takes 1.1 s on a picture 16384 wide.
- [ ] How the land tint is drawn is written twice without a test holding the two together
      (`overlay.wgsl`, `preview.rs`).

**Done when**

- the shader's scores match the 100 fixture orientations to 2e-3 (they are within 7.5e-4;
  points on a pixel boundary round differently);
- across 10 seeds on each test world, its median result, scored exactly, is at least as
  good as the native solver's, in the same limit tier (`web/tests/quality.mjs`);
- someone can drop in an Earth map, check the detected land, solve, and export a map
  without reading instructions.

### Phase 6b: Goldberg and Gott's six measures

A library module for judging maps, not a control in the page. The solver scores shape,
area and cuts in its own way; Goldberg and Gott (2007) also measure **flexion** (how much
great circles bend), **skewness** (how unevenly they are spaced along their length) and
**distance** error.

- [x] All six for any `Projection`, by their definitions, needing only the inverse. Along a
      great circle the globe's vector satisfies `V'' = -V`, which gives the plane curve's
      second derivative from those of `V`. A projection also says where its cuts are
      (`Cuts`).
- [x] Two versions: over the whole globe, which does not depend on orientation and compares
      projections with one another; and over land only, with distances between pairs of
      points on land, which does and compares orientations.
- [x] `mapalicious measure` prints both. `solve` and `render` are unchanged.

| | Isotropy | Area | Flexion | Skewness | Distance | Cuts |
|---|---|---|---|---|---|---|
| Equirectangular, published | 0.51 | 0.41 | 0.64 | 0.60 | 0.449 | 0.25 |
| Equirectangular, exact | 0.521 | 0.421 | 0.637 | 0.637 | 0.449 | 0.25 |
| Tetrahedral rectangle | 0.254 | 0.262 | 0.533 | 0.279 | 0.396 | 0.5 |
| Vesper's land, as published | 0.250 | 0.156 | 0.350 | 0.193 | 0.411 | 0.224 |

About the paper (arXiv astro-ph/0608501):

- Its numbers come from 30,000 random points, which is noisy, most of all for skewness. In
  4,000 repeats of its method, skewness came out at 0.60 or less about 3% of the time.
- Its distance formula (eq. 57) gives its published numbers only with the mean taken off.
- Its skewness for Lambert's azimuthal map, 2.1, looks like a mistake: the exact value is
  0.648.

**The solver needs no term for flexion, skewness or distance.** Against hundreds of
orientations with nearly as good a shape, flexion and skewness had at most 6% to gain. The
large gains in distance, up to half, came with far fewer cuts through land: Phase 6c.

### Phase 6c: Fewer cuts for nearly the same shape

The solver treats cuts as a limit (11% of the border on land) and does nothing to go below
it. Often it could, for almost nothing. A separate search for the fewest cuts with shape at
most 1% worse, and no more mis-scaled than the limit allows, found:

| World | Cut now | Cut possible | Shape now | Shape then |
|---|---|---|---|---|
| Earth | 0.083 | 0.008 | 0.2679 | 0.2700 |
| synth-labelled | 0.104 | 0.038 | 0.2805 | 0.2812 |
| synth-political | 0.099 | 0.072 | 0.2619 | 0.2621 |
| Vesper, synth-height, synth-parchment | 0.09 to 0.12 | no better found | | |

- [x] Trade a little shape for fewer cuts, in the shared Rust search: both the search and the
      final choice go by `shape + 0.1 x cut`, within the same limit tiers. Changing only the
      final choice was not enough, since the finalists often held none with few cuts. The
      shader did not change.
- [x] Weight chosen over ten seeds on each world. At 0.07 synth-political keeps most of its
      cuts (0.084); at 0.12 it pays 2.9% of shape.
- [x] The cost and choice are still the Python's but for the cut. Over ten seeds, shape may
      be up to 1.5% worse than the Python's, the cut and the tier no worse, and shape and
      cut together no worse.

Medians over ten seeds; no seed is in a worse tier:

| World | Cut | Shape | Mis-scaled |
|---|---|---|---|
| Earth | 0.079 -> 0.009 | 0.2675 -> 0.2689 | 0.001 -> 0.024 |
| synth-labelled | 0.104 -> 0.039 | 0.2799 -> 0.2807 | 0.029 -> 0.028 |
| synth-political | 0.094 -> 0.044 | 0.2618 -> 0.2655 | 0.027 -> 0.020 |
| synth-parchment | 0.109 -> 0.093 | 0.2311 -> 0.2318 | 0.027 -> 0.026 |
| Vesper, synth-height | same | same | same |

On Earth, North America is no longer torn in two, at the price of a visibly stretched South
America: that is where the mis-scaled land comes from. It is still within the 3% limit.

### Phase 7: The other six projections

All of these go through the library, CLI and web app. All six are done in the library and
CLI (7a, and 7b for the butterfly and Dymaxion), the viewer draws them (7c-1), and it
finds land and the best view for them (7c-2).

- [x] **Equal Earth and both Lambert plates.** Within 2e-15 of the forward formulas, but for
      2.3e-8 at Equal Earth's poles, which finding a place from its height cannot better.
- [x] **Winkel tripel.** The Python solves it with 40 Newton steps and finite
      differences of 1e-6, which is below what 32-bit floats can resolve. The Rust uses the
      exact derivative, at most 7 steps, and is within 2e-15. WGSL is to do the same.
- [x] The border is exact, where the Python lets Winkel tripel and Equal Earth run a little
      over. Pictures differ from its only within 2 pixels of the edge.
- [x] One list of projections (`ProjectionKind`), which every command goes by.
- [x] **Butterfly and Dymaxion**, sharing one flat-net implementation
      (`PolyhedralNet`): at most 20 triangles, to be passed to the shader as uniforms.
      Faces are within 3e-15 of the Python's.
- [x] Their orientation searches:
  - [x] central meridian and hemisphere meridian, one-degree sweeps, the same as the
    Python's on all eight worlds. The polar plate is cut along the equator whatever its
    meridian, so that is the cut it reports;
  - [x] butterfly vertex longitude and join, scored on its whole cut. The Python leaves out
    the half of the equator that is cut too, and so cannot tell opposite joins apart.
    Counting it cuts less land on seven of eight worlds (Earth 20.0% to 10.7%) and as much
    on the other;
  - [x] Dymaxion attitude (1,500 trials), then a net to suit the world. There is no overlap
    to reject: none of the icosahedron's 5,184,000 unfoldings overlaps itself. It keeps 32
    attitudes where the Python keeps 8, and turns each a little to suit its net. As a median
    over 10 seeds it beats the Python on all seven worlds (Vesper 0.658 to 0.709, Earth
    0.411 to 0.471); a plain port was only level with it.
- [x] Areas outside the map: background colour, or `--transparent` for PNG.
- [x] `--projection NAME` and `--all`. The orientation file says which projection it is for.
- [x] A picker in the web app. Dragging, keys, zoom, files, links and saved pictures work in
      every projection. Everything for the other six is loaded on demand (11.5 KB), and the
      first download is no larger than before.
- [x] In the browser, the land tint and "Find the best view" for the other six. One look at
      the land serves all seven, and each keeps its own answer. The searches are the
      library's, run in the worker, and give the command line's answers. They are in a second
      wasm file (30 KB), since the first has no room under its limit. The sweeps take under
      50 ms and the Dymaxion 1 to 1.6 s in Firefox, with a faster but exact land lookup
      that also makes it 2.5 times as fast natively.

**Done when**

- each projection passes the same vector and render checks as the first one, in
  Rust and in the shader. For Winkel tripel, set the shader's tolerance from
  measured 32-bit error;
- each sweep picks the same answer as the Python given the same mask, or one that
  scores equally well;
- the Dymaxion scores at least as well as the Python's, as a median over 10 seeds.

What 7a leaves:

- Winkel tripel takes 3.5 s at 4000 wide on 4 busy cores, over the 2 s target; the others
  take 0.8 to 1.7 s. Time it on a quiet machine, and start its steps nearer if it is slow;
- by Goldberg and Gott's measures Winkel tripel and Lambert come out as published, but for
  Winkel's skewness (0.377 for 0.34), where a separate sum from the forward formulas agrees
  with ours. Equal Earth's isotropy and skewness come out 0.01 and 0.035 low, because the
  survey is too coarse at its pole lines.

What 7b leaves:

- the Dymaxion's share of cut on land is a little flattering. It is counted in 200 places
  evenly spaced along each side as drawn, as the Python does, and turning to suit those
  places gains 0.1 to 0.5 points that finer counting does not see (Vesper 9.2% for 9.5%).
  By length on the globe it is about 10.1%;
- its default net is a level strip with the caps above and below, not Fuller's, which cuts
  two faces into pieces.

What 7c-1 leaves:

- in 32 bits the shaders are within 4e-6 radians of the Rust, but for Equal Earth's pole
  lines (1.7e-4). A net's faces need a tolerance of 2e-6: below 5e-7 some points on a side
  go wrong;
- touch and pinch are tested on the tetrahedral rectangle only, and only in Firefox;
- the list of shader breakages takes much longer on the software driver, which matters if
  CI has no graphics card.

What 7c-2 leaves:

- no test notices if the tint's coast line is too wide, or if the second wasm file fails to
  load;
- along Equal Earth's pole lines the coast is busy, each line being one point drawn out.

### Phase 8: Optimise the projection and the downloads

After Phase 7, so that everything to be measured exists, and before release, so that the
shape of the map and its orientation files don't change once people use them. The projection
comes first: its table is part of the first download.

**8a. A better tetrahedral rectangle.** The shipped map is the Python's face mesh, smoothed.
Nobody has checked whether it is the best such map. Reasons to think it isn't:

- the mesh was fitted before smoothing was added, so what was optimised is not what is drawn;
- it was fitted to shape and area only, at one weight (`area_weight = 0.5`). Flexion (0.533)
  and skewness (0.279) were first measured in Phase 6b, and no fit has used them;
- it has 30 distinct points, found with approximate gradients and a general-purpose search.
  A finer mesh or a smooth formula with exact gradients may do better.

What can't be improved: at each of the tetrahedron's four corners, 360 degrees of globe go
into 180 of paper. With areas true, shapes at a corner are stretched exactly 2 to 1; with
shapes true, sizes there grow without limit. So a better map is one that chooses better where
the damage goes. Four ways, in this order. Each is measured on all the test worlds before
the product changes, and is dropped if it gains too little.

- [x] **0. Score orientations rightly.** Found while measuring the frames. Each place inside
      the map should count for the globe it stands for, its area scale; the Python, and so
      the Rust, counts it for one over that. A cap of 30 degrees round a corner is 6.7% of
      the globe and counts for 13.5%; the other way up it comes to 6.7%. So the solver has
      judged shape and size on the wrong places: "3% of the land badly mis-sized" was
      really about 1%. Right weights lower the true shape by up to 10%. The cut is also
      counted in as many places on a short side as on a long one, so the short sides count
      for 1.73 times their length. Both are put right.

      The limits and the weight of the cut were tried again over ten seeds and kept. As
      medians, scored rightly, old and new: Vesper cuts 14.7% and 12.4% and is still the one
      world with nothing within the limits, Earth 1.1% and 0.6%, synth-height 10.9% and 6.0%,
      synth-labelled 5.0% and none, synth-parchment 11.8% and 10.9%, synth-political 5.6%
      and 7.2%. Shape is up to 10% better, but nearly all of that comes from using the 3% of
      mis-sized land that was meant to be allowed all along; at a true 1% the gain is in
      cuts. By eye the maps are about as good as before, some better and some worse. The
      tables of Phases 4 and 6c were measured with the old weights.
- [x] **0b. Let the mis-sized limit be chosen** (asked for by the user), for the tetrahedral
      rectangle only: `solve --max-missized N`, a plain number of percent from 0.1 to 50 and
      never with a `%`, and a slider on the page from 0.5 to 6 that solves again when let go
      of. The margin and the wider tier follow it, the verdict names it, and the orientation
      file records it as `score.max_missized`.
      Over three seeds, 1% costs shape or cuts on every world and is out of Vesper's reach,
      and 6% gains little: Vesper's shapes are 4% better for four times the cut land.
- [x] **0c. Limit the worst place, not only the whole** (asked for by the user). 3% of all the
      land hides who pays: on Earth, which most people will draw, it is 14% of South America,
      drawn 1.26 times too big, to gain 0.001 of shape. Every place that is badly mis-sized is
      within 15 degrees of a tetrahedron's corner, and drawn too big. So the worst patch of
      the globe is one centred on a corner, and four sums find it in place of a rolling
      window. A patch is as big as South America, 3.5% of the globe, and its share is of the
      patch and not of its land, so that an islet does not count as a continent. Today's
      Earth scores about 14%, and maps that treat every continent well 3 or 4%.
      Give the CLI and the page a choice between the two, with the same number and slider,
      and choose the default by how Earth comes out, then the other worlds.

      The library and the CLI are done: `solve --missized-of land|patch` says what
      `--max-missized` is a share of, and both shares are reported and recorded. The search's
      samples read a patch about half a point low, which the margin covers.
      Chosen by the user from pictures of Earth: the default is to be 4% of the worst patch.
      Drawn sizes of South America, Greenland and Europe, seed 0: 1.26, 1.37 and 1.05 at 3% of
      the land; 1.05, 2.14 and 1.16 at 2% of it; 1.15, 1.37 and 1.03 at 8% of the worst patch;
      1.05, 1.46 and 1.15 at 4% of it. The first and third keep north up and cut nothing, but
      the user finds the third horrible, and of the four would have only the second or the
      last. The last also gives nearly the same map for each seed and mask tried, though it
      parts the Americas and has 1% of its border on land. A place much smaller than a patch
      can still be badly mis-sized within the limit, as Greenland is.
      What 4% costs the others: shapes 3 to 5% worse on synth-labelled, synth-parchment,
      synth-political and One Piece, 10% on synth-height, and no more cuts to speak of. On
      Vesper no answer found is within it: the worst patch is about 5.5%, and 4 to 5% of the
      border is on land, for 2% before.
- [x] **0d. Say what comes before what, and let cuts come first** (asked for by the user). The
      solver's order of concerns, for the tetrahedral rectangle:
  1. what the person chose: the frame, the limit on mis-sized land and what it is a share of;
  2. the limits: that one, and at most 11% of the border on land. If no answer found is within
     both, both are loosened together, to 2 and 1.3 times, and then dropped, and the verdict
     says so;
  3. among those within the limits, the best by the priority. *Shapes* (the default):
     the shape and a tenth of the cut. *Cuts*: the least land on the border, and shape only
     between answers that are about equal in that;
  4. of an answer and the same upside down, the one with north more nearly up.

      `solve --priority shapes|cuts` and the same choice on the page change step 3 alone, so the
      limit on sizes still comes first; who wants no cuts at any price can raise that too.
      The search has to be led by the priority and not only its last choice. Find the
      weight by measuring: cuts and shapes for both on every world, and Earth by continent
      with pictures. The orientation file and the verdict name the priority, as "true shapes first" or
      "fewest cuts first": never "prefer cuts", which reads as wanting them.
      Write the order down once in full, on `SearchOptions`, and in plain words in
      `solve --help` and beside the page's choices. A test holds each step to it.

      The library and the CLI are done. Fewest cuts weighs the cut at 5, where true shapes weigh
      it at 0.1, and makes land over the mis-sized limit cost ten times as much, or the search
      goes over that limit to save cut. At 4% of the worst patch Earth's border on land falls
      from about 1% to 0.2 or 0.3% for 4 to 5% of shape, in the wide frame: Africa pays most
      (0.18 to 0.33), and the Americas and Europe gain. One Piece falls from 1.1% to 0.2%. The
      made worlds cut nothing either way, and Vesper hardly changes.
      The page has both choices beside its slider and the order in words, takes them from a
      file it opens and records them in those it saves.

      As shipped, 0c and 0d differ from the above in these: a patch the size of South America
      is replaced by the zone round a corner where sizes are past the cutoffs, 1.6 to 1.7% of
      the globe each, so 4% of a patch became 9% of the worst zone. The settings are
      `--max-missized` and `--missized-scope local|global`, 9 and 3 by default. A fifth step
      in the order slides a wide map to have the least land by its ends.
      Owed: `web/tests/breakages.mjs` and the mutation run over the lines changed since
      `cf913e1`. Neither has been run on this.
- [x] **0e. Averages hide who pays** (from the user's look at ten more Earths). This is one
      fault, met twice. Averaged over all the land, size hid a swollen South America, and shape
      hides a skewed Africa: 12 degrees from square on maps whose average shape is .258, 5 on
      those at .249. A plain limit on average skew would favour the maps the user rejects,
      which have the least. So whole or worst place is a question for every quality, not a
      setting of the size limit alone: settle it once for size and shape, and see whether
      cuts want it too (one continent cut through, or many nicked).
      The size of a place must come from the map or a measurement, never be a guess: a patch the
      size of South America, as in 0c, is out, and so are the cutoffs of 0.6 and 1.67 if
      something measured can replace them. The person keeps the control over size against shape
      and cuts. Settings are named `--max-missized` and `--missized-scope local|global`, with
      a balance of the two to be tried; the scope is renamed if it comes to cover shape.
      The Earth to aim for is the wide one with South America 1.07 times its size, Africa 4.6
      degrees from square and 0.4% of the border on land. Its Greenland, 1.81 times, is a price
      the user accepts. The default has to give it with room to spare.

      Tried in a prototype on Earth from three masks, Vesper, the made worlds and One Piece,
      two seeds each, and none beats the simple limit everywhere:
  - *average size error, or its higher powers, with no cutoff*: trades smoothly against shape and
    cuts, so there is no value to solve for, and the power is as arbitrary as the cutoff;
  - *the four regions where the map enlarges at all* (37 degrees round each corner, a tenth of
    the globe each): fits the user's verdicts on finished maps, but as a limit gives a worse
    worst region on most worlds, and no one setting gives the Earth above from all three masks;
  - *the shape of the worst window of that size*: puts nearly all sixteen judged Earths in the
    user's order, six of them judged after it was found, where the average shape puts two bad ones
    first. As what the search aims for it finds other maps, with Africa 12 to 14 degrees from
    square and more cuts, and costs the shader a quarter to twice as much again.
      So the limit stays on land past the cutoffs in the worst zone round a corner, as a share
      of that zone, whose size the map gives. The cutoffs stay a choice. The Earth above is out of
      its reach; it gives the user's "basically good" one each time. Keep the window as a judge
      for the new fit in 2, where Earth, Greenland and Africa can be helped at once.
      In the wide frame the score hardly says where to cut, and the seed decided it. Of slides
      about equal in cut, the solver now takes the one with least land by the two ends.
- [x] **1. Another frame for the same map.** The map tiles the plane, so where it is cut is a
      choice. The `sqrt(3)` by 1 frame is fixed: slid sideways it shows some places twice. A 2
      by `sqrt(3)/2` frame (2.31 to 1), its long sides along a tetrahedron's edges, holds
      everything once wherever it is slid to. That gives the solver one more thing to
      choose, and no shape changes. Its cuts are 5% longer in all (2.87 for 2.73 in face
      sides), so compare lengths of cut land and not only shares. Solve with each frame and
      with the better of the two.
      Measured on the seven worlds over seven seeds, before 0 was put right: cut land falls
      from 0.40 sides to 0.16 on Vesper and 0.30 to 0.16 on synth-height, and from 0.14 to
      0.32 to nothing on the other three made worlds. On Earth it is 0.04 for 0.03, and
      splits Indonesia. Shapes are as good. The slide has to be part of the search: A's
      answer put in the new frame is far worse on Earth.
      Decided by the user: the solver may pick the frame for each world, and there is an
      option, in the CLI and the page, to hold it to one or the other.

      The library and the CLI are done. Medians over ten seeds with the right weights, cut land
      in face sides, classic and wide: Vesper 0.34 and 0.06, Earth 0.016 and none, synth-height
      0.16 and none, synth-parchment 0.30 and none, synth-political 0.20 and 0.001,
      synth-labelled 0.001 and 0.002, One Piece 0.039 and 0.061. Auto takes the wide frame on
      all but One Piece. Vesper comes within the usual limits for the first time, and Indonesia
      is whole. In Goldberg and Gott's measures the wide frame is worse on distance, about 0.45
      for 0.40, and otherwise the same.
      The page too: it solves as the command line does (ten seeds on six worlds: the same
      scores, and wide every time), draws either frame, and reads, writes and links the slide.
      Radio buttons beside the land hold it to one frame. Room in the main wasm came from a
      heap for two sorts, marks for a third, and the grid's median area as a constant: 59,854
      to 51,955 bytes, then 55,874 with the wide frame. `score.wgsl` now binds eight storage
      buffers, the most that every device has, so new samples must share one.
- [x] **1b. The right way up.** The map tiles by half turns, so any solved map can be turned
      upside down for nothing: the same picture turned over, to the pixel. The orientation
      becomes `q * (0, 1, 0, 0)` and the wide frame's slide `(0.5 - s) mod 2`, or, if that is
      1 or more, `q * (0, 0, 1, 0)` and 1 less. Of the two the solver gives the one with north
      more nearly up over the land. From its picture Earth leans 0.6 of 1 and comes out well.
      Where continents lie round a pole neither way is much better (Vesper, 0.03).
- **1c. North up among equals: dropped.** The idea was to take, among answers about as good as
      the best, the one with north most nearly up. On Earth that favours the very layouts the
      user turned down in 0c. How each continent is drawn matters more than which way up it is.
- [ ] **1d. North at the top, for who wants it** (asked for by the user, for later: after the
      new fit). A choice in the CLI and on the page, off by default, since 1c's reason still
      holds. Today north only decides between an answer and the same upside down. With this on
      it leads among the answers within the limits, so its place in the order of concerns, and
      how it goes with `--priority`, have to be settled and written down with the rest. Say
      what it costs: on Earth the north-up maps found so far swell South America, or skew
      Africa by 13 degrees and put 4.5% of the border on land, and the user would have neither
      as the default.
- [ ] **2 and 3. A new fit.** One build-time tool, which ships in nothing and replaces the
      optional "face-mesh optimiser in Rust":
  - [ ] fit the map as it is drawn, smoothing included, with exact gradients. First repeat
    the present objective, to learn how much was lost to the method alone;
  - [ ] weigh places by how much land solved maps put there, so that the corners, which the
    solver keeps at sea, get worse and the rest better. Still one map for every world.
    Check it on worlds it was not fitted to, and on those with land everywhere;
    The user is always willing to have the sea drawn worse for this. Say what it does to
    Greenland and Africa together, which no turning of today's map gets right at once;
  - [ ] chart the trade between shape and area, and what each costs in flexion, skewness
    and distance, with the shipped map marked on it. Compare with known extremes: a
    conformal map of the tetrahedron, and Snyder's equal-area one;
  - [ ] try finer meshes and other smooth forms, counting the bytes each adds.
- [ ] **4. A map shaped to each world.** The corners need not be evenly spaced on the globe:
      a few numbers per world, bending the globe before the fixed map is applied, could move
      each towards open sea. Prototype it, and keep it only if the gain is plain, since the
      solver, shader and orientation file would all grow and the map would no longer be one
      fixed projection.
- [ ] Show the candidates side by side. Which looks best is the user's choice.

A new map gets a new `mesh` name. Orientation files for the old one must still draw, or be
refused with a reason. The Python stays the reference for the old mesh; the new one is
checked by its own closed formulas and measures, and by the parity test with the shader.

**8b. Smaller downloads and programs.**

- [ ] The first download as one page of at most 13,200 bytes (brotli); it is 18,961 now, in
      13 files. The limit stays.
- [ ] The wasm: find what takes the space, before and after `wasm-opt`, and cut it. It is
      57,211 of 60,000 bytes. Sorts of different types are what costs most. The other
      projections' searches are a second file of 30,836 bytes that has no limit yet: give it
      one, or join the two if they come to fit.
- [ ] The CLI program (5.2 MB on Linux): see what NetCDF, the image formats and the argument
      parser cost.
- [ ] Nothing gets slower than its target for the sake of size without a note of the price.

**8c. Speed left over**, timed on a quiet machine: Winkel tripel (3.5 s at 4000 wide, target
2 s) and detection (up to a fifth slower since teal seas and ice).

**Done when**

- the shipped map is a better one, with its six measures and the test worlds' scores beside
  the old, or there is a written finding that none was worth the change;
- both download limits pass in CI;
- each speed target is met, or the miss is explained.

### Phase 9: Release v1

- [ ] README leading with a picture and the web link. Move over the Python
      README's explanation of the projection and its limits; it is good and
      should not be lost.
- [ ] Demo page with Vesper and Earth ready to load.
- [ ] A full mutation run over everything in scope, with every survivor dealt with. It matters more than
      it seems: until 7a a test failed by chance about once in 1,000 runs, and from then on a
      mutation run took every later mutant for caught. The test is mended and the random
      cases are now fixed, but earlier phases' results may have hidden survivors.
- [ ] A short guide to using your own `.nc` files, with worked examples.
- [ ] Rustdoc on the public API, `--help` with examples, a changelog.
- [ ] Publish the library and CLI to crates.io, binaries for Linux, macOS and
      Windows, and the web app to static hosting.

## Targets

Python figures are single runs on a 32-thread machine with Vesper data. The Rust
column is a goal, not a prediction.

| | Python | Goal |
|---|---|---|
| Render, 4000 wide | 31 s | under 2 s |
| Peak memory for that render | about 17 GB | under 1 GB |
| Solve, native | 28 s (machine was busy) | under 3 s |
| Solve, browser, on integrated graphics | n/a | under 3 s |
| Detect land, browser | n/a | under 1 s |
| Viewer with one projection, as one page (brotli) | n/a | 13,200 bytes, 14.5 KB with headers |
| Detection and search wasm (brotli), on demand | n/a | 60 KB |

CI should fail if either download size is exceeded. Before optimising, re-time
the Python solver on an idle machine.

## Risks

| Risk | Response |
|---|---|
| The shader and Rust drift apart | Parity test in CI from Phase 5 onward |
| Detection is confidently wrong on an unusual style | Varied test worlds, a visible overlay, and a stop at low confidence |
| Detection thresholds overfit to Vesper | Tune on some test worlds and hold others back |
| Visible seams from texture filtering | Derivatives from the unit vector; a test image with a high-contrast antimeridian |
| Some GPUs lack large textures | Downscale large inputs |
| The WGSL score drifts from the Rust | One search for both, a parity test on the fixtures, and finalists scored again in Rust |
| Solver is faster but settles for worse maps | Compare score distributions over seeds, not a single run |
| Someone's `.nc` file is read wrongly without anyone noticing | Follow the file's own metadata, print what was chosen, refuse unsupported layouts, test on outside files |
| Mutation runs get too slow to bother with | Fast default tests, changed lines only on pull requests, sharding |
| Slow phones | Lower resolution while dragging, sharpen when it stops |

## Decisions needed

Work can start without these; the default applies unless changed.

| Question | Default | Needed by |
|---|---|---|
| Licence | MIT or Apache-2.0, the usual Rust pairing | first public push |
| Where the web app is hosted | Any static host with HTTPS; no special headers needed | Phase 9 |

## Start here

Phase 0, then Phase 1. If the 10,000 fixture points match, the hardest part to
debug is done, and everything after it can be checked by looking at a map.

## Deferred

**Per-region `.nc` files**, such as `hydrography/surface_water.nc`, are not in v1. They
hold one value per mesh region and no coordinates, so reading one means also loading
the region positions from World Orogen's `raw/` files and finding the nearest region
for every pixel.

Until then, convert the data to a grid first. If this is picked up later, it belongs in
the CLI as another way of producing a grid, and the library shouldn't need to change.

## Optional extensions

Neither is needed for v1, and nothing above depends on them.

### SVG export

Coastlines and graticule as compact paths that can be pasted into a web page.

- [ ] Trace the projected land mask with marching squares, then simplify. Write
      this rather than linking potrace, which is GPL.
- [ ] Filled, outline and outline-with-graticule styles, using `currentColor`.
- [ ] `--max-bytes N`: search detail levels for the best match to the coastline that
      fits after brotli.

For reference, hand-made versions for Vesper came to about 2 KB for recognisable
coastlines after brotli, plus about 0.8 KB for the graticule.

### Finding a sea that isn't blue

Detection leans on blue hues, so it misreads painted and fantasy maps. There are 22 in
`refs/fantasy-maps/` (git-ignored, licence unknown, so never commit them or anything made
from them). At first it used one, which looks right, and refused the other 20 with a
confidence of 0.00. Now it uses six:

| Style | Maps | What detection makes of it |
|---|---|---|
| Dark blue sea | lake-country, ocean-world | first used at 0.86; second refused: polar ice and snowy peaks are sea |
| Teal watercolour | fjord-coast, great-lagoon, spice-isles, storybook-hills, twin-lakes | **all used**, 97.7% to 99.4% right, but storybook-hills only just (0.61) |
| Ink on parchment, grey-green sea | desert-heart, frostmarch, old-empire, shattered-ring, three-sisters | refused: all land |
| Alien colours: purple or dark green sea | crater-seas, red-rock-isles | refused: sea is land |
| Political, cream sea, blue rivers | dozen-realms, river-leagues | refused: all land but the rivers |
| Black and white ink | broken-coast, circle-of-five, five-regions, lands-end, serpent-coast | refused: patches of both |
| Blue sea darkened towards the corners | onepiece (added later) | refused: the darkened sea is land, up to a hard line where the shading crosses over |

`onepiece` also has a band of land right round the globe through both poles, so there is no
one ocean, and it is lettered all over. `--sea-color` does no better on it, the sea varying
too much for one colour. Its mask was made from colour alone and has some lettering as land.

Done:

- [x] True masks for the 12 maps used for tuning, kept beside them, with polar ice as land.
      They were judged by eye: about 99% right for the painted maps and 97% for the ink ones.
- [x] **Ice counts as land** unless it fades into the water. Greenland was lost to the rule
      for small lettering, which now applies only to thin things.
- [x] A choice for a person to make when that is wrong, in the page and as `--ice`. The
      confidence is of what was found, so a wrong choice does not lower it.
- [x] **Teal counts as water**, but only where it behaves as water. Simply counting more teal
      as blue read teal land beside a blue sea as sea, and was sure of it. So teal must be at
      least 6% of the globe and must not shade softly into other land. Beside a blue sea, at
      most a quarter of it may lie beyond 32 pixels (of 2048) from the blue, and at least 55%
      of their shared edge must fade into clearly blue water. With no blue sea, it must be the
      largest region, and the rest must hold both warm and green land. Otherwise teal is land,
      as before.
- [x] `tests/detect_many.rs` counts confident mistakes over 2,000 made worlds and 900 with
      teal in them. None is new: 8 before and after of the first, 38 before and 35 after of
      the second. The mistakes left are ice that fades out and shallows read as land.
- [x] 120 further worlds, made by someone else with other seeds and colours: none newly
      wrong, 7 teal seas gained, one teal political map now refused though right.
- [x] Tried and dropped: "large, smooth and connected" as evidence for sea. The largest
      smooth area is mostly sea, but masks grown from it were only 61% to 96% right.

Left:

- [ ] Parchment, purple, green, red and cream seas, and a teal sea whose land is all green.
- [ ] Ice that fades out, and shallows, can still be wrong at a high confidence.
- [ ] Where a world has little land, all teal and ringed by pale blue, taking teal for water
      leaves almost no land. It is refused, but the old reading was right.
- [ ] Detection takes up to a fifth longer than before. Time it again on a quiet machine.
- [ ] Political maps need another clue, if any: the sea is one flat colour, but so is each
      country, and here the sea is cream.
- [ ] The black and white ones have their sea hatched and much of their land blank, so
      smoothness points the wrong way. Refusing them is a fine result; being confident and
      wrong is not. Use them as traps.
- [ ] Watch for smooth deserts and ice, paper texture over everything, and lettering.
- [ ] Don't learn from the layout. All 21 have open sea at the left and right edges and ice
      along the top and bottom, because they come from one source. Real worlds don't.
- [ ] Hold back whole styles from tuning, not single maps, since maps of one style are nearly
      alike. Keep a change only if no picture that is refused now becomes confidently wrong
      and none of the test worlds gets worse.
