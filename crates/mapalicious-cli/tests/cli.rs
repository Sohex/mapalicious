//! The built program, as a user runs it.

// A failed `assert_eq!` would print every byte of two pictures.
#![allow(clippy::manual_assert_eq, reason = "whole pictures")]

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use image::{ImageFormat, RgbImage, RgbaImage};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A directory of a test's own to run in.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn write(&self, name: &str, contents: impl AsRef<[u8]>) {
        fs::write(self.path(name), contents).unwrap();
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Runs `mapalicious` here: its status and what it said on stderr. Nothing
    /// may go to stdout.
    #[track_caller]
    fn run(&self, args: &[&str]) -> (i32, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_mapalicious"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert!(out.stdout.is_empty(), "{args:?}");
        let said = String::from_utf8(out.stderr).unwrap();
        (out.status.code().expect("no signal"), said)
    }

    #[track_caller]
    fn succeed(&self, args: &[&str]) -> String {
        let (status, said) = self.run(args);
        assert_eq!(status, 0, "{args:?}: {said}");
        said
    }

    /// Expects a status, a message containing each of `want`, and no new or
    /// changed files.
    #[track_caller]
    fn refuse(&self, args: &[&str], status: i32, want: &[&str]) {
        let before = self.snapshot();
        let (got, said) = self.run(args);
        assert_eq!(got, status, "{args:?}: {said}");
        for part in want {
            assert!(said.contains(part), "{args:?}: no {part:?} in {said}");
        }
        assert!(!said.contains("panicked"), "{said}");
        assert_eq!(self.snapshot(), before, "{args:?}");
    }

    fn snapshot(&self) -> Vec<(String, Vec<u8>)> {
        self.files()
            .into_iter()
            .map(|name| {
                let contents = fs::read(self.path(&name)).unwrap_or_default();
                (name, contents)
            })
            .collect()
    }

    fn picture(&self, name: &str) -> RgbImage {
        image::open(self.path(name)).unwrap().into_rgb8()
    }
}

fn open(path: &Path) -> RgbImage {
    image::open(path).unwrap().into_rgb8()
}

fn fixture(name: &str) -> String {
    repo()
        .join("fixtures")
        .join(name)
        .to_str()
        .unwrap()
        .to_owned()
}

/// The solver's chosen quaternion for a world.
fn chosen(manifest: &str, world: Option<&str>) -> [f64; 4] {
    let text = fs::read_to_string(repo().join("fixtures").join(manifest)).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    if let Some(world) = world {
        value = value[world].take();
    }
    serde_json::from_value(value["tetra-rect"]["quaternion"].take()).unwrap()
}

fn comma_separated(q: [f64; 4]) -> String {
    q.map(|c| c.to_string()).join(",")
}

fn orientation_json(q: [f64; 4]) -> String {
    format!(
        r#"{{"version":1,"projection":"tetra-rect","mesh":"n16-w0.5-smooth","quaternion":{q:?}}}"#
    )
}

/// A 64 x 32 world with no two neighbouring pixels alike.
fn small_world() -> RgbImage {
    RgbImage::from_fn(64, 32, |x, y| {
        image::Rgb([x * 4, y * 8, (x + y) * 37 % 256].map(|c| u8::try_from(c).unwrap()))
    })
}

/// A directory with `world.png` in it.
fn with_world(name: &str) -> Dir {
    let dir = Dir::new(name);
    small_world().save(dir.path("world.png")).unwrap();
    dir
}

/// Renders `world.png` small, with more arguments.
fn small<'a>(output: &'a str, more: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec!["render", "world.png", "--width", "100", "-o", output];
    args.extend(more);
    args
}

