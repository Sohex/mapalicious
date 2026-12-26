"""Build the NetCDF samples under fixtures/netcdf/, or check them.

    uv run --project tools/reference python -I tools/reference/make_netcdf.py
    ... make_netcdf.py --check

Most files are one synthetic world saved in many layouts, so a reader can be
held to the same answer for all of them. The expected values come from the
formulas below, never from reading a file back. The real files need the
downloads of fetch_sources.py (public) or refs/ (Vesper), and their expected
values come from netCDF4. --check exits 1 on a difference and 2 if it could not
check something.

This file reads downloaded data, so it is run with -I and imports no sibling.
"""

from __future__ import annotations

import argparse
import filecmp
import hashlib
import json
import sys
import tempfile
from pathlib import Path

import netCDF4
import numpy as np

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
OUT = ROOT / "fixtures" / "netcdf"
DOWNLOADS = HERE / "downloads"
REFS = ROOT / "refs" / "exoplasim-T42"
SOURCES = json.loads((HERE / "sources.json").read_text())

NLAT, NLON = 36, 72
CENTRED_LAT = 87.5 - 5.0 * np.arange(NLAT)  # north to south
CENTRED_LON = -177.5 + 5.0 * np.arange(NLON)
GAUSSIAN_LAT = np.rad2deg(np.arcsin(np.polynomial.legendre.leggauss(NLAT)[0]))[::-1]


# --------------------------------------------------------------------------
# The world. Degrees in; see fixtures/README.md. Deliberately without any
# symmetry, so that a flipped, rolled or transposed grid gives other values.


def field(lat, lon):
    a, o = np.deg2rad(lat), np.deg2rad(lon)
    return (50.0 + 30.0 * np.sin(a) + 16.0 * np.cos(a) * np.sin(o)
            + 8.0 * np.cos(a) * np.cos(o) + 6.0 * np.sin(2 * a) * np.cos(2 * o))


def elevation(lat, lon):
    """Whole metres, so that an int16 file holds it exactly."""
    a, o = np.deg2rad(lat), np.deg2rad(lon)
    return np.round(1000.0 * (0.5 * np.sin(a) - 0.15
                              + np.cos(a) * (np.sin(o) + 0.6 * np.cos(2 * o + np.pi / 3))))


def angle_from(lat, lon, lat0, lon0):
    a, o, b, p = map(np.deg2rad, (lat, lon, lat0, lon0))
    c = np.sin(a) * np.sin(b) + np.cos(a) * np.cos(b) * np.cos(o - p)
    return np.rad2deg(np.arccos(np.clip(c, -1, 1)))


def surface_class(lat, lon):
    """0 ocean, 1 land, 2 inland water."""
    land = elevation(lat, lon) > 0
    return np.where(land & (angle_from(lat, lon, 30, 90) < 12), 2, np.where(land, 1, 0))


def cover(lat, lon):
    """0 ocean, 3 inland water; land is 1, 2 or 5 by latitude."""
    s = surface_class(lat, lon)
    by_lat = np.where(lat >= 20, 1, np.where(lat > -20, 2, 5))
    return np.where(s == 1, by_lat, np.where(s == 2, 3, 0))


def land_fraction(lat, lon):
    return np.clip(0.5 + elevation(lat, lon) / 1000.0, 0.0, 1.0)


def elevation_sign_mask(lat, lon):
    """The trap: floods a dry closed basin that is land, like planet.nc's."""
    return np.where(angle_from(lat, lon, 45, 90) < 20, 0, elevation(lat, lon) > 0)


HOLE = (20.0, -60.0, 25.0)  # lat, lon, radius of the region with no data


def hole(lat, lon):
    return angle_from(lat, lon, HOLE[0], HOLE[1]) < HOLE[2]


# --------------------------------------------------------------------------
# Named places. Each file is asked about the grid node nearest to each.

PLACES = {
    "north": (72, -100), "east": (12, 100), "southwest": (-33, -130),
    "dateline_west": (2, 178), "dateline_east": (2, -178), "greenwich": (-47, 1),
    "south": (-86, 37), "hole_west": (20, -68), "hole_east": (20, -52),
    "inland": (30, 90), "basin": (47, 90),
}


def wrap(lon):
    return (np.asarray(lon) + 180.0) % 360.0 - 180.0


def nodes(lat, lon):
    """name -> (row, col) in the coordinate arrays of a file."""
    return {name: (int(np.argmin(np.abs(lat - a))), int(np.argmin(np.abs(wrap(lon - o)))))
            for name, (a, o) in PLACES.items()}


def num(v):
    """A JSON number, short enough to be stable and far inside every tolerance."""
    v = round(float(v), 7)
    return int(v) if v == int(v) else v


def points(lat, lon, value, missing=None, outside=False):
    """Expected values of `value(lat, lon)` at the named places. With `outside`
    (a regional file), places off the grid are listed as such."""
    out = []
    half = 2.5
    for name, (i, j) in nodes(lat, lon).items():
        a, o = PLACES[name]
        if outside and (abs(lat[i] - a) > half * 2 or abs(wrap(lon[j] - o)) > half * 2):
            out.append({"name": name, "lat": a, "lon": o, "value": None, "outside": True})
            continue
        a, o = float(lat[i]), float(wrap(lon[j]))
        gone = missing is not None and bool(missing(a, o))
        out.append({"name": name, "lat": num(a), "lon": num(o),
                    "value": None if gone else num(value(a, o)), "missing": gone})
    return out


def area_fraction(predicate, lat=CENTRED_LAT, lon=CENTRED_LON):
    o, a = np.meshgrid(lon, lat)
    w = np.cos(np.deg2rad(a))
    return num(np.sum(w * predicate(a, o)) / np.sum(w))


# --------------------------------------------------------------------------
# Writing


