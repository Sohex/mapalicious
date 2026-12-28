# Reference fixtures

Generated from the Python in `tools/reference/`, which the Rust port is judged
against. Do not edit anything here except this file.

```sh
uv run --project tools/reference python tools/reference/make_fixtures.py          # regenerate
uv run --project tools/reference python tools/reference/make_fixtures.py --check  # compare byte for byte
uv run --project tools/reference python tools/reference/make_fixtures.py --only points
uv run --project tools/reference pytest tools/reference/tests                     # closed-form checks
uv run --project tools/reference python tools/reference/check_published.py        # local only, needs refs/

# The test worlds (testworlds/). Earth needs the downloads and Vesper needs refs/.
uv run --project tools/reference python tools/reference/fetch_sources.py
uv run --project tools/reference python -I tools/reference/make_worlds.py
uv run --project tools/reference python -I tools/reference/make_worlds.py --check

# The NetCDF samples (netcdf/). The public real files need the downloads and the
# Vesper ones need refs/.
uv run --project tools/reference python -I tools/reference/make_netcdf.py
uv run --project tools/reference python -I tools/reference/make_netcdf.py --check

# The searches on them. seed-stats is about half an hour of CPU and is only run
# when named; it resumes, `--jobs N` spreads it over processes without changing
# the output, and `--world NAME` limits either group to one world.
uv run --project tools/reference python tools/reference/make_fixtures.py --only solver-worlds --only renders-worlds
uv run --project tools/reference python tools/reference/make_fixtures.py --only seed-stats
```

Each group (`mesh`, `points`, `worlds`, `lookup`, `solver`, `renders`, `measures`,
`solver-worlds`, `renders-worlds`, `seed-stats`) is one directory with its scalars in JSON.
`--check` is byte-exact for the pinned library versions on one machine; a CPU
with different SIMD support may differ in the last bits. `make_worlds.py --check`
and `make_netcdf.py --check` exit 2, naming them, if they lack the inputs for some
worlds or files.

`measures/` holds Goldberg and Gott's six measures of the tetrahedral rectangle,
made by `tools/reference/measures.py`, which follows each great circle on the map
step by step as their paper does: at single places (`points.npy`, `local.npy`, with
the columns the manifest names), over the whole globe, and over the land of two test
worlds. A port need not sample as it does; the Rust tests say how near they expect
to come.

## Formats and conventions

- `.npy` version 1.0, little-endian, C order. `f64` unless noted; `i32` is
  `<i4`, `u8` is `|u1`. Booleans are `u8` 0 or 1.
- Unit vectors are `(cos lat sin lon, sin lat, cos lat cos lon)`: y is north.
- Quaternions are `(w, x, y, z)` and rotate vectors actively.
- Plane coordinates have y up. The tetrahedral rectangle is `0..sqrt(3)` by `0..1`.
- Images have north at the top and longitude -180 to 180. Pixel `(row, col)` has
  its centre at `lon = (col + 0.5) / W * 360 - 180`,
  `lat = 90 - (row + 0.5) / H * 180`.
- Projection names: `tetra-rect`, `winkel-tripel`, `equal-earth`, `lambert`,
  `lambert-polar`, `butterfly`, `dymaxion`.

## Things a port must match

- **Land lookup rounds halves to even** (`np.round`): `col = round((lon + 180) /
  360 * W - 0.5)` wrapped, `row` likewise and clamped. The sweeps sample exactly
  half way between pixels (longitude -180, and the equator check on a 1440-wide
  mask), where Rust's `round` can pick another pixel. Use `round_ties_even`.
- **The sweeps take the first minimum** of exactly tied costs. The hemisphere
  sweep always ties (`c` and `c + 180` bound the same meridians), and so do
  butterfly joins two apart.
- A meridian sweep samples 720 latitudes from -89.9 to 89.9. The equator check
  samples 1440 longitudes from -180, end excluded.
- The solver's vectors went through longitude and latitude (`to_lonlat`, then
  `unit`), which is what the committed samples hold.
- Flat nets test faces in order and the **first hit wins**, with a barycentric
  tolerance of 1e-9.
- Winkel tripel calls a point valid when the forward residual is under 1e-4, so
  points slightly outside the oval are valid. The Rust does not match this, nor
  Equal Earth's slack: its borders are exact, so pictures match only away from
  the edge.