#[test]
fn the_fixture_maps_come_out_pixel_for_pixel() {
    let dir = Dir::new("parity");
    let synthetic = chosen("solver/manifest.json", Some("synthetic"));
    dir.write("synthetic.json", orientation_json(synthetic));
    let world = fixture("worlds/synthetic.png");
    for (flags, name) in [
        (&[][..], "tetra-rect"),
        (&["--no-graticule"], "tetra-rect_plain"),
    ] {
        let mut args = vec!["render", &world, "--orientation", "synthetic.json"];
        args.extend(["--width", "1000", "-o", "map.png"]);
        args.extend(flags);
        dir.succeed(&args);
        let want = open(&repo().join(format!("fixtures/renders/synthetic/{name}.png")));
        assert!(dir.picture("map.png") == want, "{name}");
    }
    for name in ["vesper", "earth-blue-marble"] {
        let q = chosen(&format!("solver-worlds/{name}/manifest.json"), None);
        let world = fixture(&format!("testworlds/{name}.jpg"));
        dir.succeed(&[
            "render",
            &world,
            &format!("--quaternion={}", comma_separated(q)),
            "--width=1000",
            "-omap.png",
        ]);
        let want = open(&repo().join(format!("fixtures/renders-worlds/{name}_tetra-rect.png")));
        assert!(dir.picture("map.png") == want, "{name}");
    }
}

#[test]
fn success_says_one_line() {
    let dir = with_world("quiet");
    let said = dir.succeed(&small("map.png", &["--quaternion", "1,0,0,0"]));
    assert_eq!(said.lines().count(), 1, "{said}");
    // 100 / sqrt(3) is 57.7.
    assert!(said.contains("wrote map.png (100 x 58)"), "{said}");
    assert_eq!(dir.picture("map.png").dimensions(), (100, 58));
    assert_eq!(dir.files(), ["map.png", "world.png"]);
}

#[test]
fn without_an_orientation_the_globe_is_at_rest_and_that_is_said() {
    let dir = with_world("rest");
    let said = dir.succeed(&small("rest.png", &[]));
    assert!(said.contains("rest position"), "{said}");
    dir.succeed(&small("one.png", &["--quaternion", "1,0,0,0"]));
    // A quaternion and its negative are the same rotation, and length is
    // ignored.
    dir.succeed(&small("minus.png", &["--quaternion", "-2,0,0,0"]));
    dir.succeed(&small("turned.png", &["--quaternion", "-0.5,0.5,-0.5,0.5"]));
    assert!(dir.picture("rest.png") == dir.picture("one.png"));
    assert!(dir.picture("rest.png") == dir.picture("minus.png"));
    assert!(dir.picture("rest.png") != dir.picture("turned.png"));
}

/// The note about the orientation is for a map that is going to be drawn.
#[test]
fn the_rest_position_is_not_mentioned_beside_an_error() {
    let dir = with_world("rest-errors");
    dir.write("junk.png", "not a picture");
    for args in [
        &["render", "missing.png", "-o", "map.png"][..],
        &["render", "junk.png", "-o", "map.png"],
        &["render", "world.png", "-o", "map.tiff"],
        &["render", "world.png", "-o", "nowhere/map.png"],
        &["render", "world.png", "-o", "world.png"],
    ] {
        let (status, said) = dir.run(args);
        assert_ne!(status, 0, "{args:?}: {said}");
        assert!(!said.contains("rest position"), "{args:?}: {said}");
    }
}

#[test]
fn an_image_centred_elsewhere_gives_the_same_map() {
    let dir = Dir::new("centre");
    let world = open(&repo().join("fixtures/worlds/synthetic.png"));
    world.save(dir.path("world.png")).unwrap();
    let (width, height) = world.dimensions();
    let q = comma_separated(chosen("solver/manifest.json", Some("synthetic")));
    dir.succeed(&small("map.png", &["--quaternion", &q]));
    for (centre, columns) in [("90", width / 4), ("-135", width * 5 / 8)] {
        // The middle column of the shifted picture is at longitude `centre`, so
        // its column x shows what the original has `columns` further east.
        RgbImage::from_fn(width, height, |x, y| {
            *world.get_pixel((x + columns) % width, y)
        })
        .save(dir.path("shifted.png"))
        .unwrap();
        let args = [
            "render",
            "shifted.png",
            "--width",
            "100",
            "--quaternion",
            &q,
        ];
        dir.succeed(&[&args[..], &["-o", "told.png", "--center-lon", centre]].concat());
        assert!(
            dir.picture("told.png") == dir.picture("map.png"),
            "{centre}"
        );
        dir.succeed(&[&args[..], &["-o", "not.png"]].concat());
        assert!(dir.picture("not.png") != dir.picture("map.png"), "{centre}");
    }
}

