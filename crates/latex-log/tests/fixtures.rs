#![allow(clippy::unwrap_used)]
//! Real logs from the documents in `tests/fixtures`. Each directory holds
//! the sources, the logs they produced (`regen.sh` rebuilds them) and
//! `expected.json`, the parse the editor should show. Set
//! `UPDATE_FIXTURES=1` to rewrite the expectations after a reviewed change.

use std::path::Path;

use texink_latex_log::{Entry, parse_biber, parse_bibtex, parse_latex};

fn parse_dir(dir: &Path) -> Vec<Entry> {
    let mut entries = Vec::new();
    let log = std::fs::read_to_string(dir.join("main.log")).unwrap();
    entries.extend(parse_latex(&log));
    if let Ok(blg) = std::fs::read_to_string(dir.join("main.blg")) {
        if blg.contains("This is Biber") {
            entries.extend(parse_biber(&blg));
        } else {
            entries.extend(parse_bibtex(&blg));
        }
    }
    entries
}

#[test]
fn fixtures_parse_as_expected() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut dirs: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("main.log").exists())
        .collect();
    dirs.sort();
    assert!(dirs.len() >= 8);
    let update = std::env::var_os("UPDATE_FIXTURES").is_some();
    for dir in dirs {
        let actual = serde_json::to_value(parse_dir(&dir)).unwrap();
        let expected_path = dir.join("expected.json");
        if update {
            let text = serde_json::to_string_pretty(&actual).unwrap() + "\n";
            std::fs::write(&expected_path, text).unwrap();
            continue;
        }
        let expected: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&expected_path).unwrap()).unwrap();
        assert_eq!(actual, expected, "fixture {}", dir.display());
    }
}