- The Lambert extent is half a gap wider than the discs at each end.

### Drawing

- **Colours are rounded** to the nearest level, halves to even, once, on the mean
  of a pixel's samples.
- A longitude difference between neighbouring samples is taken the shorter way
  round **before** it is divided by the two samples it spans, so the antimeridian
  is drawn like any meridian.
- **Line widths** are in output pixels: half widths of 1.7 (halo), 0.65 (line)
  and 0.95 (equator, prime meridian and antimeridian), each times
  `sqrt(min(width / 1000, 1))` for an output `width` pixels wide. A sample is
  covered by `half width + 0.5 - distance`, in samples, clamped to 0 and to the
  smaller of 1 and twice the half width, so that a line narrower than a sample
  fades. The outline is not thinned.
- **A cut** is found from the unit vectors: along either axis, of the two steps
  to a sample's neighbours (the next two inward, at the picture's ends), one is
  more than 4 times the other, and longer than 2^-20. No line is drawn on a sample
  beside one. Nothing else stops a line near a pole: meridians run into it.
- The outline is `ceil(supersample / 2)` samples wide, half an output pixel.
- A block computed separately (the Python's band of rows, the Rust's tile) must
  overlap its neighbours by `2 * supersample` samples on every side it shares.
- Automatic sampling (the Rust default) has no counterpart in the Python. It
  takes 2 x 2 samples, as here, up to two source pixels to an output pixel; the
  fixtures are all below that. Beyond, it is checked against closed forms and
  brute-force averages.

## The smoothed tetrahedral rectangle

Upstream's map is linear on each of 16 x 16 small triangles to a face, so every
line on the globe bends where it crosses one of their sides. Every fixture that
depends on the tetrahedral map uses `SmoothTetrahedralRectangle` in
`projections.py`; upstream's class is left beside it, unchanged.

Lengths are in face sides, and the tetrahedron's vertices are the points of a
triangular lattice one side apart.

1. **Nodes.** 128 to a face side. With `d` the distance from a node to the
   nearest vertex, average upstream's map *before normalisation* (the chord
   points between mesh vertices) over a disc of radius
   `0.08 tanh(0.8 d / 0.08)`, then normalise. The disc is sampled on a triangular
   grid along the lattice's axes, 8 steps to the radius, with weight
   `(1 - (s / radius)^2)^2` at distance `s` from the middle.