/// How many pixels are not the colour of a plain world.
fn drawn_on(picture: &RgbImage, plain: [u8; 3]) -> usize {
    picture.pixels().filter(|p| p.0 != plain).count()
}

#[test]
fn the_lines_can_be_chosen_or_left_out() {
    let dir = Dir::new("lines");
    let plain = [40, 90, 160];
    RgbImage::from_pixel(64, 32, image::Rgb(plain))
        .save(dir.path("world.png"))
        .unwrap();
    let count = |flags: &[&str]| {
        dir.succeed(&small("map.png", flags));
        drawn_on(&dir.picture("map.png"), plain)
    };
    // The rectangle has a map everywhere, so with no graticule it is all one
    // colour, and there is no edge for an outline to follow.
    assert_eq!(count(&["--no-graticule", "--no-outline"]), 0);
    assert_eq!(count(&["--no-graticule"]), 0);
    let usual = count(&["--no-outline"]);
    assert_eq!(usual, count(&["--no-outline", "--graticule", "30"]));
    let fine = count(&["--no-outline", "--graticule", "10"]);
    assert!(0 < usual && usual < fine, "{usual} {fine}");
}

#[test]
fn supersampling_can_be_chosen() {
    let dir = Dir::new("samples");
    let world = fixture("worlds/synthetic.png");
    let q = comma_separated(chosen("solver/manifest.json", Some("synthetic")));
    let want = open(&repo().join("fixtures/renders/synthetic/tetra-rect.png"));
    for (n, same) in [("1", false), ("2", true)] {
        let args = ["render", &world, "--width", "1000", "--quaternion", &q];
        dir.succeed(&[&args[..], &["--supersample", n, "-o", "map.png"]].concat());
        assert_eq!(dir.picture("map.png") == want, same, "{n}");
    }
}

#[test]
fn the_width_is_4000_unless_given() {
    let dir = with_world("width");
    dir.succeed(&["render", "world.png", "-o", "map.png"]);
    assert_eq!(dir.picture("map.png").dimensions(), (4000, 2309));
}

#[test]
fn the_extension_chooses_the_format() {
    let dir = with_world("formats");
    for (name, format) in [
        ("a.PNG", ImageFormat::Png),
        ("b.jpg", ImageFormat::Jpeg),
        ("c.Jpeg", ImageFormat::Jpeg),
    ] {
        dir.succeed(&small(name, &[]));
        let written = fs::read(dir.path(name)).unwrap();
        assert_eq!(image::guess_format(&written).unwrap(), format, "{name}");
        assert_eq!(dir.picture(name).dimensions(), (100, 58));
    }
    // The extension is checked before the input is even looked for.
    for name in ["a.tif", "map", "o.json"] {
        let args = ["render", "none.png", "-o", name];
        dir.refuse(&args, 2, &[name, ".png, .jpg or .jpeg"]);
    }
}

#[test]
fn the_input_is_told_by_its_content() {
    let dir = Dir::new("content");
    small_world()
        .save_with_format(dir.path("world.png"), ImageFormat::Jpeg)
        .unwrap();
    dir.succeed(&small("map.png", &[]));
}