def write(path, fmt, dims, variables, attrs=None, unlimited=()):
    """`variables`: (name, dtype, dims, raw values, attributes, extra keywords).
    The values are what is stored: packing is done by the caller."""
    with netCDF4.Dataset(path, "w", format=fmt) as ds:
        if attrs:
            ds.setncatts(attrs)
        for name, size in dims.items():
            ds.createDimension(name, None if name in unlimited else size)
        for name, dtype, vdims, values, vattrs, kw in variables:
            vattrs = dict(vattrs)
            fill = vattrs.pop("_FillValue", False)
            v = ds.createVariable(name, dtype, vdims, fill_value=fill, **kw)
            v.set_auto_maskandscale(False)
            v.set_auto_chartostring(False)
            for key, val in vattrs.items():
                if isinstance(val, list) and val and isinstance(val[0], str):
                    v.setncattr_string(key, val[0])  # NC_STRING, not NC_CHAR
                else:
                    v.setncattr(key, val)
            if values is not None:
                v[...] = values


CF_LAT = {"units": "degrees_north", "standard_name": "latitude", "axis": "Y"}
CF_LON = {"units": "degrees_east", "standard_name": "longitude", "axis": "X"}
FIELD = {"units": "K", "long_name": "synthetic field"}


def axes(lat, lon, lat_name, lon_name, found_by, order, spacing="even", dims=None):
    def one(name, dim, values):
        return {"variable": None if found_by == "none" else name, "dimension": dim,
                "found_by": found_by, "count": len(values),
                "first": num(values[0]), "last": num(values[-1])}
    d = dims or (lat_name, lon_name)
    return {"lat": dict(one(lat_name, d[0], lat), spacing=spacing),
            "lon": one(lon_name, d[1], lon), "order": list(order)}


class Set:
    def __init__(self, out):
        self.out, self.files = out, {}

    def add(self, name, tests, outcome="draws", **entry):
        self.files[name] = dict(tests=tests, outcome=outcome, **entry)

    def grid(self, name, tests, *, lat=CENTRED_LAT, lon=CENTRED_LON, fmt="NETCDF3_CLASSIC",
             dtype="f4", step=None, offset=0.0, names=("lat", "lon"), coord_attrs=(CF_LAT, CF_LON),
             found_by="cf", swap=False, attrs=None, value=field, missing=None, fill=None,
             var="field", spacing="even", quantity="field", coord_dtype="f8", data=None,
             outcome="draws", outside=False, coords=True, options=None, kw=None,
             global_attrs=None, file_extra=None, extra=None):
        """One variable on a lat/lon grid. `step` and `offset` quantise: what is
        stored is (value - offset) / step, and a reader must give back
        stored * step + offset."""
        o, a = np.meshgrid(lon, lat)
        true = value(a, o).astype(float)

        def decoded(p, q):
            v = value(p, q)
            return v if step is None else np.round((v - offset) / step) * step + offset

        stored = true if step is None else np.round((true - offset) / step)
        if data is not None:
            stored = data(stored, a, o)
        lat_name, lon_name = names
        order = (lon_name, lat_name) if swap else (lat_name, lon_name)
        variables = []
        if coords:
            for n, values, ca in zip(names, (lat, lon), coord_attrs):
                variables.append((n, coord_dtype, (n,), values, ca, {}))
        variables.append((var, dtype, order, stored.T if swap else stored,
                          dict(FIELD if attrs is None else attrs), kw or {}))
        dims = {order[0]: len(lon) if swap else len(lat), order[1]: len(lat) if swap else len(lon)}
        write(self.out / name, fmt, dims, variables + (file_extra or []), global_attrs)
        self.add(name, tests, outcome, variable=var, quantity=quantity, format=fmt,
                 options=options or {},
                 axes=axes(lat, lon, lat_name, lon_name, found_by, order, spacing),
                 units=(FIELD if attrs is None else attrs).get("units"),
                 step=step, offset=offset if step is not None else None,
                 tolerance=1e-5 if step is None else 1e-6,
                 points=points(lat, lon, decoded, missing, outside), **(extra or {}))


# --------------------------------------------------------------------------
# One field, many layouts


def layouts(s):
    north, east = CENTRED_LAT, CENTRED_LON
    south, from0 = north[::-1], 2.5 + 5.0 * np.arange(NLON)
    s.grid("base.nc", "reference layout: (lat, lon), north to south, longitudes from -177.5, CF axes")
    s.grid("lat-south-north.nc", "latitudes south to north", lat=south)
    s.grid("lon-from-0.nc", "longitudes from 0 to 360", lon=from0)
    s.grid("lon-from-102.nc", "longitudes from an arbitrary start, running past 360",
           lon=102.5 + 5.0 * np.arange(NLON))
    s.grid("dims-lon-lat.nc", "dimension order (lon, lat)", swap=True)
    s.grid("combined-flipped.nc", "(lon, lat), south to north, longitudes from 0, together",
           swap=True, lat=south, lon=from0)
    s.grid("lat-gaussian.nc", "uneven Gaussian latitudes, the field evaluated at them",
           lat=GAUSSIAN_LAT, spacing="gaussian")
    s.grid("lat-poles.nc", "latitudes include both poles", lat=90.0 - 5.0 * np.arange(NLAT + 1))
    s.grid("lon-cyclic.nc", "0 and 360 both present, holding the same column",
           lon=5.0 * np.arange(NLON + 1))
    s.grid("regional.nc", "regional coverage: the rest is background, and the solver warns",
           lat=north[6:24], lon=east[28:52], outside=True,
           extra={"coverage": "regional"})
    s.grid("regional-dateline.nc", "regional coverage crossing the antimeridian, longitudes from 0",
           lat=north[12:24], lon=from0[24:48], outside=True, extra={"coverage": "regional"})


# --------------------------------------------------------------------------
# Numbers: packing and missing values


