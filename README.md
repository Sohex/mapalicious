# mapalicious

[Run the web viewer](#web-viewer) · [Make a map from the command line](#command-line) · [Use the Rust library](#rust-library)

![Earth in the classic tetrahedral rectangle, with curved lines of latitude and longitude](docs/earth-tetra-rect.png)

*Earth rendered with the [commands below](#command-line). Blue Marble imagery by NASA Earth Observatory (Reto Stoeckli), July 2004.*

mapalicious draws world maps of Earth or any world you give it. It finds land in
a picture, then turns the globe to put the map's cuts and worst distortion out
at sea. Save that orientation once and you can draw terrain, climate and
political maps that line up.

## Command line

With a recent stable Rust toolchain, run these commands from the repository
root to try the included Earth image.

```sh
cargo build --release --locked -p mapalicious-cli
world=fixtures/testworlds/earth-blue-marble.jpg
target/release/mapalicious solve "$world" --preview land.png -o view.json
target/release/mapalicious render "$world" --orientation view.json --width 1600 -o map.png
```

Open **map.png** to see the result and **land.png** to check which parts of
the picture the solver treated as land.

For your own world, use an equirectangular PNG or JPEG of the whole globe,
twice as wide as it is tall, with north at the top and longitude running from
−180° to 180°. If another longitude runs down the middle, pass the same
`--center-lon` in degrees to both commands.

If land detection has low confidence, `solve` stops after writing the requested
preview. Give it a matching black-and-white mask with `--mask mask.png` (white
land, black sea), or use `--sea-level` with a greyscale height map. To check
the mask separately, run `target/release/mapalicious mask --help` for options.

The CLI also reads **NetCDF** grids. Use `info` to see the variables, coordinates
and a suggested render command. This example draws a synthetic field from
the test suite.

```sh
target/release/mapalicious info fixtures/netcdf/base.nc
target/release/mapalicious render fixtures/netcdf/base.nc --var field --projection equal-earth -o field.png
```

## Web viewer

With Python 3 installed, serve the viewer from the repository root.

```sh
python3 -m http.server -d web 8000
```

Open [localhost:8000](http://localhost:8000) in a browser with WebGPU.
Choose **Open picture** and load a PNG or JPEG. Drag to turn the globe,
use **+** and **−** to zoom, and press **0** to see the whole map again.
**Open orientation** loads the CLI's JSON file. **Save orientation** lets
you take a view you found by hand back to the CLI.

Viewing and rotating work without WebAssembly. To enable **Find the best
view**, install Binaryen for `wasm-opt`, then run the following in another
terminal at the repository root and reload the page. The CLI version of
`wasm-bindgen` must match the [crate's pin](crates/mapalicious-wasm/Cargo.toml).

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
scripts/build-web.sh
```

## How the tetrahedral rectangle works

Imagine wrapping the globe around a tetrahedron. Each triangular face carries
a quarter of the world. Unfold the faces and keep going across their edges,
and the same world repeats across a triangular grid. You can cut a rectangle
out of that grid that holds the whole world exactly once. A route can cross
any number of triangle edges inside the rectangle without a break. Only the
outer border can split a continent.

The catch is at the four tips of the tetrahedron. Three 60° corners meet at
each tip, so a full 360° around a point on the globe has to fit into 180°
on the flat map. In the classic rectangle those pinches are halfway along
the four sides. Turning the globe changes which places get pinched. That's
why the solver cares about more than where the border crosses land.

Inspired by Hajime Narukawa's AuthaGraph, mapalicious uses its own construction.
It divides each face into 256 small triangles, balances shape against area
when placing their corners on the sphere, then smooths the mesh. This keeps
shapes recognizable at the cost of some variation in scale. For comparing
the areas of countries or habitats, choose an equal-area projection.

By default, `solve` tries both the **classic** rectangle (√3:1) and a **wide**
rectangle (4:√3) that can slide sideways to move the cut. Use `--frame classic`
or `--frame wide` to pick one. The solver generally favors shapes on land.
Use `--priority cuts` if keeping land together matters more. North can point
in different directions across the page, so follow the grid lines.

## Compare projections

Pass `--projection` to `solve`. The resulting orientation file tells `render`
which projection to draw. You can also pass `--projection` directly to
`render` to draw a map without searching.

| Projection | What it shows |
| --- | --- |
| `tetra-rect` (default) | A continuous rectangle with cuts only at the border |
| `equal-earth` | An equal-area world map with a curved outline |
| `lambert` | Two equal-area hemispheres, east and west |
| `lambert-polar` | Two equal-area hemispheres centered on the poles |
| `winkel-tripel` | A compromise between shape, area and distance |
| `butterfly` | A Cahill-style octahedron unfolded into wings |
| `dymaxion` | An icosahedron unfolded along edges chosen for your world |

To compare all seven, use `--all` on both commands. Each adds the projection
name to its output filenames. To quantify distortion, `measure` reports
Goldberg and Gott's six measures for the globe and for land alone.

```sh
world=fixtures/testworlds/earth-blue-marble.jpg
target/release/mapalicious solve "$world" --all -o views.json
target/release/mapalicious render "$world" --all --orientation views.json -o maps.png
target/release/mapalicious measure "$world" --orientation views-tetra-rect.json
```

## Rust library

The [mapalicious crate](crates/mapalicious/src/lib.rs) takes image and mask
data in memory. The CLI handles file formats and the web viewer draws with
WebGPU. Build the API documentation locally or run the workspace tests with
Cargo.

```sh
cargo doc -p mapalicious --no-deps --open
cargo test --workspace
```

The project grew out of Vesper's Python mapping tools. See the
[reference fixtures](fixtures/README.md) for how the implementations are
compared and the [execution plan](EXECUTION_PLAN.md) for design decisions
and release progress.

## License

The mapalicious code is licensed under the [GNU Affero General Public
License, version 3 only](LICENSE) (`AGPL-3.0-only`).

Third-party imagery and datasets retain their own terms. See the
[fixture documentation](fixtures/README.md) for sources and credits.
