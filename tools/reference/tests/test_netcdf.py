"""The NetCDF samples against their manifest.

The formulas are restated here rather than imported from make_netcdf.py, so that
a slip in the generator is not repeated by its test. Real files are cross-checked
with ncdump, a second reader of the same bytes.
"""

import hashlib
import json
import re
import shutil
import subprocess
from pathlib import Path

import numpy as np
import pytest

netCDF4 = pytest.importorskip("netCDF4")

ROOT = Path(__file__).resolve().parents[3]
DIR = ROOT / "fixtures" / "netcdf"
FILES = json.loads((DIR / "manifest.json").read_text())["files"]
SOURCES = json.loads((ROOT / "tools" / "reference" / "sources.json").read_text())
REFS = ROOT / "refs" / "exoplasim-T42"


def of(*outcomes, real=None):
    return [n for n, e in FILES.items() if e["outcome"] in outcomes
            and (real is None or n.startswith("real-") == real)]


def angle(lat, lon, lat0, lon0):
    a, o, b, p = map(np.deg2rad, (lat, lon, lat0, lon0))
    return np.rad2deg(np.arccos(np.clip(
        np.sin(a) * np.sin(b) + np.cos(a) * np.cos(b) * np.cos(o - p), -1, 1)))


def formula(quantity, lat, lon):
    a, o = np.deg2rad(lat), np.deg2rad(lon)
    field = (50 + 30 * np.sin(a) + 16 * np.cos(a) * np.sin(o) + 8 * np.cos(a) * np.cos(o)
             + 6 * np.sin(2 * a) * np.cos(2 * o))
    metres = np.round(1000 * (0.5 * np.sin(a) - 0.15 + np.cos(a)
                              * (np.sin(o) + 0.6 * np.cos(2 * o + np.pi / 3))))
    land = metres > 0
    surface = np.where(land & (angle(lat, lon, 30, 90) < 12), 2, land.astype(int))
    fraction = np.clip(0.5 + metres / 1000, 0, 1)
    return {
        "field": field,
        "elevation": metres,
        "surface_class": surface,
        "cover": np.select([surface == 2, surface == 0, lat >= 20, lat > -20], [3, 0, 1, 2], 5),
        "land_fraction": fraction,
        "land_percent": 100 * fraction,
        "ocean": 1 - land.astype(int),
        "land_binary": land.astype(int),
    }[quantity]


def wrap(lon):
    return (np.asarray(lon) + 180) % 360 - 180


def load(name, var):
    """(lat, lon, values as (lat, lon) with NaN where missing), following the
    manifest's axes and options the way a CLI would."""
    e = FILES[name]
    ax, at = e["axes"], e["options"].get("at", {})
    with netCDF4.Dataset(DIR / name) as ds:
        v = ds[var]
        assert list(v.dimensions) == ax["order"]
        data = np.ma.asarray(v[:]).astype(float).filled(np.nan)
        dims = list(v.dimensions)
        for d in [d for d in dims if d not in (ax["lat"]["dimension"], ax["lon"]["dimension"])]:
            assert d in at or data.shape[dims.index(d)] == 1, f"no choice for {d}"
            data = data.take(at.get(d, 0), axis=dims.index(d))
            dims.remove(d)
        if dims[0] == ax["lon"]["dimension"]:
            data = data.T
        lat = np.asarray(ds[ax["lat"]["variable"]][:], float)
        lon = np.asarray(ds[ax["lon"]["variable"]][:], float)
    assert data.shape == (len(lat), len(lon))
    for values, a in ((lat, ax["lat"]), (lon, ax["lon"])):
        assert len(values) == a["count"]
        np.testing.assert_allclose(values[[0, -1]], [a["first"], a["last"]], atol=1e-5)
    return lat, lon, data


def index(lat, lon, point):
    i = int(np.argmin(np.abs(lat - point["lat"])))
    d = np.abs(wrap(lon - point["lon"]))
    j = int(np.argmin(d))
    assert abs(lat[i] - point["lat"]) < 1e-5 and d[j] < 1e-5, point
    return i, j


def check_points(name, lat, lon, data):
    e = FILES[name]
    for p in e["points"]:
        if p.get("outside"):
            # Farther from the grid than a cell.
            assert np.min(np.abs(lat - p["lat"])) > 5 or np.min(np.abs(wrap(lon - p["lon"]))) > 5
            continue
        got = data[index(lat, lon, p)]
        if p["missing"]:
            assert p["value"] is None and np.isnan(got), (name, p, got)
        else:
            assert got == pytest.approx(p["value"], abs=e["tolerance"]), (name, p)


def test_manifest_covers_every_file():
    assert set(FILES) == {p.name for p in DIR.iterdir()} - {"manifest.json"}
    assert {e["outcome"] for e in FILES.values()} == {
        "draws", "needs-choice", "unsupported", "invalid"}


