//! Tests of the shared test support.

mod support;

use support::{Array, parse};

fn npy(header: &str, body: &[u8]) -> Vec<u8> {
    let mut out = b"\x93NUMPY\x01\x00".to_vec();
    let header = format!("{header}\n");
    out.extend(u16::try_from(header.len()).unwrap().to_le_bytes());
    out.extend(header.bytes());
    out.extend(body);
    out
}

fn header(descr: &str, shape: &str) -> String {
    format!("{{'descr': '{descr}', 'fortran_order': False, 'shape': {shape}, }}  ")
}

#[test]
fn reads_each_type() {
    let body: Vec<u8> = [1.5f64, -2.0]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    assert_eq!(
        parse(&npy(&header("<f8", "(2,)"), &body)),
        Ok(Array {
            shape: vec![2],
            data: vec![1.5, -2.0]
        })
    );
    let body: Vec<u8> = [1i32, -2, 3, 70000]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    assert_eq!(
        parse(&npy(&header("<i4", "(2, 2)"), &body)),
        Ok(Array {
            shape: vec![2, 2],
            data: vec![1, -2, 3, 70000]
        })
    );
    assert_eq!(
        parse(&npy(&header("|u1", "(3, 1)"), &[0, 1, 255])),
        Ok(Array {
            shape: vec![3, 1],
            data: vec![0u8, 1, 255]
        })
    );
}

#[test]
fn rejects_malformed_files() {
    let good = npy(&header("|u1", "(2,)"), &[1, 2]);
    assert!(parse::<u8>(&good).is_ok());

    let mut magic = good.clone();
    magic[0] = 0;
    let mut version = good.clone();
    version[6] = 2;
    let cases = [
        ("magic", magic),
        ("version", version),
        ("empty", Vec::new()),
        ("no length", good[..9].to_vec()),
        ("cut header", good[..20].to_vec()),
        ("short body", good[..good.len() - 1].to_vec()),
        ("long body", [good.as_slice(), &[3]].concat()),
        ("type", npy(&header("<i4", "(2,)"), &[1, 2])),
        (
            "fortran",
            npy(
                "{'descr': '|u1', 'fortran_order': True, 'shape': (2,), }",
                &[1, 2],
            ),
        ),
        ("dimension", npy(&header("|u1", "(x,)"), &[1, 2])),
        (
            "overflow",
            npy(&header("|u1", "(18446744073709551615, 3)"), &[]),
        ),
    ];
    for (what, bytes) in cases {
        assert!(parse::<u8>(&bytes).is_err(), "accepted: {what}");
    }
}

#[test]
fn finds_the_fixtures() {
    assert_eq!(support::read_f64("mesh/face_weights.npy").shape, [153, 3]);
    assert_eq!(
        support::read_i32("mesh/face_vertices_ijk.npy").shape,
        [153, 3]
    );
    assert_eq!(support::read_u8("mesh/lattice_swap.npy").shape, [9, 8, 2]);
}

#[test]
#[should_panic(expected = "no-such-file.npy")]
fn a_missing_fixture_fails_loudly() {
    support::read_f64("no-such-file.npy");
}

#[test]
#[should_panic(expected = "not a version 1.0 .npy file")]
fn a_malformed_fixture_fails_loudly() {
    support::read_f64("mesh/manifest.json");
}

#[test]
fn refs_are_optional() {
    let here = support::repo_root().join("crates/mapalicious");
    assert_eq!(support::refs_dir(&here), None);

    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("with-refs");
    std::fs::create_dir_all(root.join("refs/exoplasim-T42")).unwrap();
    assert_eq!(
        support::refs_dir(&root),
        Some(root.join("refs/exoplasim-T42"))
    );
}
