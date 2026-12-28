//! Writing files so that a failure harms nothing.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder, ImageResult};

use crate::Failure;

const JPEG_QUALITY: u8 = 92;

/// The formats a map can be written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
}

impl Format {
    /// The format a file's extension asks for.
    ///
    /// # Errors
    ///
    /// [`Failure::Usage`] for any other extension, or none.
    pub fn of(path: &Path) -> Result<Self, Failure> {
        let extension = path.extension().and_then(|e| e.to_str());
        match extension.map(str::to_ascii_lowercase).as_deref() {
            Some("png") => Ok(Self::Png),
            Some("jpg" | "jpeg") => Ok(Self::Jpeg),
            _ => Err(Failure::Usage(format!(
                "{}: the output's name must end in .png, .jpg or .jpeg",
                path.display()
            ))),
        }
    }

    /// Writes 8-bit pixels in this format: RGB, or RGBA if `pixels` is four
    /// bytes to each, which only PNG can hold.
    ///
    /// # Errors
    ///
    /// The encoder's, including any from `to`.
    pub fn encode(
        self,
        to: &mut dyn Write,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> ImageResult<()> {
        let solid = width as usize * height as usize * 4 != pixels.len();
        let colour = if solid {
            ExtendedColorType::Rgb8
        } else {
            ExtendedColorType::Rgba8
        };
        match self {
            Self::Png => {
                PngEncoder::new_with_quality(to, CompressionType::Fast, FilterType::Adaptive)
                    .write_image(pixels, width, height, colour)
            }
            Self::Jpeg => JpegEncoder::new_with_quality(to, JPEG_QUALITY)
                .write_image(pixels, width, height, colour),
        }
    }
}

/// `path` with `-name` added before its extension: `map.png` and `lambert`
/// give `map-lambert.png`.
#[must_use]
pub fn named(path: &Path, name: &str) -> PathBuf {
    let mut file = path.file_stem().unwrap_or_default().to_owned();
    file.push("-");
    file.push(name);
    if let Some(extension) = path.extension() {
        file.push(".");
        file.push(extension);
    }
    path.with_file_name(file)
}

/// Where a file is going, found to be writable.
#[derive(Debug)]
pub struct Target {
    /// What the user called it.
    named: PathBuf,
    /// The file itself, past any symlink.
    path: PathBuf,
}

impl Target {
    /// Checks that `output` can be written and is not `input`, before any work
    /// is put into its contents.
    ///
    /// # Errors
    ///
    /// A [`Failure`] naming the file.
    pub fn new(output: &Path, input: &Path) -> Result<Self, Failure> {
        let fail = |why: String| Failure::Failed(format!("{}: {why}", output.display()));
        // Writing through a symlink, as other programs do.
        let path = fs::canonicalize(output).unwrap_or_else(|_| output.to_owned());
        if fs::canonicalize(input).is_ok_and(|input| input == path) {
            return Err(fail(
                "the output is the input image; give the map another name".to_owned(),
            ));
        }
        if let Ok(found) = fs::metadata(&path) {
            if !found.is_file() {
                return Err(fail(
                    "exists and is not a file; give another name".to_owned(),
                ));
            }
            if found.permissions().readonly() {
                return Err(fail(
                    "is read-only; make it writable or give another name".to_owned(),
                ));
            }
        }
        let directory = directory_of(&path);
        if !directory.is_dir() {
            return Err(fail(format!(
                "there is no directory {}; create it first",
                directory.display()
            )));
        }
        // Permission bits do not say whether a file can be made, so try.
        Temporary::beside(&path).map_err(|e| fail(format!("cannot write there: {e}")))?;
        Ok(Self {
            named: output.to_owned(),
            path,
        })
    }

    /// Whether this is the file at `other`, or will be once it is written.
    #[must_use]
    pub fn is(&self, other: &Path) -> bool {
        place(&self.path) == place(other)
    }

    /// Writes the file's contents beside it and then moves them into place, so
    /// that a failure leaves what was there.
    ///
    /// # Errors
    ///
    /// A [`Failure`] naming the file.
    pub fn write<E: std::fmt::Display>(
        &self,
        contents: impl FnOnce(&mut dyn Write) -> Result<(), E>,
    ) -> Result<(), Failure> {
        let fail =
            |why: String| Failure::Failed(format!("{}: cannot write: {why}", self.named.display()));
        let io = |e: io::Error| fail(e.to_string());
        let (temporary, file) = Temporary::beside(&self.path).map_err(io)?;
        // A file being replaced keeps its permissions.
        if let Ok(found) = fs::metadata(&self.path) {
            file.set_permissions(found.permissions()).map_err(io)?;
        }
        let mut writer = BufWriter::new(file);
        contents(&mut writer).map_err(|e| fail(e.to_string()))?;
        let file = writer.into_inner().map_err(|e| io(e.into_error()))?;
        file.sync_all().map_err(io)?;
        drop(file);
        fs::rename(&temporary.0, &self.path).map_err(io)
    }
}

/// Where a path leads, so far as that can be told of a file not yet there.
fn place(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| {
        match (fs::canonicalize(directory_of(path)), path.file_name()) {
            (Ok(directory), Some(name)) => directory.join(name),
            _ => path.to_owned(),
        }
    })
}