def test_total_size():
    assert sum(p.stat().st_size for p in DIR.iterdir()) < 3 << 20


@pytest.mark.parametrize("name", of("draws", "needs-choice", real=False))
def test_synthetic_values_follow_the_formula(name):
    e = FILES[name]
    lat, lon, data = load(name, e["variable"])
    o, a = np.meshgrid(lon, lat)
    want = formula(e["quantity"], a, wrap(o)).astype(float)
    if e["step"] is not None:
        want = np.round((want - e["offset"]) / e["step"]) * e["step"] + e["offset"]
    # A slice t, k of the extra dimensions is offset so that they differ.
    at = e["options"].get("at", {})
    want = want + 1000 * at.get("time", 0) + 100 * at.get("level", 0)
    missing = angle(a, o, 20, -60) < 25 if name.startswith(("missing-", "unsigned-")) else \
        np.zeros(a.shape, bool)
    np.testing.assert_array_equal(np.isnan(data), missing)
    if missing.any():
        assert missing.sum() > 10
    np.testing.assert_allclose(data[~missing], want[~missing], rtol=0, atol=e["tolerance"])
    check_points(name, lat, lon, data)


def spacing(lat):
    n = len(lat)
    gauss = np.rad2deg(np.arcsin(np.polynomial.legendre.leggauss(n)[0]))
    if np.allclose(np.sort(lat), gauss, rtol=0, atol=1e-3):
        return "gaussian"
    assert np.allclose(np.diff(lat), np.diff(lat)[0], rtol=0, atol=1e-4)
    return "even"


@pytest.mark.parametrize("name", of("draws", "needs-choice"))
def test_latitude_spacing(name):
    lat, _, _ = load(name, FILES[name]["variable"])
    assert FILES[name]["axes"]["lat"]["spacing"] == spacing(lat)


def test_layouts_hold_what_they_claim():
    lat = {n: load(n, "field")[0] for n in ("base.nc", "lat-south-north.nc", "lat-poles.nc")}
    assert lat["base.nc"][0] > 0 > lat["lat-south-north.nc"][0]
    assert lat["lat-poles.nc"][0] == 90 and lat["lat-poles.nc"][-1] == -90
    assert load("lon-from-0.nc", "field")[1].min() > 0
    lon, data = load("lon-cyclic.nc", "field")[1:]
    assert lon[-1] - lon[0] == 360
    np.testing.assert_allclose(data[:, 0], data[:, -1], atol=1e-5)
    assert FILES["dims-lon-lat.nc"]["axes"]["order"] == ["lon", "lat"]
    assert any(p.get("outside") for p in FILES["regional.nc"]["points"])
    for name in ("missing-both.nc", "missing-fillvalue.nc", "unsigned-byte.nc"):
        gone = {p["name"] for p in FILES[name]["points"] if p["missing"]}
        assert gone == {"hole_west", "hole_east"}


def test_missing_value_attributes_are_both_used():
    with netCDF4.Dataset(DIR / "missing-both.nc") as ds:
        v = ds["field"]
        v.set_auto_maskandscale(False)
        assert v._FillValue != v.missing_value
        for marker in (v._FillValue, v.missing_value):
            assert (v[:] == marker).sum() > 5


def test_unsigned_bytes_need_the_attribute():
    with netCDF4.Dataset(DIR / "unsigned-byte.nc") as ds:
        v = ds["field"]
        v.set_auto_maskandscale(False)
        assert v.dtype == np.int8 and v._Unsigned == "true" and (v[:] < -1).any()


CONTAINERS = {
    "base.nc": ("NETCDF3_CLASSIC", "float32"),
    "format-64bit-offset.nc": ("NETCDF3_64BIT_OFFSET", "float64"),
    "format-cdf5.nc": ("NETCDF3_64BIT_DATA", "int32"),
    "format-netcdf4-classic.nc": ("NETCDF4_CLASSIC", "int16"),
    "format-netcdf4-deflate.nc": ("NETCDF4", "float64"),
    "format-netcdf4-bigendian.nc": ("NETCDF4", "float32"),
    "format-netcdf4-strings.nc": ("NETCDF4", "float32"),
    "type-int8.nc": ("NETCDF3_CLASSIC", "int8"),
}


@pytest.mark.parametrize("name", CONTAINERS)
def test_containers(name):
    with netCDF4.Dataset(DIR / name) as ds:
        v = ds["field"]
        assert (ds.data_model, v.dtype.name) == CONTAINERS[name]
        if "deflate" in name:
            assert v.filters()["zlib"] and v.filters()["shuffle"] and v.chunking() == [10, 20]
        if "bigendian" in name:
            assert v.endian() == "big"
    if "strings" in name and shutil.which("ncdump"):
        assert "string field:units" in ncdump("-h", DIR / name)