#[test]
fn an_unreadable_input_is_refused_and_an_old_map_kept() {
    let dir = with_world("inputs");
    let world = fs::read(dir.path("world.png")).unwrap();
    small_world()
        .save_with_format(dir.path("whole"), ImageFormat::Jpeg)
        .unwrap();
    let jpeg = fs::read(dir.path("whole")).unwrap();
    dir.write("cut.png", &world[..world.len() / 2]);
    dir.write("cut.jpg", &jpeg[..jpeg.len() / 2]);
    dir.write("text.png", "Here be dragons.\n");
    dir.write("empty.png", "");
    fs::create_dir(dir.path("folder.png")).unwrap();
    // A header asking for 100000 x 100000 pixels of 8-bit RGB.
    let mut huge = world[..8].to_vec();
    huge.extend(*b"\0\0\0\x0DIHDR\0\x01\x86\xA0\0\x01\x86\xA0\x08\x02\0\0\0");
    huge.extend(crc32(&huge[12..]).to_be_bytes());
    huge.extend(*b"\0\0\0\0IDAT\x35\xAF\x06\x1E");
    dir.write("huge.png", huge);
    dir.write("map.png", "an older map");
    for (input, want) in [
        ("missing.png", "cannot read the input image"),
        ("folder.png", "cannot read the input image"),
        ("cut.png", "damaged"),
        ("cut.jpg", "cut short"),
        ("text.png", "not a PNG or JPEG image"),
        ("empty.png", "the file is empty"),
        (
            "huge.png",
            "100000 x 100000, more than the 268435456 pixels",
        ),
    ] {
        dir.refuse(&["render", input, "-o", "map.png"], 1, &[input, want]);
    }
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |c, _| {
            (c >> 1) ^ (0xEDB8_8320 * (c & 1))
        })
    })
}

/// Big enough to check the size of, never to decode.
#[cfg(target_os = "linux")]
#[test]
fn a_big_file_of_something_else_is_not_read_whole() {
    let dir = Dir::new("endless");
    dir.refuse(
        &["render", "/dev/zero", "-o", "map.png"],
        1,
        &["/dev/zero", "not a PNG or JPEG"],
    );
}

#[test]
fn odd_pictures_are_drawn_with_a_warning() {
    let dir = Dir::new("warnings");
    RgbImage::new(30, 20).save(dir.path("world.png")).unwrap();
    let said = dir.succeed(&small("map.png", &[]));
    assert!(said.contains("warning: world.png is 30 x 20"), "{said}");
    assert!(!said.contains("transparent"), "{said}");

    // Wholly clear, so the map is white paper.
    RgbaImage::new(64, 32).save(dir.path("world.png")).unwrap();
    let said = dir.succeed(&small("map.png", &["--no-graticule", "--no-outline"]));
    assert!(said.contains("world.png: transparent parts"), "{said}");
    assert!(!said.contains("warning"), "{said}");
    assert_eq!(drawn_on(&dir.picture("map.png"), [255; 3]), 0);
}

#[test]
fn mistakes_on_the_command_line_are_usage_errors() {
    let dir = with_world("usage");
    for (more, want) in [
        (&["--width", "0"][..], "cannot draw a 0 x 0 map"),
        (&["--width", "100000"], "cannot draw a 100000 x"),
        (&["--width", "-5"], "invalid value '-5'"),
        (&["--width", "wide"], "invalid value 'wide'"),
        (
            &["--supersample", "0"],
            "supersampling must be 1 to 8, not 0",
        ),
        (&["--supersample", "9"], "not 9"),
        (&["--graticule", "0"], "positive number of degrees, not 0"),
        (&["--graticule", "-30"], "not -30"),
        (&["--graticule", "nan"], "not NaN"),
        (
            &["--graticule", "10", "--no-graticule"],
            "cannot be used with",
        ),
        (&["--center-lon", "east"], "number of degrees"),
        (&["--quaternion", "1,0,0"], "not 3"),
        (&["--quaternion", "0,0,0,0"], "not all zero"),
        (
            &["--quaternion", "1,0,0,0", "--orientation", "o.json"],
            "cannot be used with",
        ),
        (&["--projection", "equal-earth"], "unexpected argument"),
    ] {
        // Told before the input is looked for, and nothing is written.
        let mut args = vec!["render", "missing.png", "-o", "map.png"];
        args.extend(more);
        dir.refuse(&args, 2, &[want]);
    }
    dir.refuse(&[], 2, &["Usage: mapalicious"]);
    dir.refuse(&["draw"], 2, &["unrecognized subcommand"]);
    dir.refuse(&["render"], 2, &["required"]);
    dir.refuse(&["render", "world.png"], 2, &["--output <FILE>"]);
}

