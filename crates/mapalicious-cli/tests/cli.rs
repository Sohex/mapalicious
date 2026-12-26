use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mapalicious"))
        .args(args)
        .output()
        .expect("the binary runs")
}

#[test]
fn prints_version() {
    for flag in ["-V", "--version"] {
        let out = run(&[flag]);
        assert!(out.status.success(), "{flag}");
        let expected = format!("mapalicious {}\n", env!("CARGO_PKG_VERSION"));
        assert_eq!(out.stdout, expected.as_bytes(), "{flag}");
    }
}

#[test]
fn prints_help() {
    for args in [&[][..], &["-h"], &["--help"]] {
        let out = run(args);
        assert!(out.status.success(), "{args:?}");
        assert!(out.stdout.starts_with(b"Usage: mapalicious"), "{args:?}");
    }
}

#[test]
fn rejects_everything_else() {
    for args in [&["render"][..], &["--version", "extra"], &[""]] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(
            out.stderr
                .starts_with(b"mapalicious: unsupported arguments"),
            "{args:?}"
        );
    }
}