def drawable(ds, e):
    """Numeric variables that lie on both the latitude and longitude dimension."""
    axes = {e["axes"]["lat"]["dimension"], e["axes"]["lon"]["dimension"]}
    return {n for n, v in ds.variables.items()
            if axes <= set(v.dimensions) and v.dtype.kind in "fiu"}


@pytest.mark.parametrize("name", of("draws", "needs-choice"))
def test_outcome_matches_the_number_of_choices(name):
    e = FILES[name]
    with netCDF4.Dataset(DIR / name) as ds:
        found = drawable(ds, e)
        extra = [d for d in ds[e["variable"]].dimensions
                 if d not in (e["axes"]["lat"]["dimension"], e["axes"]["lon"]["dimension"])
                 and len(ds.dimensions[d]) > 1]
    if e["outcome"] == "draws":
        assert found == {e["variable"]} and not extra and not e["options"]
    else:
        assert e["options"] and e["reason"]
        assert len(found) > 1 or extra or e["axes"]["lat"]["found_by"] == "override"
    if "candidates" in e:
        assert found == set(e["candidates"])


LAND = [n for n, e in FILES.items() if "land" in e]


def apply(when, data):
    if when.startswith("in "):
        return np.isin(data, [float(v) for v in when[3:].split(",")])
    op, value = when.split()
    return {"==": np.equal, ">": np.greater, ">=": np.greater_equal}[op](data, float(value))


@pytest.mark.parametrize("name", LAND)
def test_land(name):
    e = FILES[name]
    spec = e["land"]
    lat, lon, data = load(name, spec["options"]["land_var"])
    land = apply(spec["options"]["land_when"], data)
    for p in spec["points"]:
        assert land[index(lat, lon, p)] == p["land"], p
    assert {p["land"] for p in spec["points"]} == {True, False}
    weight = np.cos(np.deg2rad(lat))[:, None] * np.ones(len(lon))
    assert np.sum(weight * land) / np.sum(weight) == pytest.approx(spec["area_fraction"], abs=1e-6)
    if e["quantity"]:  # synthetic: the truth is the formula, whichever the variable
        o, a = np.meshgrid(lon, lat)
        if e["quantity"] == "surface_class":
            truth = formula("surface_class", a, o) == 1  # inland water is not land here
        elif e["quantity"] == "cover":
            truth = np.isin(formula("cover", a, o), [1, 2, 5])
        else:
            truth = formula("elevation", a, o) > 0
        np.testing.assert_array_equal(land, truth)
    with netCDF4.Dataset(DIR / name) as ds:
        claims = [n for n, v in ds.variables.items()
                  if getattr(v, "standard_name", "") in ("land_binary_mask", "land_area_fraction")]
    assert spec["auto"] == (None if not claims else claims[0] if len(claims) == 1 else "ambiguous")
    if "wrong_variable" in spec:
        wrong = spec["wrong_variable"]
        other = apply(spec["options"]["land_when"], load(name, wrong["land_var"])[2])
        for p in wrong["points"]:
            assert other[index(lat, lon, p)] == p["land"], p
        assert [p["land"] for p in wrong["points"]] != [p["land"] for p in spec["points"]]


@pytest.mark.parametrize("name", of("unsupported"))
def test_unsupported_files_are_what_they_say(name):
    assert FILES[name]["reason"]
    with netCDF4.Dataset(DIR / name) as ds:
        v = ds.variables
        if "odds" in name:
            assert list(ds.groups) == ["inner"] and list(ds.enumtypes) == ["kind"]
            assert v["names"].dtype is str and v["huge"].size > 1 << 28
        elif "curvilinear" in name:
            assert v["lat"].ndim == v["lon"].ndim == 2
        elif "rotated" in name:
            assert v["rotated_pole"].grid_mapping_name == "rotated_latitude_longitude"
            assert v["field"].dimensions == ("rlat", "rlon") and v["rlat"].axis == "Y"
        elif "mesh-coordinates" in name:
            assert v["lat"].dimensions == v["lon"].dimensions == v["field"].dimensions
        elif "mesh" in name:
            assert list(v) == ["elevation_km"] and v["elevation_km"].ndim == 1
        elif "projected" in name:
            assert v["x"].units == v["y"].units == "m"
        elif "no-coordinates" in name:
            assert list(v) == ["field"]
        else:
            assert not [x for x in v.values() if x.ndim >= 2 and x.dtype.kind in "fiu"]