#[test]
fn an_orientation_file_is_read_or_explained() {
    let dir = with_world("orientation");
    let q = [-0.5, 0.5, -0.5, 0.5];
    dir.write("o.json", orientation_json(q));
    let said = dir.succeed(&small("file.png", &["--orientation", "o.json"]));
    assert!(!said.contains("rest position"), "{said}");
    dir.succeed(&small("flag.png", &["--quaternion", &comma_separated(q)]));
    assert!(dir.picture("file.png") == dir.picture("flag.png"));

    dir.write(
        "new.json",
        orientation_json(q).replace("\"version\":1", "\"version\":7"),
    );
    dir.write("zero.json", orientation_json([0.0; 4]));
    dir.write("junk.json", "north up");
    for (file, want) in [
        ("none.json", "cannot read the orientation file"),
        ("new.json", "version 7 is not supported"),
        ("zero.json", "all zeros"),
        ("junk.json", "not JSON"),
    ] {
        let args = small("map.png", &["--orientation", file]);
        dir.refuse(&args, 1, &[file, want]);
    }
}

#[test]
fn a_missing_directory_is_told_before_the_work() {
    let dir = Dir::new("nowhere");
    let args = ["render", "missing.png", "-o", "no/such/map.png"];
    dir.refuse(&args, 1, &["no/such/map.png", "no directory no/such"]);
    fs::create_dir(dir.path("folder.png")).unwrap();
    let args = ["render", "missing.png", "-o", "folder.png"];
    dir.refuse(&args, 1, &["folder.png", "not a file"]);
    dir.write("file", "");
    let args = ["render", "missing.png", "-o", "file/map.png"];
    dir.refuse(&args, 1, &["file/map.png", "no directory file"]);
}

/// Nothing can be made in /proc, even by root.
#[cfg(target_os = "linux")]
#[test]
fn an_unwritable_place_is_told_before_the_work() {
    let dir = Dir::new("unwritable");
    let args = ["render", "missing.png", "-o", "/proc/map.png"];
    dir.refuse(&args, 1, &["/proc/map.png", "cannot write there"]);
}

#[test]
fn a_read_only_output_is_kept() {
    let dir = with_world("read-only");
    dir.write("map.png", "precious");
    let mut permissions = fs::metadata(dir.path("map.png")).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(dir.path("map.png"), permissions).unwrap();
    dir.refuse(&small("map.png", &[]), 1, &["map.png", "read-only"]);
}

#[test]
fn the_input_is_never_written_over() {
    let dir = with_world("same");
    fs::create_dir(dir.path("sub")).unwrap();
    let full = dir.path("world.png");
    for output in ["world.png", "./sub/../world.png", full.to_str().unwrap()] {
        dir.refuse(&small(output, &[]), 1, &["is the input image"]);
    }
}

#[cfg(unix)]
#[test]
fn symlinks_are_followed() {
    use std::os::unix::fs::symlink;

    let dir = with_world("symlinks");
    symlink("world.png", dir.path("alias.png")).unwrap();
    dir.refuse(&small("alias.png", &[]), 1, &["is the input image"]);
    let args = ["render", "alias.png", "-o", "world.png"];
    dir.refuse(&args, 1, &["is the input image"]);

    // The file linked to is replaced and the link left as a link.
    dir.write("real.png", "old");
    symlink("real.png", dir.path("link.png")).unwrap();
    dir.succeed(&small("link.png", &[]));
    assert!(
        fs::symlink_metadata(dir.path("link.png"))
            .unwrap()
            .is_symlink()
    );
    assert_eq!(dir.picture("real.png").dimensions(), (100, 58));

    // Never written to: it would be replaced by an ordinary file.
    symlink("/dev/null", dir.path("null.png")).unwrap();
    dir.refuse(&small("null.png", &[]), 1, &["not a file"]);
}