def numbers(s):
    packed = {**FIELD, "scale_factor": 0.01, "add_offset": 50.0}
    pack = dict(dtype="i2", step=0.01, offset=50.0)
    s.grid("packed-int16.nc", "int16 with scale_factor and add_offset", attrs=packed, **pack)

    def put(where_value):
        def f(stored, a, o):
            out = stored.copy()
            for where, v in where_value:
                out[where(a, o)] = v
            return out
        return f

    s.grid("missing-fillvalue.nc", "_FillValue on packed int16 (compared before unpacking)",
           attrs={**packed, "_FillValue": np.int16(-32767)}, data=put([(hole, -32767)]),
           missing=hole, **pack)
    s.grid("missing-missingvalue.nc", "missing_value only",
           attrs={**FIELD, "missing_value": np.float32(-999.0)}, data=put([(hole, -999.0)]),
           missing=hole)
    s.grid("missing-both.nc", "_FillValue west of 60W and a different missing_value east of it",
           attrs={**packed, "_FillValue": np.int16(-32767), "missing_value": np.int16(-32766)},
           data=put([(lambda a, o: hole(a, o) & (o < HOLE[1]), -32767),
                     (lambda a, o: hole(a, o) & (o >= HOLE[1]), -32766)]),
           missing=hole, **pack)
    s.grid("missing-nan.nc", "NaN as missing, with no attribute saying so",
           data=put([(hole, np.nan)]), missing=hole)
    s.grid("missing-nan-fillvalue.nc", "_FillValue = NaN", fmt="NETCDF4",
           attrs={**FIELD, "_FillValue": np.float32(np.nan)}, data=put([(hole, np.nan)]),
           missing=hole)

    # Stored value 0..250 in a signed byte, as netCDF-3 has to. 255 is fill.
    def as_signed(stored, a, o):
        out = stored.astype(np.int64)
        out[hole(a, o)] = 255
        return out.astype(np.uint8).view(np.int8)

    s.grid("unsigned-byte.nc", "unsigned bytes in a signed type via _Unsigned, packed, with fill",
           dtype="i1", step=0.5, offset=-20.0, data=as_signed, missing=hole,
           attrs={**FIELD, "_Unsigned": "true", "scale_factor": 0.5, "add_offset": -20.0,
                  "_FillValue": np.int8(-1)})


# --------------------------------------------------------------------------
# Finding the axes


def finding(s):
    s.grid("axes-units.nc", "axes known only by CF units, under unhelpful names",
           names=("a", "b"), coord_attrs=({"units": "degrees_north"}, {"units": "degrees_east"}))
    s.grid("axes-standard-name.nc", "axes known only by standard_name", names=("a", "b"),
           coord_attrs=({"standard_name": "latitude"}, {"standard_name": "longitude"}))
    s.grid("axes-axis-attr.nc", "axes known only by the axis attribute", names=("a", "b"),
           coord_attrs=({"axis": "Y"}, {"axis": "X"}))
    for name, names in (("axes-names-lat-lon.nc", ("lat", "lon")),
                        ("axes-names-long.nc", ("latitude", "longitude")),
                        ("axes-names-y-x.nc", ("y", "x"))):
        s.grid(name, f"axes with the common names {names[0]!r} and {names[1]!r}, no attributes",
               names=names, coord_attrs=({}, {}), found_by="name")
    s.grid("axes-override.nc", "axes only identifiable by --lat-var and --lon-var",
           names=("coord_1", "coord_2"), coord_attrs=({}, {}), found_by="override",
           outcome="needs-choice", options={"lat_var": "coord_1", "lon_var": "coord_2"},
           extra={"reason": "cannot tell which variables are latitude and longitude"})
    s.grid("no-coordinates.nc", "a grid with no coordinate variables: its place is unknown",
           names=("y", "x"), coords=False, found_by="none", outcome="unsupported",
           extra={"reason": "no coordinate variables"})


# --------------------------------------------------------------------------
# Containers and types


def containers(s):
    deflate = dict(compression="zlib", complevel=4, shuffle=True, chunksizes=(10, 20))
    s.grid("format-64bit-offset.nc", "64-bit offset (CDF2), f64", fmt="NETCDF3_64BIT_OFFSET",
           dtype="f8")
    s.grid("format-cdf5.nc", "64-bit data (CDF5), i32 packed", fmt="NETCDF3_64BIT_DATA",
           dtype="i4", step=0.001,
           attrs={**FIELD, "scale_factor": 0.001, "add_offset": 0.0})
    s.grid("format-netcdf4-classic.nc", "NetCDF-4 classic model, i16 packed, f32 coordinates",
           fmt="NETCDF4_CLASSIC", dtype="i2", step=0.01, coord_dtype="f4",
           attrs={**FIELD, "scale_factor": 0.01, "add_offset": 0.0})
    s.grid("format-netcdf4-deflate.nc", "NetCDF-4 with deflate, shuffle and chunks that do not "
           "divide the grid, f64", fmt="NETCDF4", dtype="f8", kw=deflate)
    big = dict(endian="big")
    s.grid("format-netcdf4-bigendian.nc", "NetCDF-4 with big-endian storage, f32", fmt="NETCDF4",
           dtype=">f4", kw=big)
    s.grid("format-netcdf4-strings.nc", "attributes stored as NC_STRING rather than characters",
           fmt="NETCDF4", attrs={"units": ["K"], "long_name": ["synthetic field"]},
           coord_attrs=({"units": ["degrees_north"]}, {"units": ["degrees_east"]}))
    # netCDF4 wants a list for NC_STRING; the manifest wants the text.
    s.files["format-netcdf4-strings.nc"]["units"] = "K"
    s.grid("type-int8.nc", "signed bytes, unpacked", dtype="i1", step=1.0,
           data=lambda stored, a, o: stored.astype(np.int8))


# --------------------------------------------------------------------------
# Extra dimensions and several variables


