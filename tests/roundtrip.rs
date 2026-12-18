//! Byte-identical GVAS round trip against the real saves in testdata/
//! (gitignored: they hold other players' Steam ids). Skips when absent.

use nanachi::{gvas, oodle};
use std::path::Path;

fn round_trip(path: &Path) {
    let data = std::fs::read(path).unwrap();
    let (raw, _) = oodle::decompress(&data).unwrap();
    let file = gvas::File::decode(&raw).unwrap_or_else(|e| panic!("{}: {e:#}", path.display()));
    assert!(
        file.encode() == raw,
        "{} does not round-trip",
        path.display()
    );
}

#[test]
fn saves_round_trip_byte_for_byte() {
    let dir = Path::new("testdata");
    if !dir.join("Level.sav").exists() {
        eprintln!("testdata/Level.sav absent; skipping");
        return;
    }
    round_trip(&dir.join("Level.sav"));
    for e in std::fs::read_dir(dir.join("Players")).unwrap() {
        round_trip(&e.unwrap().path());
    }
}

#[test]
fn compression_round_trips() {
    let raw = b"GVAS and then some bytes, repeated repeated repeated".repeat(100);
    for t in [oodle::SaveType::Plz, oodle::SaveType::Plm] {
        if t == oodle::SaveType::Plm && oodle::available().is_err() {
            continue;
        }
        let packed = oodle::compress(&raw, t).unwrap();
        assert_eq!(oodle::decompress(&packed).unwrap(), (raw.clone(), t));
    }
}