def classic_end(data):
    """Where a classic (CDF1) file's header says its last fixed variable ends."""
    assert data[:4] == b"CDF\x01"
    at = 8

    def word():
        nonlocal at
        at += 4
        return int.from_bytes(data[at - 4:at], "big")

    def skip(n):
        nonlocal at
        at += (n + 3) // 4 * 4

    def name():
        skip(word())

    def attributes():
        word()
        for _ in range(word()):
            name()
            size = {1: 1, 2: 1, 3: 2, 4: 4, 5: 4, 6: 8}[word()]
            skip(size * word())

    word()
    sizes = []
    for _ in range(word()):
        name()
        sizes.append(word())
    attributes()
    word()
    end = 0
    for _ in range(word()):
        name()
        shape = [sizes[word()] for _ in range(word())]
        attributes()
        width = {1: 1, 2: 1, 3: 2, 4: 4, 5: 4, 6: 8}[word()]
        word()  # vsize, which is capped and so not to be trusted
        end = max(end, word() + width * int(np.prod(shape)))
    return end


def test_invalid_files():
    assert set(of("invalid")) == {
        "invalid-truncated-classic.nc", "invalid-truncated-hdf5.nc", "invalid-magic.nc",
        "invalid-empty.nc", "invalid-dimension.nc"}
    good = (DIR / "base.nc").read_bytes()
    assert classic_end(good) == len(good)
    # The C library reads a short classic file without complaint, so the
    # inconsistency has to be shown from the header.
    short = (DIR / "invalid-truncated-classic.nc").read_bytes()
    assert classic_end(short) > len(short) and good.startswith(short)
    lies = (DIR / "invalid-dimension.nc").read_bytes()
    assert len(lies) == len(good) and classic_end(lies) > len(lies)
    assert (DIR / "invalid-empty.nc").stat().st_size == 0
    for name in set(of("invalid")) - {"invalid-truncated-classic.nc"}:
        with pytest.raises(OSError):
            netCDF4.Dataset(DIR / name)


def ncdump(*args):
    return subprocess.run(["ncdump", *map(str, args)], check=True, capture_output=True,
                          text=True).stdout


def dumped(path, var):
    """A variable's stored values as ncdump prints them; "_" is fill."""
    text = ncdump("-p", "9,17", "-v", var, path).split("\ndata:\n")[1]
    body = re.search(rf"\b{var} =(.*?);", text, re.S)[1]
    return np.array([np.nan if t.strip() == "_" else float(t) for t in body.split(",")])


@pytest.mark.skipif(not shutil.which("ncdump"), reason="ncdump is not installed")
@pytest.mark.parametrize("name", of("draws", "needs-choice", real=True))
def test_real_files_against_ncdump(name):
    e = FILES[name]
    ax = e["axes"]
    lat = dumped(DIR / name, ax["lat"]["variable"])
    lon = dumped(DIR / name, ax["lon"]["variable"])
    # None of these files is packed, so the stored values are the values.
    data = dumped(DIR / name, e["variable"]).reshape(len(lat), len(lon))
    check_points(name, lat, lon, data)


def test_real_files_are_right_about_geography():
    """Known facts, independent of any reader of these files."""
    def at(name, var, a, o):
        lat, lon, data = load(name, var)
        return data[np.argmin(np.abs(lat - a)), np.argmin(np.abs(wrap(lon - o)))]

    for place, land in [((23, 10), True), ((0, -140), False), ((-80, 0), True), ((30, -40), False),
                        ((60, 100), True)]:
        assert at("real-ncep-land.nc", "land", *place) == land, place
        assert (at("real-etopo120.nc", "ROSE", *place) > 0) == land, place
    assert at("real-etopo120.nc", "ROSE", 33, 89) > 3000


@pytest.mark.parametrize("key,name", [("ncep-land", "real-ncep-land.nc"),
                                      ("etopo120", "real-etopo120.nc")])
def test_public_files_are_unmodified(key, name):
    assert hashlib.sha256((DIR / name).read_bytes()).hexdigest() == SOURCES[key]["sha256"]


@pytest.mark.skipif(not REFS.exists() or not shutil.which("ncdump"), reason="needs refs/")
def test_vesper_cut_against_its_source():
    for var in ("lat", "lon", "elevation_km", "land_mask", "surface_class"):
        np.testing.assert_array_equal(dumped(DIR / "real-vesper-planet.nc", var),
                                      dumped(REFS / "planet.nc", var))
    # The export's flat binaries are a route that touches no NetCDF code.
    fields = json.loads((REFS / "manifest.json").read_text())["grid"]["fields"]
    field = next(f for f in fields if f["name"] == "surface_class")
    raw = np.fromfile(REFS / field["path"], dtype=field["dtype"])
    np.testing.assert_array_equal(dumped(DIR / "real-vesper-planet.nc", "surface_class"), raw)