#[cfg(unix)]
#[test]
fn a_replaced_file_keeps_its_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let dir = with_world("permissions");
    dir.write("map.png", "old");
    fs::set_permissions(dir.path("map.png"), fs::Permissions::from_mode(0o640)).unwrap();
    dir.succeed(&small("map.png", &[]));
    let mode = |name| fs::metadata(dir.path(name)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode("map.png"), 0o640);
    // A new file gets what any new file gets.
    dir.write("ordinary", "");
    dir.succeed(&small("new.png", &[]));
    assert_eq!(mode("new.png"), mode("ordinary"));
}

#[test]
fn help_and_version_go_to_stdout() {
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_mapalicious"))
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    for flag in ["-V", "--version"] {
        let want = format!("mapalicious {}\n", env!("CARGO_PKG_VERSION"));
        assert_eq!(run(&[flag]), want);
    }
    assert!(run(&["--help"]).contains("render"));
    assert!(run(&["--help"]).contains("info"));
    let help = run(&["info", "--help"]);
    for option in ["--var", "--at", "--lat-var", "--lon-var"] {
        assert!(help.contains(option), "{option}");
    }
    let help = run(&["render", "--help"]);
    for option in [
        "--output",
        "--orientation",
        "--quaternion",
        "--center-lon",
        "--width",
        "--supersample",
        "--graticule",
        "--no-graticule",
        "--no-outline",
        "blended onto white",
    ] {
        assert!(help.contains(option), "{option}");
    }
    assert!(!help.contains("--projection"));
}

/// Runs `mapalicious info` in `dir`: its status, stdout and stderr.
#[track_caller]
fn info(dir: &Dir, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_mapalicious"))
        .current_dir(&dir.0)
        .arg("info")
        .args(args)
        .output()
        .unwrap();
    let said = |bytes| String::from_utf8(bytes).unwrap();
    let status = out.status.code().expect("no signal");
    (status, said(out.stdout), said(out.stderr))
}

#[test]
fn info_on_a_picture_says_its_size_and_shape() {
    let dir = with_world("info-pictures");
    RgbImage::new(30, 20).save(dir.path("odd.jpg")).unwrap();
    let (status, out, err) = info(&dir, &["world.png"]);
    assert_eq!((status, err.as_str()), (0, ""));
    assert!(
        out.starts_with("world.png: PNG image, 64 x 32\nTwice as wide"),
        "{out}"
    );
    let (status, out, _) = info(&dir, &["odd.jpg"]);
    assert_eq!(status, 0);
    assert!(
        out.starts_with("odd.jpg: JPEG image, 30 x 20\nNot twice"),
        "{out}"
    );
}

#[test]
fn info_refuses_what_it_cannot_describe() {
    let dir = with_world("info-refused");
    dir.write("text", "Here be dragons.\n");
    dir.write("empty", "");
    let world = fs::read(dir.path("world.png")).unwrap();
    dir.write("cut.png", &world[..20]);
    for (args, status, want) in [
        (&["missing"][..], 1, "cannot read the file"),
        (&["text"], 1, "not a PNG, JPEG or NetCDF file"),
        (&["empty"], 1, "the file is empty"),
        (&["cut.png"], 1, "damaged"),
        (&["world.png", "--var", "x"], 2, "are for NetCDF files"),
        (&["world.png", "--at", "time=0"], 2, "are for NetCDF files"),
        (&["world.png", "--lat-var", "x"], 2, "are for NetCDF files"),
        (&["world.png", "--lon-var", "x"], 2, "are for NetCDF files"),
        (&["world.png", "--at", "time"], 2, "DIM=INDEX"),
    ] {
        let (got, out, err) = info(&dir, args);
        assert_eq!((got, out.as_str()), (status, ""), "{args:?}: {err}");
        assert!(err.contains(want), "{args:?}: {err}");
    }
}

#[test]
fn a_netcdf_file_is_told_by_its_content_and_not_yet_drawn() {
    let dir = Dir::new("netcdf-render");
    fs::copy(fixture("netcdf/base.nc"), dir.path("world.png")).unwrap();
    let want = if cfg!(feature = "netcdf") {
        "drawing NetCDF files is not supported yet; `mapalicious info`"
    } else {
        "built without NetCDF support"
    };
    dir.refuse(&["render", "world.png", "-o", "map.png"], 1, &[want]);
}