fn directory_of(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

/// A file that is removed when dropped, if it is still there.
struct Temporary(PathBuf);

impl Temporary {
    /// A new, empty file in the same directory as `path`, so that renaming it
    /// there cannot cross file systems.
    fn beside(path: &Path) -> io::Result<(Self, File)> {
        for number in 0..=1000 {
            let name = format!(".mapalicious-{}-{number}.tmp", std::process::id());
            let at = directory_of(path).join(name);
            match OpenOptions::new().write(true).create_new(true).open(&at) {
                Ok(file) => return Ok((Self(at), file)),
                // Left by an earlier run, or in use by another thread.
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(ErrorKind::AlreadyExists.into())
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        // It has gone already if it was renamed into place.
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty directory, removed afterwards.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("mapalicious-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn files(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn target(path: &Path) -> Target {
        Target::new(path, Path::new("no such input")).unwrap()
    }

    #[test]
    fn a_name_goes_before_the_extension() {
        for (path, want) in [
            ("map.png", "map-lambert.png"),
            ("to/a.b.json", "to/a.b-lambert.json"),
            ("plain", "plain-lambert"),
        ] {
            assert_eq!(named(Path::new(path), "lambert"), Path::new(want));
        }
    }

    #[test]
    fn extensions_name_the_format() {
        for (name, want) in [
            ("a.png", Format::Png),
            ("a.PNG", Format::Png),
            ("a.jpg", Format::Jpeg),
            ("a.b.JpEg", Format::Jpeg),
        ] {
            assert_eq!(Format::of(Path::new(name)), Ok(want), "{name}");
        }
        for name in ["a.tif", "a", "png", ".png", "a.png.bak"] {
            let got = Format::of(Path::new(name)).unwrap_err();
            assert_eq!(got.status(), 2, "{name}: {got}");
        }
    }

    #[test]
    fn a_file_is_known_by_another_way_of_writing_it() {
        let dir = Dir::new("same");
        let map = target(&dir.0.join("map.png"));
        // Not there yet.
        assert!(map.is(&dir.0.join(".").join("map.png")));
        assert!(!map.is(&dir.0.join("other.png")));
        assert!(!map.is(&dir.0.join("no/map.png")));
        fs::write(dir.0.join("map.png"), "there").unwrap();
        assert!(map.is(&dir.0.join(".").join("map.png")));
    }

    #[test]
    fn a_failure_leaves_the_old_file_and_nothing_else() {
        let dir = Dir::new("failure");
        let path = dir.0.join("map.png");
        fs::write(&path, "old").unwrap();
        let got = target(&path).write(|to| {
            to.write_all(b"half").unwrap();
            to.flush().unwrap();
            Err("the disk is full")
        });
        let got = got.unwrap_err().to_string();
        assert!(
            got.contains("map.png") && got.contains("the disk is full"),
            "{got}"
        );
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert_eq!(dir.files(), ["map.png"]);
    }

    #[test]
    fn the_old_file_is_there_until_the_new_one_is_whole() {
        let dir = Dir::new("whole");
        let path = dir.0.join("map.png");
        fs::write(&path, "old").unwrap();
        target(&path)
            .write(|to| {
                to.write_all(b"new")?;
                to.flush()?;
                assert_eq!(fs::read(&path)?, b"old");
                assert_eq!(dir.files().len(), 2);
                Ok::<_, io::Error>(())
            })
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(dir.files(), ["map.png"]);
    }

    #[test]
    fn a_leftover_temporary_file_is_stepped_over_and_kept() {
        let dir = Dir::new("leftover");
        let left = format!(".mapalicious-{}-0.tmp", std::process::id());
        fs::write(dir.0.join(&left), "another's").unwrap();
        let path = dir.0.join("map.png");
        target(&path).write(|to| to.write_all(b"new")).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::read(dir.0.join(&left)).unwrap(), b"another's");
    }

    #[test]
    fn it_gives_up_when_every_temporary_name_is_taken() {
        let dir = Dir::new("taken");
        for number in 0..=1000 {
            let name = format!(".mapalicious-{}-{number}.tmp", std::process::id());
            fs::write(dir.0.join(name), "").unwrap();
        }
        let got = Target::new(&dir.0.join("map.png"), Path::new("in")).unwrap_err();
        assert!(got.to_string().contains("cannot write there"), "{got}");
        // One fewer and the last name is used.
        let last = format!(".mapalicious-{}-1000.tmp", std::process::id());
        fs::remove_file(dir.0.join(last)).unwrap();
        assert!(Target::new(&dir.0.join("map.png"), Path::new("in")).is_ok());
    }

    #[test]
    fn any_other_reason_for_no_temporary_file_is_reported_as_it_is() {
        let dir = Dir::new("reason");
        let got = Temporary::beside(&dir.0.join("none/map.png")).map(|_| ());
        assert_eq!(got.unwrap_err().kind(), ErrorKind::NotFound);
    }

    #[test]
    fn a_bare_name_is_in_the_current_directory() {
        assert_eq!(directory_of(Path::new("map.png")), Path::new("."));
        assert_eq!(directory_of(Path::new("a/map.png")), Path::new("a"));
        assert_eq!(directory_of(Path::new("/")), Path::new("."));
    }
}
