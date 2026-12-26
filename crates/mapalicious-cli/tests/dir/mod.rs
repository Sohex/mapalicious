//! What the tests of the built program share: a directory of a test's own to
//! run it in.

// Each set of tests uses a part.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use image::RgbImage;

pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A directory of a test's own to run in.
pub struct Dir(pub PathBuf);

impl Dir {
    pub fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn write(&self, name: &str, contents: impl AsRef<[u8]>) {
        fs::write(self.path(name), contents).unwrap();
    }

    pub fn files(&self) -> Vec<String> {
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
    pub fn run(&self, args: &[&str]) -> (i32, String) {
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
    pub fn succeed(&self, args: &[&str]) -> String {
        let (status, said) = self.run(args);
        assert_eq!(status, 0, "{args:?}: {said}");
        said
    }

    /// Expects a status, a message containing each of `want`, and no new or
    /// changed files.
    #[track_caller]
    pub fn refuse(&self, args: &[&str], status: i32, want: &[&str]) {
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

    pub fn picture(&self, name: &str) -> RgbImage {
        image::open(self.path(name)).unwrap().into_rgb8()
    }
}

pub fn open(path: &Path) -> RgbImage {
    image::open(path).unwrap().into_rgb8()
}

pub fn fixture(name: &str) -> String {
    repo()
        .join("fixtures")
        .join(name)
        .to_str()
        .unwrap()
        .to_owned()
}
