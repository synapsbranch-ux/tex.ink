//! The TeX Live package catalog, read from `texlive.tlpdb`.
//!
//! The database is a list of records separated by blank lines. Each line is
//! `key value`; file lists follow a `runfiles`/`docfiles`/`srcfiles` line as
//! lines that start with a space. Only `Package` records are kept (not
//! collections, schemes, installer records or per-architecture binaries).

use serde::Serialize;
use std::io::BufRead;
use utoipa::ToSchema;

/// One TeX Live package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TexPackage {
    /// TeX Live name, such as `tikz-cd`.
    pub name: String,
    /// One-line description.
    pub title: String,
    /// Longer description, joined into one paragraph.
    pub description: String,
    /// CTAN topics, such as `graphics`.
    pub topics: Vec<String>,
    pub license: Option<String>,
    pub version: Option<String>,
    /// CTAN path, such as `/graphics/pgf/contrib/tikz-cd`.
    pub ctan: Option<String>,
    /// LaTeX packages and classes it provides: `tikz-cd.sty`, `amsart.cls`.
    pub provides: Vec<String>,
}

impl TexPackage {
    /// The names usable with `\usepackage`, from the `.sty` files.
    pub fn sty_names(&self) -> impl Iterator<Item = &str> {
        self.provides.iter().filter_map(|f| f.strip_suffix(".sty"))
    }
}

#[derive(Default)]
struct Record {
    name: String,
    category: String,
    title: String,
    description: Vec<String>,
    topics: Vec<String>,
    license: Option<String>,
    version: Option<String>,
    ctan: Option<String>,
    provides: Vec<String>,
}

impl Record {
    fn finish(self) -> Option<TexPackage> {
        // `foo.x86_64-linux` holds binaries for one platform; `00texlive.*` is infrastructure.
        // Many LaTeX staples (koma-script, latex itself) are filed under TLCore.
        let wanted = matches!(self.category.as_str(), "Package" | "TLCore" | "ConTeXt");
        if !wanted || self.name.is_empty() || self.name.contains('.') || self.name.starts_with("00")
        {
            return None;
        }
        let mut provides = self.provides;
        provides.sort();
        provides.dedup();
        Some(TexPackage {
            name: self.name,
            title: self.title,
            description: self.description.join(" "),
            topics: self.topics,
            license: self.license,
            version: self.version,
            ctan: self.ctan,
            provides,
        })
    }
}

/// Reads every package of a `texlive.tlpdb`.
pub fn parse_tlpdb(reader: impl BufRead) -> std::io::Result<Vec<TexPackage>> {
    let mut out = Vec::new();
    let mut record = Record::default();
    let mut in_runfiles = false;
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            out.extend(std::mem::take(&mut record).finish());
            in_runfiles = false;
            continue;
        }
        if let Some(file) = line.strip_prefix(' ') {
            if in_runfiles {
                // ` RELOC/tex/latex/tikz-cd/tikz-cd.sty`, maybe with ` key=value` after it.
                let path = file.split_whitespace().next().unwrap_or("");
                let base = path.rsplit('/').next().unwrap_or(path);
                if (base.ends_with(".sty") || base.ends_with(".cls")) && !base.is_empty() {
                    record.provides.push(base.to_owned());
                }
            }
            continue;
        }
        let (key, value) = line.split_once(' ').unwrap_or((line.as_str(), ""));
        in_runfiles = key == "runfiles";
        match key {
            "name" => record.name = value.to_owned(),
            "category" => record.category = value.to_owned(),
            "shortdesc" => record.title = value.to_owned(),
            "longdesc" => record.description.push(value.trim().to_owned()),
            "catalogue-topics" => {
                record.topics = value.split_whitespace().map(str::to_owned).collect();
            }
            "catalogue-license" => record.license = Some(value.to_owned()),
            "catalogue-version" => record.version = Some(value.to_owned()),
            "catalogue-ctan" => record.ctan = Some(value.to_owned()),
            _ => {}
        }
    }
    out.extend(record.finish());
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn reads_packages_and_skips_the_rest() {
        let text = include_str!("../tests/fixtures/sample.tlpdb");
        let packages = parse_tlpdb(text.as_bytes()).unwrap();
        let names: Vec<_> = packages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["tikz-cd", "amsmath", "geometry"]);

        let cd = &packages[0];
        assert_eq!(cd.title, "Create commutative diagrams with TikZ");
        assert!(
            cd.description
                .starts_with("The general-purpose drawing package TikZ")
        );
        assert!(!cd.description.contains('\n'));
        assert_eq!(cd.provides, ["tikz-cd.sty"]);
        assert_eq!(cd.license.as_deref(), Some("lppl1.3"));
        assert!(cd.topics.contains(&"diagram-comm".to_owned()));
        assert_eq!(cd.ctan.as_deref(), Some("/graphics/pgf/contrib/tikz-cd"));

        let ams = &packages[1];
        assert!(ams.sty_names().any(|n| n == "amsmath"));
        assert!(ams.sty_names().any(|n| n == "amscd"));
        // Doc and source files are not "provided".
        assert!(
            ams.provides
                .iter()
                .all(|f| f.ends_with(".sty") || f.ends_with(".cls"))
        );
    }

    #[test]
    fn reads_the_real_database_when_given() {
        let Some(path) = std::env::var_os("TEST_TLPDB") else {
            return;
        };
        let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
        let packages = parse_tlpdb(file).unwrap();
        assert!(packages.len() > 4500, "{}", packages.len());
        let find = |n: &str| packages.iter().find(|p| p.name == n).unwrap();
        assert!(find("tools").sty_names().any(|n| n == "array"));
        assert!(find("pgf").sty_names().any(|n| n == "tikz"));
        assert!(
            find("koma-script")
                .provides
                .iter()
                .any(|f| f == "scrartcl.cls")
        );
    }
}
