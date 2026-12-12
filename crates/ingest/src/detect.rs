//! Detection of the main document and the compiler of an imported project.

/// The compiler a project needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectedCompiler {
    Pdflatex,
    Xelatex,
    Lualatex,
    Latex,
}

/// Picks the main document among `.tex` files `(path, text)`: files with
/// `\documentclass`, preferring the root, then common names, then the
/// shortest path.
pub fn main_document(docs: &[(String, String)]) -> Option<&(String, String)> {
    const PREFERRED: [&str; 6] = [
        "main.tex",
        "paper.tex",
        "thesis.tex",
        "article.tex",
        "report.tex",
        "document.tex",
    ];
    docs.iter()
        .filter(|(path, text)| {
            path.to_ascii_lowercase().ends_with(".tex") && has_documentclass(text)
        })
        .min_by_key(|(path, _)| {
            let depth = path.matches('/').count();
            let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
            let rank = PREFERRED
                .iter()
                .position(|p| *p == name)
                .unwrap_or(PREFERRED.len());
            (depth, rank, path.len(), path.clone())
        })
}

fn has_documentclass(text: &str) -> bool {
    text.lines().any(|line| {
        let code = line.split('%').next().unwrap_or("");
        code.contains("\\documentclass")
    })
}

/// Reads the compiler from a `% !TEX program = ...` magic comment, then
/// from packages that need a Unicode engine.
pub fn compiler(main_text: &str) -> DetectedCompiler {
    for line in main_text.lines().take(20) {
        let lower = line.trim().to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix('%') {
            let rest = rest.trim_start();
            if let Some(program) = rest
                .strip_prefix("!tex program")
                .or_else(|| rest.strip_prefix("!tex ts-program"))
            {
                let program = program.trim_start_matches([' ', '=']).trim();
                match program {
                    "xelatex" => return DetectedCompiler::Xelatex,
                    "lualatex" => return DetectedCompiler::Lualatex,
                    "pdflatex" => return DetectedCompiler::Pdflatex,
                    "latex" => return DetectedCompiler::Latex,
                    _ => {}
                }
            }
        }
    }
    let code: String = main_text
        .lines()
        .map(|l| l.split('%').next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n");
    const LUA: [&str; 5] = [
        "luacode",
        "luatexja",
        "\\directlua",
        "luaotfload",
        "luatextra",
    ];
    const XE: [&str; 4] = ["xecjk", "xeindex", "xltxtra", "xunicode"];
    let lower = code.to_ascii_lowercase();
    if LUA.iter().any(|p| lower.contains(p)) {
        DetectedCompiler::Lualatex
    } else if XE.iter().any(|p| lower.contains(p))
        || lower.contains("{fontspec}")
        || lower.contains("{polyglossia}")
    {
        DetectedCompiler::Xelatex
    } else {
        DetectedCompiler::Pdflatex
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(path: &str, text: &str) -> (String, String) {
        (path.into(), text.into())
    }

    #[test]
    fn picks_the_main_document() {
        let docs = vec![
            d("chapters/intro.tex", "\\section{Intro}"),
            d("old/main.tex", "\\documentclass{article}"),
            d("thesis.tex", "\\documentclass{book}"),
            d("main.tex", "% \\documentclass commented out\n\\input{x}"),
            d("zz.tex", "\\documentclass{article}"),
        ];
        assert_eq!(main_document(&docs).unwrap().0, "thesis.tex");
        assert!(main_document(&[d("a.tex", "no class")]).is_none());
    }

    #[test]
    fn detects_compilers() {
        assert_eq!(
            compiler("% !TEX program = xelatex\n\\documentclass{article}"),
            DetectedCompiler::Xelatex
        );
        assert_eq!(
            compiler("%!TEX TS-program = lualatex"),
            DetectedCompiler::Lualatex
        );
        assert_eq!(
            compiler("\\usepackage{fontspec}"),
            DetectedCompiler::Xelatex
        );
        assert_eq!(
            compiler("\\usepackage{luacode}"),
            DetectedCompiler::Lualatex
        );
        assert_eq!(
            compiler("% \\usepackage{fontspec}\n\\usepackage{amsmath}"),
            DetectedCompiler::Pdflatex
        );
    }
}