def slices(s):
    lat, lon = CENTRED_LAT, CENTRED_LON
    o, a = np.meshgrid(lon, lat)
    f = field(a, o)
    coords = [("lat", "f8", ("lat",), lat, CF_LAT, {}), ("lon", "f8", ("lon",), lon, CF_LON, {})]
    times = ("time", "f8", ("time",), [0.0, 31.0, 59.0],
             {"units": "days since 2000-01-01", "standard_name": "time", "axis": "T"}, {})
    levels = ("level", "f8", ("level",), [1000.0, 500.0],
              {"units": "hPa", "positive": "down", "axis": "Z"}, {})
    four = np.stack([np.stack([f + 1000 * t + 100 * k for k in range(2)]) for t in range(3)])

    def entry(name, tests, order, outcome, options, extra_dims, **more):
        s.add(name, tests, outcome, variable="field", quantity="field", format="NETCDF3_CLASSIC",
              options=options, axes=axes(lat, lon, "lat", "lon", "cf", order), units="K",
              step=None, offset=None, extra_dimensions=extra_dims,
              tolerance=2.5e-4,  # half a step of f32 at these magnitudes
              **more)

    order = ("time", "level", "lat", "lon")
    dims = {"time": 3, "level": 2, "lat": NLAT, "lon": NLON}
    # Two record variables, so that the classic format interleaves their records.
    other = ("other_time", "f4", order, -four, FIELD, {})
    write(s.out / "extra-dims.nc", "NETCDF3_CLASSIC", dims,
          [times, levels, *coords, ("field", "f4", order, four, FIELD, {}), other],
          unlimited=("time",))
    entry("extra-dims.nc", "time (unlimited) and level, two variables: slice t, k is field + "
          "1000 t + 100 k, and other_time its negative", order, "needs-choice",
          {"var": "field", "at": {"time": 2, "level": 1}},
          [{"name": "time", "size": 3}, {"name": "level", "size": 2}],
          reason="choose a variable, a time and a level",
          points=points(lat, lon, lambda p, q: field(p, q) + 2100))

    order = ("lon", "lat", "time")
    write(s.out / "extra-dim-trailing.nc", "NETCDF3_CLASSIC", {"lon": NLON, "lat": NLAT, "time": 3},
          [times, *coords,
           ("field", "f4", order, np.stack([f.T + 1000 * t for t in range(3)], -1), FIELD, {})])
    entry("extra-dim-trailing.nc", "the extra dimension last: (lon, lat, time)", order,
          "needs-choice", {"at": {"time": 1}}, [{"name": "time", "size": 3}],
          reason="choose a time", points=points(lat, lon, lambda p, q: field(p, q) + 1000))

    order = ("time", "lat", "lon")
    write(s.out / "time-length-1.nc", "NETCDF3_CLASSIC", {"time": 1, "lat": NLAT, "lon": NLON},
          [(*times[:3], [59.0], times[4], {}), *coords, ("field", "f4", order, f[None], FIELD, {})],
          unlimited=("time",))
    entry("time-length-1.nc", "a time of length 1 needs no choice", order, "draws", {},
          [{"name": "time", "size": 1}], points=points(lat, lon, field))

    order = ("lat", "lon")
    write(s.out / "candidates.nc", "NETCDF3_CLASSIC", {"lat": NLAT, "lon": NLON},
          [*coords, ("field", "f4", order, f, FIELD, {}),
           ("field_plus_200", "f4", order, f + 200, {"units": "K"}, {}),
           ("lat_bounds_like", "f4", ("lat",), lat, {}, {})])
    entry("candidates.nc", "several drawable variables (and one that is not): one must be chosen",
          order, "needs-choice", {"var": "field"}, [], reason="several variables can be drawn",
          candidates=["field", "field_plus_200"], points=points(lat, lon, field))


# --------------------------------------------------------------------------
# Land


def land_entry(var, when, predicate, auto=None, lat=CENTRED_LAT, lon=CENTRED_LON):
    """`auto` is what should happen with no --land-var: the variable used, None
    (stop and list candidates) or "ambiguous" (two claim to be land)."""
    return {"options": {"land_var": var, "land_when": when}, "auto": auto,
            "area_fraction": area_fraction(predicate),
            "points": [{"name": p["name"], "lat": p["lat"], "lon": p["lon"],
                        "land": bool(p["value"])}
                       for p in points(lat, lon, predicate)]}