2. **Surface.** The quartic box spline of the triangular lattice with the
   nodes as control points, which it follows but does not pass through (12 to a
   triangle, continuous curvature, all the lattice's symmetries),
   normalised.
3. **Vertices.** A smooth map has no slope at a cone point. So for `d < 0.02`
   the spline gives way to a cone: `vertex + d / 0.02 (ring - vertex)`, where
   `vertex` is the vertex's node and `ring` the spline 0.02 out in the same
   direction. With `t = (d / 0.02)^2`, the point is
   `cone + t^2 (3 - 2 t) (spline - cone)`, normalised.

The disc shrinks to nothing at the vertices for the same reason. A port must
agree with the Python to rounding; the Rust tests allow `3e-15`.

## mesh/

The face mesh (`n = 16`, `area_weight = 0.5`), optimised afresh each time.
Smoothing starts from it and does not change it.

| File | Shape | Meaning |
|---|---|---|
| `face_weights.npy` | (153, 3) | corner weights of each mesh vertex |
| `face_vertices_ijk.npy` | (153, 3) i32 | each vertex's barycentric integers, summing to 16 |
| `tetrahedron_vertices.npy` | (4, 3) | the rest tetrahedron |
| `lattice_face_id.npy` | (9, 8, 2) i32 | index into `face_vertex_triples` for cell `(i - i0, j - j0, up)` |
| `lattice_swap.npy` | (9, 8, 2) u8 | whether barycentric coordinates 1 and 2 swap in that cell |
| `manifest.json` | | `i0`, `j0`, the vertex triples, the tetrahedron's faces |

## points/

Plane points and the unit vectors the inverse gives for them, taken before any
conversion to longitude and latitude. The tetrahedral ones are the smoothed
map's.

### Tetrahedral rectangle, at rest

| File | Shape | Meaning |
|---|---|---|
| `tetra-rect_points.npy` | (10000, 2) | plane `x, y` |
| `tetra-rect_class.npy` | (10000,) u8 | index into the manifest's `classes` |
| `tetra-rect_vectors.npy` | (10000, 3) | |
| `tetra-rect_oriented_index.npy` | (1000,) i32 | which of the points above |
| `tetra-rect_oriented_quaternions.npy` | (5, 4) | published, a quarter turn about y, three random (seed 20261226) |
| `tetra-rect_oriented_vectors.npy` | (5, 1000, 3) | from rotated tetrahedron vertices, as upstream does it |

Classes: `interior` (uniform), `cell_edge`, `subtriangle_edge`, `vertex` (every
mesh vertex in the rectangle), `border` (with corners), `near_pinch` (1e-1
to 1e-9 from a side midpoint), `pinch` (exactly on one). "On an edge" means to
rounding: the lattice is irrational in x. The map is continuous there, so which
side a port picks should not show. Points are drawn with seed 20261226.

### The other six

`<name>_<configuration>_{points,class,valid,vectors}.npy`, with shapes (N, 2),
(N,) u8, (N,) u8 and (N, 3). **An invalid point's vector is (0, 0, 0).**
Winkel tripel also has `_residual.npy` (N,), the final forward residual.

`rest` is the default orientation (N = 10000). The other configurations have
non-zero parameters and hold every edge case plus a tenth of the uniform points.
`manifest.json` gives each one's parameters and extent, and for the nets
`faces2d`, `faces3d` and, for the Dymaxion, the unfolding tree, page angle and
quaternion. Both Dymaxion configurations use the net chosen for the synthetic
world; `rest` is that net on the unrotated icosahedron.

Classes: `uniform` over the extent, `on_boundary`, `just_inside`,
`just_outside` (1e-9 and 1e-3 off the boundary), `near_pole`, `special`. They
say where a point is, not whether it is valid: that is the `valid` file.
Validity of an `on_boundary` point can turn on rounding. For nets the boundary
is each face's edge, so "outside" may lie on the neighbouring face.

`manifest.json` also has `pole_precision`: the angle between a known place and
what inverting its forward projection gives, by distance from the pole. Equal
Earth and both Lambert plates reach about 1e-8 radians there, so compare those
near poles with that much slack.

## worlds/

| File | Meaning |
|---|---|
| `synthetic.png` | 1440x720 RGB test world, made by `tools/reference/testworld.py` (noise seed 7001) |
| `synthetic_land.png` | its true land mask, 1-bit, white is land |

## lookup/

The land lookup by itself, for `coarse` (16 x 8) and `fine` (1440 x 3) masks of
random pixels.

| File | Shape | Meaning |
|---|---|---|
| `<name>_mask.npy` | (H, W) u8 | the mask |
| `<name>_points.npy` | (N, 2) | `lon, lat`: centres, places exactly half way between, past the ends, and random |
| `<name>_land.npy` | (N,) u8 | what `BaseMap.land_at` gives there |

## solver/

`samples/` does not depend on a world: it comes from the mesh and the seed
11081972.

| File | Shape | Meaning |
|---|---|---|
| `samples/border_points.npy` | (1600, 2) | 400 along each side: bottom, top, left, right |
| `samples/border_vectors.npy` | (1600, 3) | |
| `samples/interior_pick.npy` | (7000,) i32 | flat indices into the 460 x 265 distortion grid |
| `samples/interior_points.npy` | (7000, 2) | |
| `samples/interior_vectors.npy` | (7000, 3) | |
| `samples/interior_anisotropy.npy` | (7000,) | raw, from central differences (h = 2e-5) |
| `samples/interior_scale.npy` | (7000,) | area scale over the grid's median |
| `samples/interior_globe.npy` | (7000,) | `1 / max(scale, 1e-3)`: wrong, see below |
| `samples/interior_excess.npy` | (7000,) | `max(anisotropy - 1, 0)` |
| `samples/interior_misscaled.npy` | (7000,) u8 | `scale < 0.6` or `> 1.67` |

The Python weighs these wrongly, and the Rust does not match it: a sample
picked evenly on the plane stands for `scale` of the globe, not one over it, and
400 to a side counts a short side of the border for 1.73 times its length. The
fixtures' scores still hold the Rust's scoring, fed these samples; its own
weights are checked against caps of known area
(`crates/mapalicious/src/solve/samples.rs`).

`<world>/`, here `synthetic/`:

| File | Shape | Meaning |
|---|---|---|
| `metric_quaternions.npy` | (100, 4) | identity, published, chosen, 97 random (seed 20261228) |
| `metrics.npy` | (100, 3) | cut, shape excess, mis-scaled |
| `tetra_initial_trials.npy` | (32,) i32 | best of 40000 trials, by index, best first |
| `tetra_initial_quaternions.npy` | (32, 4) | |
| `tetra_initial_metrics.npy` | (32, 3) | |
| `tetra_initial_penalised.npy` | (32,) | the refinement's cost |
| `tetra_refined_quaternions.npy` | (32, 4) | after 500 steps each, same order |
| `tetra_refined_metrics.npy` | (32, 3) | |
| `central_meridian_cost.npy` | (360,) | central meridian -180, -179, ... 179 |
| `hemisphere_meridian_cost.npy` | (360,) | same candidates; sum of the two meridians |
| `butterfly_cost.npy` | (180, 4) | vertex longitude 0, 0.5, ... 89.5 by join 0..3 |
| `dymaxion_attitude_quaternions.npy` | (1500, 4) | all attitudes, best edges first |
| `dymaxion_attitude_cost.npy` | (1500,) | mean land fraction of the 30 edges |
| `dymaxion_face_pairs.npy` | (30, 2) i32 | adjacent faces of the icosahedron |
| `dymaxion_face_pair_land.npy` | (30,) | land along their shared edge, chosen attitude |

`manifest.json` holds each projection's chosen orientation and score, the limits
the tetrahedral search ended on, the number of tied minima, and the net found
for each of the 8 shortlisted Dymaxion attitudes.

## renders/

`<world>/<name>.png` and `<name>_plain.png` (no graticule): 1000 wide,
supersample 2, in the orientations chosen for that world, for all seven
projections.

These, and `renders-worlds/`, are drawn by `render_fixed` in
`render_projections.py`, the renderer with upstream's flaws put right (see
below), with the smoothed tetrahedral map. Upstream's own `render` and map are
left beside them, unchanged, and `check_published.py` still holds them to the
published map. The Rust library has neither; its full-size local test draws with
a test-only copy of upstream's map and requires that the picture differ from the
published one by more than rounding only next to the antimeridian and the poles.

