#![allow(clippy::unwrap_used)]
//! Checks against a real pdfTeX SyncTeX file; expected positions come from
//! the `synctex` command-line tool on the same build.

use texink_synctex::{Rect, Synctex, project_path};

const PATHS: [&str; 2] = ["main.tex", "chap/one.tex"];

fn load() -> Synctex {
    Synctex::from_gzip(include_bytes!("fixtures/basic/main.synctex.gz")).unwrap()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

fn forward(synctex: &Synctex, path: &str, line: u32) -> Vec<Rect> {
    let tag = synctex.tag_for(path, PATHS).unwrap();
    synctex.forward(tag, line)
}

#[test]
fn source_to_pdf() {
    let synctex = load();
    // (path, line, page, v = bottom, H = height)
    for (path, line, page, bottom, height) in [
        ("main.tex", 3, 1, 134.764618, 6.918498),
        ("chap/one.tex", 1, 1, 148.656967, 8.855677),
        ("chap/one.tex", 3, 1, 158.674957, 6.807784),
        ("main.tex", 7, 2, 136.701797, 8.855677),
    ] {
        let rects = forward(&synctex, path, line);
        let rect = rects.first().unwrap_or_else(|| panic!("{path}:{line}"));
        assert_eq!(rect.page, page, "{path}:{line}");
        assert!(close(rect.x, 133.768356), "{path}:{line} {rect:?}");
        assert!(close(rect.width, 343.711060), "{path}:{line} {rect:?}");
        assert!(
            close(rect.y + rect.height, bottom),
            "{path}:{line} {rect:?}"
        );
        assert!(close(rect.height, height), "{path}:{line} {rect:?}");
    }
    // A line past the last typeset one maps to that one.
    assert_eq!(
        forward(&synctex, "chap/one.tex", 40),
        forward(&synctex, "chap/one.tex", 3)
    );
    // Files outside the project have no tag.
    assert!(synctex.tag_for("article.cls", PATHS).is_none());
}

#[test]
fn pdf_to_source() {
    let synctex = load();
    for (page, x, y, path, line) in [
        (1, 150.0, 137.0, "main.tex", 3),
        (1, 150.0, 149.0, "chap/one.tex", 1),
        (2, 150.0, 137.0, "main.tex", 7),
        (1, 200.0, 156.0, "chap/one.tex", 3),
    ] {
        let found = synctex.inverse(page, x, y).unwrap();
        assert_eq!(
            project_path(&found.input, PATHS),
            Some(path),
            "{page} {x} {y}"
        );
        assert_eq!(found.line, line, "{page} {x} {y}");
    }
    assert!(synctex.inverse(9, 1.0, 1.0).is_none());
}