def land(s):
    is1 = lambda a, o: surface_class(a, o) == 1
    above = lambda a, o: elevation(a, o) > 0
    classes = {"long_name": "surface type", "flag_values": np.array([0, 1, 2], "i1"),
               "flag_meanings": "ocean land inland_water"}
    common = dict(dtype="i1", step=1.0, data=lambda stored, a, o: stored.astype(np.int8))

    s.grid("land-classes.nc", "land as one class of several", var="surface_class",
           value=surface_class, attrs=classes, quantity="surface_class",
           extra={"categorical": True,
                  "land": land_entry("surface_class", "== 1", is1)}, **common)
    s.grid("land-several-classes.nc", "land as several classes", var="cover", value=cover,
           attrs={"long_name": "cover type"}, quantity="cover",
           extra={"categorical": True, "land": land_entry(
               "cover", "in 1,2,5", lambda a, o: np.isin(cover(a, o), [1, 2, 5]))}, **common)
    s.grid("land-fraction.nc", "land as a fraction from 0 to 1, no standard_name", var="lsm",
           value=land_fraction, attrs={"units": "1", "long_name": "land fraction"},
           quantity="land_fraction",
           extra={"land": land_entry("lsm", ">= 0.5",
                                     lambda a, o: land_fraction(a, o) >= 0.5)})
    s.grid("land-elevation.nc", "land as positive elevation, int16 metres", var="z",
           value=elevation, attrs={"units": "m", "long_name": "elevation"}, dtype="i2", step=1.0,
           quantity="elevation", extra={"land": land_entry("z", "> 0", above)})
    s.grid("land-ocean-mask.nc", "an ocean mask: land is 0", var="ocean",
           value=lambda a, o: 1 - above(a, o).astype(int), attrs={"long_name": "ocean mask"},
           quantity="ocean", extra={"categorical": True, "land": land_entry("ocean", "== 0", above)},
           **common)
    s.grid("land-binary-mask.nc", "CF standard_name land_binary_mask: used without being asked",
           var="mask", value=lambda a, o: above(a, o).astype(int),
           attrs={"standard_name": "land_binary_mask"}, quantity="land_binary",
           extra={"categorical": True,
                  "land": land_entry("mask", "== 1", above, auto="mask")}, **common)
    s.grid("land-area-fraction.nc", "CF standard_name land_area_fraction, in percent",
           var="sftlf", value=lambda a, o: 100 * land_fraction(a, o),
           attrs={"standard_name": "land_area_fraction", "units": "%"},
           quantity="land_percent", extra={"land": land_entry(
               "sftlf", ">= 50", lambda a, o: land_fraction(a, o) >= 0.5, auto="sftlf")})

    lat, lon = CENTRED_LAT, CENTRED_LON
    o, a = np.meshgrid(lon, lat)
    order = ("lat", "lon")
    coords = [("lat", "f8", ("lat",), lat, CF_LAT, {}), ("lon", "f8", ("lon",), lon, CF_LON, {})]
    grid_dims = {"lat": NLAT, "lon": NLON}

    def several(name, tests, variables, values, chosen, quantity, land_spec, reason, candidates):
        write(s.out / name, "NETCDF3_CLASSIC", grid_dims, coords + variables)
        units = next(v[4] for v in variables if v[0] == chosen).get("units")
        s.add(name, tests, "needs-choice", variable=chosen, quantity=quantity,
              format="NETCDF3_CLASSIC", options={"var": chosen},
              axes=axes(lat, lon, "lat", "lon", "cf", order), units=units, step=None,
              offset=None, tolerance=1e-6, reason=reason, candidates=candidates,
              points=points(lat, lon, values), land=land_spec)

    two = {"standard_name": "land_binary_mask"}
    pct = {"standard_name": "land_area_fraction", "units": "%"}
    several("land-two-candidates.nc",
            "two variables claim to be land (and disagree): neither may be picked silently",
            [("mask", "i1", order, above(a, o).astype(np.int8), two, {}),
             ("sftlf", "f4", order, 100.0 * is1(a, o), pct, {})],
            lambda p, q: above(p, q).astype(int), "mask", "land_binary",
            land_entry("mask", "== 1", above, auto="ambiguous"),
            "two land variables", ["mask", "sftlf"])

    trap = {"units": "1", "long_name": "Elevation-sign test only: 1 where elevation > 0. This is "
            "NOT the land/sea mask; use surface_class."}
    real = {"units": "1", "long_name": "Surface type: 0 ocean, 1 land, 2 inland water. "
            "AUTHORITATIVE for a land/sea mask."}
    several("land-trap.nc", "a variable called land_mask that says it is not the land mask",
            [("land_mask", "i4", order, elevation_sign_mask(a, o), trap, {}),
             ("surface_class", "i4", order, surface_class(a, o), real, {})],
            surface_class, "surface_class", "surface_class",
            land_entry("surface_class", "== 1", is1), "several variables can be drawn",
            ["land_mask", "surface_class"])
    s.files["land-trap.nc"]["land"]["wrong_variable"] = {
        "land_var": "land_mask",
        "points": land_entry("land_mask", "== 1", lambda p, q: elevation_sign_mask(p, q) == 1)
        ["points"]}


# --------------------------------------------------------------------------
# Kinds that must be recognised and explained


def unsupported(s):
    def add(name, tests, reason, dims, variables, fmt="NETCDF3_CLASSIC", attrs=None):
        write(s.out / name, fmt, dims, variables, attrs)
        s.add(name, tests, "unsupported", reason=reason, format=fmt, options={})

    ny, nx = 18, 36
    j, i = np.meshgrid(np.arange(nx), np.arange(ny))
    lat2 = -80 + 9.0 * i + 4.0 * np.sin(np.deg2rad(10 * j))
    lon2 = -175 + 10.0 * j + 6.0 * np.sin(np.deg2rad(20 * i))
    coords = {"coordinates": "lon lat"}
    add("unsupported-curvilinear.nc", "two-dimensional latitudes and longitudes",
        "curvilinear grid", {"y": ny, "x": nx},
        [("lat", "f8", ("y", "x"), lat2, {"units": "degrees_north", "standard_name": "latitude"}, {}),
         ("lon", "f8", ("y", "x"), lon2, {"units": "degrees_east", "standard_name": "longitude"}, {}),
         ("field", "f4", ("y", "x"), field(lat2, lon2), {**FIELD, **coords}, {})])

    # A real rotation, so the file is consistent: the grid's north pole is at
    # 39.25N 162W, as in the CORDEX European domain.
    rlat, rlon = -40 + 5.0 * np.arange(17), -50 + 5.0 * np.arange(21)
    rx, ry = np.meshgrid(np.deg2rad(rlon), np.deg2rad(rlat))
    pole_lat, pole_lon = np.deg2rad(39.25), -162.0
    true_lat = np.arcsin(np.sin(ry) * np.sin(pole_lat)
                         + np.cos(ry) * np.cos(rx) * np.cos(pole_lat))
    true_lon = wrap(pole_lon + np.rad2deg(np.arctan2(
        np.cos(ry) * np.sin(rx),
        np.cos(ry) * np.cos(rx) * np.sin(pole_lat) - np.sin(ry) * np.cos(pole_lat))) + 180)
    true_lat = np.rad2deg(true_lat)
    add("unsupported-rotated-pole.nc",
        "a rotated pole, whose rlat and rlon look like axes (axis Y and X, degrees)",
        "rotated pole", {"rlat": len(rlat), "rlon": len(rlon)},
        [("rlat", "f8", ("rlat",), rlat,
          {"units": "degrees", "standard_name": "grid_latitude", "axis": "Y"}, {}),
         ("rlon", "f8", ("rlon",), rlon,
          {"units": "degrees", "standard_name": "grid_longitude", "axis": "X"}, {}),
         ("lat", "f8", ("rlat", "rlon"), true_lat,
          {"units": "degrees_north", "standard_name": "latitude"}, {}),
         ("lon", "f8", ("rlat", "rlon"), true_lon,
          {"units": "degrees_east", "standard_name": "longitude"}, {}),
         ("rotated_pole", "S1", (), None,
          {"grid_mapping_name": "rotated_latitude_longitude",
           "grid_north_pole_latitude": 39.25, "grid_north_pole_longitude": -162.0}, {}),
         ("field", "f4", ("rlat", "rlon"), field(true_lat, true_lon),
          {**FIELD, **coords, "grid_mapping": "rotated_pole"}, {})])

    n = 500
    z = 1 - (2 * np.arange(n) + 1) / n
    mlat = np.rad2deg(np.arcsin(z))
    mlon = wrap(np.arange(n) * 137.50776405)
    add("unsupported-mesh.nc", "one value per mesh region and no coordinates",
        "per-region mesh with no coordinates", {"region": n},
        [("elevation_km", "f4", ("region",), elevation(mlat, mlon) / 1000, {"units": "km"}, {})])
    add("unsupported-mesh-coordinates.nc", "unstructured points: lat and lon along one dimension",
        "unstructured grid", {"cell": n},
        [("lat", "f8", ("cell",), mlat, CF_LAT | {"axis": "Y"}, {}),
         ("lon", "f8", ("cell",), mlon, CF_LON | {"axis": "X"}, {}),
         ("field", "f4", ("cell",), field(mlat, mlon), {**FIELD, **coords}, {})])

    y, x = 2_000_000.0 - 100_000.0 * np.arange(20), -1_500_000.0 + 100_000.0 * np.arange(30)
    add("unsupported-projected.nc", "a projected grid: axes called y and x, but in metres",
        "projected coordinates in metres", {"y": len(y), "x": len(x)},
        [("y", "f8", ("y",), y, {"units": "m", "standard_name": "projection_y_coordinate"}, {}),
         ("x", "f8", ("x",), x, {"units": "m", "standard_name": "projection_x_coordinate"}, {}),
         ("field", "f4", ("y", "x"), np.add.outer(np.arange(20.0), np.arange(30.0)), FIELD, {})])

    note = np.frombuffer(b"nothing to draw here".ljust(32, b" "), "S1")
    add("unsupported-text-only.nc", "only text", "nothing drawable", {"length": 32},
        [("note", "S1", ("length",), note, {}, {})])
    add("unsupported-scalar-only.nc", "only scalars", "nothing drawable", {},
        [("planet_radius", "f8", (), 6371.0, {"units": "km"}, {})])