#[cfg(not(feature = "netcdf"))]
#[test]
fn info_without_netcdf_support_says_so() {
    let dir = Dir::new("info-without");
    for sample in ["base.nc", "format-netcdf4-deflate.nc"] {
        let (status, out, err) = info(&dir, &[&fixture(&format!("netcdf/{sample}"))]);
        assert_eq!((status, out.as_str()), (1, ""), "{err}");
        assert!(err.contains("built without NetCDF support"), "{err}");
    }
}

#[cfg(feature = "netcdf")]
#[test]
fn info_on_a_netcdf_file_goes_to_stdout() {
    let dir = Dir::new("info-netcdf");
    // By content, whatever it is called.
    fs::copy(fixture("netcdf/extra-dims.nc"), dir.path("world.png")).unwrap();
    let (status, out, err) = info(&dir, &["world.png"]);
    assert_eq!((status, err.as_str()), (0, ""));
    assert!(
        out.starts_with("world.png\nFormat: NetCDF classic"),
        "{out}"
    );
    let chosen = [
        "world.png",
        "--var=field",
        "--at",
        "time=1",
        "--at",
        "level=0",
    ];
    let (status, out, _) = info(&dir, &chosen);
    assert_eq!(status, 0);
    assert!(out.contains("Selected: field at time=1 level=0\n"), "{out}");

    // Every option reaches the reader.
    let coordinates = fixture("netcdf/axes-override.nc");
    let named = [&coordinates, "--lat-var", "coord_1", "--lon-var", "coord_2"];
    let (status, out, _) = info(&dir, &named);
    assert_eq!(status, 0);
    assert!(out.contains("coord_2, as you named it"), "{out}");

    let (status, out, err) = info(&dir, &["world.png", "--at", "time=9"]);
    assert_eq!((status, out.as_str()), (2, ""));
    assert!(
        err.contains("mapalicious: error: world.png: --at time=9: time has 3 values"),
        "{err}"
    );
    let (status, _, err) = info(&dir, &[&fixture("netcdf/invalid-truncated-classic.nc")]);
    assert_eq!(status, 1);
    assert!(
        err.contains("invalid-truncated-classic.nc: damaged"),
        "{err}"
    );
    let (status, out, _) = info(&dir, &[&fixture("netcdf/unsupported-curvilinear.nc")]);
    assert_eq!(status, 0);
    assert!(out.contains("Nothing in this file can be drawn."), "{out}");
}

#[cfg(all(feature = "netcdf", target_os = "linux"))]
#[test]
fn info_tells_of_a_full_disk_but_not_of_a_reader_gone() {
    let sample = fixture("netcdf/real-vesper-planet.nc");
    let run = |out: std::process::Stdio| {
        std::process::Command::new(env!("CARGO_BIN_EXE_mapalicious"))
            .args(["info", &sample])
            .stdout(out)
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    };
    let full = fs::File::options().write(true).open("/dev/full").unwrap();
    let out = run(full.into()).wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let said = String::from_utf8(out.stderr).unwrap();
    assert!(said.contains("cannot write"), "{said}");

    // A pipe with nobody at the other end.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let out = run(writer.into()).wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty());
}

#[cfg(feature = "netcdf")]
#[test]
fn an_error_keeps_its_lines_and_loses_other_control_characters() {
    let dir = Dir::new("info-control");
    let (status, _, err) = info(&dir, &["\u{1b}[2Jgone"]);
    assert_eq!(status, 1);
    assert!(err.starts_with("mapalicious: error: ?[2Jgone: "), "{err:?}");
    let curved = fixture("netcdf/unsupported-curvilinear.nc");
    let (status, _, err) = info(&dir, &[&curved, "--at", "time=0"]);
    assert_eq!(status, 1);
    assert!(err.contains("CDO:\ncdo remapbil"), "{err:?}");
}