## testworlds/

Seven worlds, 2048x1024, each a picture and its **true** 1-bit land mask.
`manifest.json` records each one's source, licence, credit, processing, input
hashes and area-weighted land fraction. Thresholds for land detection are tuned
on the `tune` worlds and judged on the `holdout` ones.

| World | Set | Picture | Land | What it is |
|---|---|---|---|---|
| `vesper` | tune | jpg | 43.2% | the Vesper base map |
| `earth-blue-marble` | tune | jpg | 28.8% | NASA Blue Marble, July 2004, with bathymetry |
| `earth-natural-earth` | holdout | jpg | 28.8% | Natural Earth II shaded relief with water |
| `synth-political` | tune | png | 34.8% | flat country colours (one pale blue), lavender-grey sea |
| `synth-parchment` | tune | jpg | 41.2% | sepia paper, sea and land nearly the same colour |
| `synth-height` | holdout | png | 36.0% | greyscale heights; land is exactly `grey > 96` |
| `synth-labelled` | holdout | png | 37.6% | grid lines, names, dots and a title box over the map |

Required credits: "NASA Earth Observatory" for Blue Marble (NASA imagery is
generally not subject to US copyright). Natural Earth is public domain;
"Made with Natural Earth" is customary, not required. The synthetic worlds are
generated by `make_worlds.py`, each with its own geography.

What counts as land:

- **Lakes are land**, including the small ones drawn as water on the synthetic
  worlds. Their inland seas are sea.
- **Earth** is Natural Earth's `ne_10m_land`. The Great Lakes and Lake Victoria
  come out as land, the **Caspian Sea as sea**.
- **Antarctic ice shelves** are not in those polygons, so they are **sea** in
  the mask although both pictures paint them white. That is about 0.3% of the
  globe which a detector will probably call land.
- The Vesper mask marks sea ice as sea.

## solver-worlds/