def lookup3(data):
    """Bob Jenkins' hashlittle, which HDF5 checksums its object headers with."""
    word = 0xFFFFFFFF
    a = b = c = (0xDEADBEEF + len(data)) & word

    def rot(x, k):
        return (x << k | x >> (32 - k)) & word

    while True:
        x, y, z = (int.from_bytes(data[i:i + 4], "little") for i in (0, 4, 8))
        a, b, c = (a + x) & word, (b + y) & word, (c + z) & word
        data = data[12:]
        if not data:
            break
        a = (a - c) & word ^ rot(c, 4); c = (c + b) & word
        b = (b - a) & word ^ rot(a, 6); a = (a + c) & word
        c = (c - b) & word ^ rot(b, 8); b = (b + a) & word
        a = (a - c) & word ^ rot(c, 16); c = (c + b) & word
        b = (b - a) & word ^ rot(a, 19); a = (a + c) & word
        c = (c - b) & word ^ rot(b, 4); b = (b + a) & word
    for first, second, third in (("c", "b", 14), ("a", "c", 11), ("b", "a", 25), ("c", "b", 16),
                                 ("a", "c", 4), ("b", "a", 14), ("c", "b", 24)):
        state = {"a": a, "b": b, "c": c}
        state[first] = ((state[first] ^ state[second]) - rot(state[second], third)) & word
        a, b, c = state["a"], state["b"], state["c"]
    return c


def forget_times(path):
    """Zero the times HDF5 records in a user-defined type's header, and in no
    other object netCDF-4 makes here, so that the file is the same whenever it
    is written."""
    data = bytearray(path.read_bytes())
    at, found = data.find(b"OHDR"), 0
    while at >= 0:
        flags = data[at + 5]
        if data[at + 4] == 2 and flags & 0x20:
            size_at = at + 6 + 16 + (4 if flags & 0x10 else 0)
            width = 1 << (flags & 3)
            end = size_at + width + int.from_bytes(data[size_at:size_at + width], "little")
            assert lookup3(data[at:end]) == int.from_bytes(data[end:end + 4], "little")
            data[at + 6:at + 22] = bytes(16)
            data[end:end + 4] = lookup3(data[at:end]).to_bytes(4, "little")
            found += 1
        at = data.find(b"OHDR", at + 4)
    assert found == 1
    path.write_bytes(data)


def netcdf4_only(s):
    """What only NetCDF-4 can hold, none of which can be drawn: a group, a
    user-defined type, strings, and a grid bigger than is read, never written
    and so of no size on disk."""
    name, big = "nc4-odds.nc", 20_000
    with netCDF4.Dataset(s.out / name, "w", format="NETCDF4") as ds:
        kind = ds.createEnumType(np.uint8, "kind", {"sea": 0, "land": 1})
        for dim, size in (("lat", 2), ("lon", 4), ("big_lat", big), ("big_lon", big)):
            ds.createDimension(dim, size)
        for dim, units in (("lat", "degrees_north"), ("lon", "degrees_east"),
                           ("big_lat", "degrees_north"), ("big_lon", "degrees_east")):
            v = ds.createVariable(dim, "f8", (dim,),
                                  chunksizes=(100,) if dim.startswith("big") else None)
            v.units = units
        ds["lat"][:] = [45.0, -45.0]
        ds["lon"][:] = [0.0, 90.0, 180.0, 270.0]
        ds.createVariable("kinds", kind, ("lat", "lon"), fill_value=0)[:] = np.ones((2, 4), "u1")
        ds.createVariable("names", str, ("lat",))[:] = np.array(["north", "south"], object)
        ds.createVariable("huge", "f4", ("big_lat", "big_lon"), chunksizes=(100, 100))
        inner = ds.createGroup("inner")
        inner.createDimension("n", 2)
        inner.createVariable("x", "f4", ("n",))[:] = [1.0, 2.0]
    forget_times(s.out / name)
    s.add(name, "a group, a user-defined type, strings, and an unwritten grid too big to read",
          "unsupported", reason="too big", format="NETCDF4", options={})


# --------------------------------------------------------------------------
# Damaged files, derived from good ones


def invalid(s):
    good = (s.out / "base.nc").read_bytes()
    hdf = (s.out / "format-netcdf4-deflate.nc").read_bytes()

    def add(name, data, tests, derived):
        (s.out / name).write_bytes(data)
        s.add(name, tests, "invalid", options={}, derived=derived,
              reason="damaged or not a NetCDF file")

    add("invalid-truncated-classic.nc", good[:len(good) // 2],
        "a classic file cut short: the netCDF C library opens it regardless",
        "first half of base.nc")
    add("invalid-truncated-hdf5.nc", hdf[:len(hdf) // 2], "a NetCDF-4 file cut short",
        "first half of format-netcdf4-deflate.nc")
    add("invalid-magic.nc", b"XDF\x01" + good[4:], "wrong magic number",
        "base.nc with its first 4 bytes replaced")
    add("invalid-empty.nc", b"", "a zero-length file", "nothing")
    # The classic header holds, for each dimension: name length, name, size.
    entry = b"\x00\x00\x00\x03lat\x00" + NLAT.to_bytes(4, "big")
    assert good.count(entry) == 1
    add("invalid-dimension.nc", good.replace(entry, entry[:-4] + (100_000).to_bytes(4, "big")),
        "the header gives a dimension more values than the file holds",
        "base.nc with the size of dimension lat changed from 36 to 100000")


# --------------------------------------------------------------------------
# Real files


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def real_points(path, var, lat_name, lon_name):
    """netCDF4's reading of a real file at the named places."""
    with netCDF4.Dataset(path) as ds:
        lat = np.asarray(ds[lat_name][:], float)
        lon = np.asarray(ds[lon_name][:], float)
        data = np.ma.asarray(ds[var][:])
        data = data.reshape(data.shape[-2:])
    out = []
    for name, (i, j) in nodes(lat, lon).items():
        v = data[i, j]
        gone = v is np.ma.masked or not np.isfinite(v)
        out.append({"name": name, "lat": num(lat[i]), "lon": num(wrap(lon[j])),
                    "value": None if gone else num(v), "missing": bool(gone)})
    return out, lat, lon, data


def real_entry(s, name, tests, var, lat_name, lon_name, *, found_by="cf", spacing="even",
               land=None, outcome="draws", options=None, extra=None):
    pts, lat, lon, data = real_points(s.out / name, var, lat_name, lon_name)
    with netCDF4.Dataset(s.out / name) as ds:
        units = getattr(ds[var], "units", None)
        order = ds[var].dimensions
        fmt = ds.data_model
    land_spec = None
    if land:
        when, predicate = land
        is_land = predicate(np.asarray(data))
        w = np.cos(np.deg2rad(lat))[:, None] * np.ones(len(lon))
        land_spec = {"options": {"land_var": var, "land_when": when}, "auto": None,
                     "area_fraction": num(np.sum(w * is_land) / np.sum(w)),
                     "points": [{"name": p["name"], "lat": p["lat"], "lon": p["lon"],
                                 "land": bool(predicate(p["value"]))} for p in pts]}
    s.add(name, tests, outcome, variable=var, quantity=None, format=fmt, options=options or {},
          axes=axes(lat, lon, lat_name, lon_name, found_by, order, spacing,
                    dims=(order[-2], order[-1])),
          units=units, step=None, offset=None, tolerance=1e-4, points=pts,
          **({"land": land_spec} if land_spec else {}), **(extra or {}))


def ncep(s, source):
    name = "real-ncep-land.nc"
    (s.out / name).write_bytes(source.read_bytes())
    real_entry(s, name, "a reanalysis land-sea mask as published: Gaussian latitudes, "
               "longitudes from 0, a time of length 1, a time_bnds variable, NetCDF-4",
               "land", "lat", "lon", spacing="gaussian",
               land=(">= 0.5", lambda v: v >= 0.5),
               extra={"extra_dimensions": [{"name": "time", "size": 1}]})


def etopo(s, source):
    name = "real-etopo120.nc"
    (s.out / name).write_bytes(source.read_bytes())
    real_entry(s, name, "a global elevation grid as published: longitudes from 21 to 379, "
               "south to north, unhelpful dimension names, variable ROSE", "ROSE",
               "ETOPO120Y", "ETOPO120X", land=("> 0", lambda v: v > 0))


def classification(s, source):
    name = "real-vesper-classification.nc"
    (s.out / name).write_bytes(source.read_bytes())
    real_entry(s, name, "Vesper, unmodified: latitudes and longitudes without units, Gaussian, "
               "several variables, int16 categories", "annual_surface_temperature", "lat", "lon",
               found_by="name", spacing="gaussian", outcome="needs-choice",
               options={"var": "annual_surface_temperature"},
               extra={"reason": "several variables can be drawn",
                      "candidates": ["koppen_class_index", "biome_index",
                                     "annual_surface_temperature", "annual_precipitation_rate",
                                     "surface_elevation"]})


PLANET_KEEP = ("lat", "lon", "elevation_km", "land_mask", "surface_class")


def planet(s, source):
    name = "real-vesper-planet.nc"
    with netCDF4.Dataset(source) as src:
        src.set_auto_maskandscale(False)
        variables = [(v, src[v].dtype, src[v].dimensions, src[v][...],
                      {k: src[v].getncattr(k) for k in src[v].ncattrs()}, {})
                     for v in PLANET_KEEP]
        write(s.out / name, src.data_model, {d: len(src.dimensions[d]) for d in ("lat", "lon")},
              variables, {k: src.getncattr(k) for k in src.ncattrs()})
    real_entry(s, name, "Vesper, cut to three variables: land_mask is not the land mask",
               "surface_class", "lat", "lon", outcome="needs-choice",
               spacing="gaussian", options={"var": "surface_class"},
               extra={"reason": "several variables can be drawn",
                      "candidates": ["elevation_km", "land_mask", "surface_class"]})
    entry = s.files[name]
    _, lat, lon, classes = real_points(s.out / name, "surface_class", "lat", "lon")
    with netCDF4.Dataset(s.out / name) as ds:
        flooded = np.asarray(ds["land_mask"][:])
    w = np.cos(np.deg2rad(lat))[:, None] * np.ones(len(lon))

    # None of the named places need fall where the two variables disagree, so
    # add the first cell (in storage order) that is land but flooded by neither.
    i, j = np.argwhere((np.asarray(classes) == 1) & (flooded == 0))[0]
    where = dict(nodes(lat, lon), flooded=(int(i), int(j)))
    entry["points"].append({"name": "flooded", "lat": num(lat[i]), "lon": num(wrap(lon[j])),
                            "value": 1, "missing": False})

    def spec(data):
        return [{"name": n, "lat": num(lat[i]), "lon": num(wrap(lon[j])),
                 "land": bool(data[i, j] == 1)} for n, (i, j) in where.items()]

    entry["land"] = {"options": {"land_var": "surface_class", "land_when": "== 1"}, "auto": None,
                     "area_fraction": num(np.sum(w * (classes == 1)) / np.sum(w)),
                     "points": spec(classes),
                     "wrong_variable": {"land_var": "land_mask", "points": spec(flooded)}}


# file -> (builder, pinned input, its sha256, provenance)
REAL = {
    "real-ncep-land.nc": (
        ncep, DOWNLOADS / SOURCES["ncep-land"]["file"], SOURCES["ncep-land"]["sha256"], {
            "source": "NCEP-NCAR Reanalysis 1, land.sfc.gauss.nc, from NOAA PSL",
            "url": SOURCES["ncep-land"]["url"],
            "licence": "US government data, public domain; acknowledgement requested "
                       "(psl.noaa.gov/data/reanalysis.html)",
            "credit": "NCEP-NCAR Reanalysis 1 data provided by the NOAA PSL, Boulder, Colorado, "
                      "USA, from https://psl.noaa.gov",
            "processing": "none"}),
    "real-etopo120.nc": (
        etopo, DOWNLOADS / SOURCES["etopo120"]["file"], SOURCES["etopo120"]["sha256"], {
            "source": "etopo120.cdf, NOAA PMEL FerretDatasets (2 degree relief from ETOPO)",
            "url": SOURCES["etopo120"]["url"],
            "licence": "The Unlicense (public domain), as the repository states",
            "credit": "NOAA PMEL FerretDatasets; ETOPO from the NOAA National Geophysical "
                      "Data Center",
            "processing": "none; only renamed from .cdf to .nc"}),
    "real-vesper-classification.nc": (
        classification, REFS / "climatology" / "baseline_classification.nc",
        "3ef8451019955673e89ee2cbed516174d194af135418f06fb15c8d89cc231110", {
            "source": "Vesper: refs/exoplasim-T42/climatology/baseline_classification.nc",
            "licence": "The project owner's own world, from the Vesper project",
            "credit": "Vesper", "processing": "none; only renamed"}),
    "real-vesper-planet.nc": (
        planet, REFS / "planet.nc",
        "3569627144c82c25bb8c7fa1d4d55f3aec8eef67c5ec2a29adda4c28eefebda8", {
            "source": "Vesper: refs/exoplasim-T42/planet.nc",
            "licence": "The project owner's own world, from the Vesper project",
            "credit": "Vesper",
            "processing": "only lat, lon, elevation_km, land_mask and surface_class kept; their "
                          "values and attributes and the global attributes are unchanged"}),
}


# --------------------------------------------------------------------------


def unavailable(name):
    """Why a real file cannot be built here, or None."""
    _, path, want, _ = REAL[name]
    if not path.exists():
        return f"missing {path.relative_to(ROOT)}"
    if sha256(path) != want:
        return f"wrong hash for {path.relative_to(ROOT)}"
    return None


def read_manifest():
    path = OUT / "manifest.json"
    return json.loads(path.read_text()) if path.exists() else {"files": {}}


def build(out, names):
    s = Set(out)
    for group in (layouts, numbers, finding, containers, slices, land, unsupported,
                  netcdf4_only, invalid):
        group(s)
    synthetic = list(s.files)
    for name in names:
        make, path, want, provenance = REAL[name]
        make(s, path)
        s.files[name]["provenance"] = dict(provenance, input_sha256=want)
    return s.files, synthetic


def manifest_text(files):
    record = {"versions": {"netCDF4": netCDF4.__version__,
                           "netcdf-c": netCDF4.__netcdf4libversion__,
                           "hdf5": netCDF4.__hdf5libversion__, "numpy": np.__version__},
              "places": PLACES, "files": {n: files[n] for n in sorted(files)}}
    return json.dumps(record, indent=1, allow_nan=False) + "\n"


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--check", action="store_true",
                    help="rebuild elsewhere and compare byte for byte")
    args = ap.parse_args()
    why = {n: unavailable(n) for n in REAL}
    unchecked = [n for n in REAL if why[n]]
    for n in unchecked:
        print(f"{'NOT CHECKED' if args.check else 'NOT BUILT'}: {n}: {why[n]}")
    names = [n for n in REAL if not why[n]]
    committed = read_manifest()["files"]

    if not args.check:
        OUT.mkdir(parents=True, exist_ok=True)
        files, _ = build(OUT, names)
        # Keep the record of a real file that could not be rebuilt here.
        files.update({n: committed[n] for n in unchecked if n in committed})
        (OUT / "manifest.json").write_text(manifest_text(files))
        print(f"wrote {len(files)} files and the manifest")
        sys.exit(2 if unchecked else 0)

    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        files, _ = build(tmp, names)
        bad = [f"differs: {n}" for n in files
               if not (OUT / n).exists() or not filecmp.cmp(OUT / n, tmp / n, shallow=False)]
    files.update({n: committed[n] for n in unchecked if n in committed})
    if not (OUT / "manifest.json").exists() or \
            (OUT / "manifest.json").read_text() != manifest_text(files):
        bad.append("differs: manifest.json")
    present = {p.name for p in OUT.iterdir()} if OUT.exists() else set()
    bad += [f"not in the manifest: {n}" for n in sorted(present - set(files) - {"manifest.json"})]
    if bad:
        print("\n".join(bad))
        sys.exit(1)
    if unchecked:
        print(f"the other {len(files) - len(unchecked)} are identical; "
              f"{len(unchecked)} file(s) NOT CHECKED")
        sys.exit(2)
    print(f"{len(files)} NetCDF samples and the manifest are identical")


if __name__ == "__main__":
    main()