`<world>/`: `metric_quaternions.npy` (100, 4) and `metrics.npy` (100, 3) as in
solver/, the three sweep cost curves, and `manifest.json` with the chosen
orientation and scores for every projection, the tetrahedral search's limits and
the hash of the mask. The samples are those of `solver/samples/`.

## renders-worlds/

`vesper` and `earth-blue-marble` in the tetrahedral rectangle, 1000 wide with
graticule, in their chosen orientations.

## seed-stats/

`<world>.json`: the tetrahedral search for seeds 11081972 and 1 to 9, and the
Dymaxion attitude search for seeds 20240815 and 1 to 9, with medians. Each
seed is a different set of interior samples as well as of trials, so each
tetrahedral result is also scored `on_standard_samples`, those of
`solver/samples/`. `tier` is 1 if the normal limits were met, 2 or 3 if the
search had to loosen them. All of these are by the Python's weights, which are
wrong (see solver/): the Rust scores the quaternions again with its own.

## netcdf/

Small `.nc` files for the CLI's NetCDF input, and `manifest.json` saying what each
tests and what a reader should make of it.

Most hold one synthetic world in different layouts, on a 72x36 grid (5 degrees,
cell-centred unless the file says otherwise). With latitude `a` and longitude
`o`:

- **field** `= 50 + 30 sin a + 16 cos a sin o + 8 cos a cos o + 6 sin 2a cos 2o`
- **elevation** in whole metres `= round(1000 (0.5 sin a - 0.15 + cos a (sin o +
  0.6 cos(2o + 60))))`; **land** is elevation > 0
- **surface_class**: 0 ocean, 1 land, 2 inland water (land within 12 degrees of
  30N 90E). **cover**: 0 ocean, 3 inland water, land 1 from 20N, 2 down to 20S,
  5 below
- **land fraction** `= clip(0.5 + elevation / 1000, 0, 1)`
- files with missing data have none within 25 degrees of 20N 60W
- extra dimensions add `1000 time + 100 level` (indices from 0)

`nc4-odds.nc` holds no world: it has what only NetCDF-4 can (a group, a
user-defined type, strings) and a 20000 x 20000 grid that is never written, so
that a reader is seen to refuse it without reading it.

Per file, the manifest gives:

- `outcome`, with no options: `draws`; `needs-choice` (draws once `options` are
  given, stop and list the choices otherwise); `unsupported` (recognise it and
  say why); `invalid`. `reason` says what the message should be about.
- `options`: `var`, `at` (dimension to index, counted from 0), `lat_var`,
  `lon_var`.
- `axes`: the coordinate variables and how they are found (`cf`, `name`,
  `override`), their length and end values as stored, their spacing, and the
  drawn variable's dimension order.
- `points`: decoded values, within `tolerance`, at the grid node nearest each of
  the manifest's `places`; longitudes are given in -180..180. `missing` means no
  data there, `outside` that a regional grid does not reach it.
- `land`: the `--land-var` and `--land-when` to use, whether it is land at each
  point, the area fraction (weighted by cos latitude), and `auto`: the variable
  to use unasked, `"ambiguous"` if two claim to be land, or null. A
  `wrong_variable` is one that must not be picked, with what it would give.

A reader must not trust a successful open: the netCDF C library reads
`invalid-truncated-classic.nc` without complaint and returns zeros for the
missing part.

### Real files

| File | What it is | Licence |
|---|---|---|
| `real-ncep-land.nc` | NCEP-NCAR Reanalysis 1 land-sea mask (`land.sfc.gauss.nc`), unmodified | US government data, public domain; acknowledgement requested |
| `real-etopo120.nc` | 2 degree ETOPO relief from NOAA PMEL's FerretDatasets (`etopo120.cdf`), unmodified | The Unlicense |
| `real-vesper-classification.nc` | Vesper's `baseline_classification.nc`, unmodified | the project owner's |
| `real-vesper-planet.nc` | Vesper's `planet.nc`, keeping `lat`, `lon`, `elevation_km`, `land_mask` and `surface_class` | the project owner's |

Required credits: "NCEP-NCAR Reanalysis 1 data provided by the NOAA PSL, Boulder,
Colorado, USA, from https://psl.noaa.gov", and "NOAA PMEL FerretDatasets; ETOPO
from the NOAA National Geophysical Data Center".
