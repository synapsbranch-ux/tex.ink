//! Printed copies (P1): the product catalog, Lulu product ids, generated
//! covers, prices, and sending paid orders to the printer.
//!
//! The interior is the project's compiled PDF as it was when the order was
//! placed; the cover is drawn by TexInk with TikZ in the compile sandbox at
//! the exact size Lulu gives for the product and page count. Both are kept
//! as blobs and handed to Lulu as signed links.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use texink_billing::Stripe;
use texink_contracts::{ApiError, ErrorCode};
use texink_db::notifications::{Kind, New};
use texink_db::print::{JobState, Order, OrderStatus};
use texink_integrations::lulu::{Address, Job, Lulu, LuluError, NewJob};
use texink_storage::BlobHash;
use utoipa::ToSchema;

use crate::ApiContext;

/// How long Lulu may fetch an order's files.
const FILE_URL_TTL: Duration = Duration::from_secs(14 * 86_400);

#[derive(Clone)]
pub struct PrintService {
    pub lulu: Arc<Lulu>,
    pub stripe: Stripe,
    pub webhook_secret: String,
    pub markup_percent: u32,
    pub currency: String,
    pub public_url: String,
}

impl std::fmt::Debug for PrintService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrintService")
            .field("currency", &self.currency)
            .finish_non_exhaustive()
    }
}

pub(crate) fn service(ctx: &ApiContext) -> Result<&PrintService, ApiError> {
    ctx.print.as_ref().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "printing is not set up on this installation",
        )
    })
}

pub(crate) fn map_lulu(error: LuluError) -> ApiError {
    match &error {
        LuluError::Status {
            status: 400,
            message,
        } => {
            tracing::info!(%message, "Lulu refused a request");
            ApiError::new(
                ErrorCode::BadRequest,
                "the printer cannot make this: check the address, or pick another size or binding",
            )
        }
        _ => {
            tracing::warn!(%error, "Lulu request failed");
            ApiError::new(
                ErrorCode::Unavailable,
                "the printer could not be reached; try again",
            )
        }
    }
}

/// One choice of a catalog list.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PrintChoice {
    pub id: &'static str,
    pub label: &'static str,
    pub note: &'static str,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Binding {
    pub id: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    pub min_pages: u32,
    pub max_pages: u32,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Trim {
    pub id: &'static str,
    pub label: &'static str,
    /// Width and height in points.
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CoverTheme {
    pub id: &'static str,
    pub label: &'static str,
    /// Background and text colours, `#rrggbb`.
    pub background: &'static str,
    pub text: &'static str,
    pub accent: &'static str,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PrintCatalog {
    pub available: bool,
    pub currency: String,
    pub bindings: Vec<Binding>,
    pub trims: Vec<Trim>,
    pub inks: Vec<PrintChoice>,
    pub papers: Vec<PrintChoice>,
    pub finishes: Vec<PrintChoice>,
    pub shipping: Vec<PrintChoice>,
    pub themes: Vec<CoverTheme>,
    pub max_quantity: u32,
}

pub const BINDINGS: [Binding; 4] = [
    Binding {
        id: "paperback",
        label: "Paperback book",
        note: "Perfect bound with a printed spine",
        min_pages: 32,
        max_pages: 800,
    },
    Binding {
        id: "hardcover",
        label: "Hardcover book",
        note: "Case wrap: a printed hard cover",
        min_pages: 24,
        max_pages: 800,
    },
    Binding {
        id: "coil",
        label: "Spiral bound",
        note: "Lies flat: notes, reports, workbooks",
        min_pages: 2,
        max_pages: 470,
    },
    Binding {
        id: "saddle",
        label: "Stapled booklet",
        note: "Saddle stitch, for short documents",
        min_pages: 4,
        max_pages: 48,
    },
];

pub const TRIMS: [Trim; 4] = [
    Trim {
        id: "a4",
        label: "A4 (210 × 297 mm)",
        width: 595.28,
        height: 841.89,
    },
    Trim {
        id: "letter",
        label: "US Letter (8.5 × 11 in)",
        width: 612.0,
        height: 792.0,
    },
    Trim {
        id: "a5",
        label: "A5 (148 × 210 mm)",
        width: 419.53,
        height: 595.28,
    },
    Trim {
        id: "trade",
        label: "US Trade (6 × 9 in)",
        width: 432.0,
        height: 648.0,
    },
];

const INKS: [PrintChoice; 3] = [
    PrintChoice {
        id: "bw",
        label: "Black and white",
        note: "Text and line art",
    },
    PrintChoice {
        id: "color",
        label: "Standard colour",
        note: "Charts and figures in colour",
    },
    PrintChoice {
        id: "premium",
        label: "Premium colour",
        note: "Photos; needs coated paper",
    },
];

const PAPERS: [PrintChoice; 2] = [
    PrintChoice {
        id: "uncoated",
        label: "Uncoated white",
        note: "60# paper, easy to write on",
    },
    PrintChoice {
        id: "coated",
        label: "Coated white",
        note: "80# paper, richer colour",
    },
];

const FINISHES: [PrintChoice; 2] = [
    PrintChoice {
        id: "matte",
        label: "Matte cover",
        note: "Soft, no glare",
    },
    PrintChoice {
        id: "gloss",
        label: "Gloss cover",
        note: "Shiny, vivid colour",
    },
];

const SHIPPING: [PrintChoice; 4] = [
    PrintChoice {
        id: "MAIL",
        label: "Standard mail",
        note: "Cheapest, slowest",
    },
    PrintChoice {
        id: "GROUND",
        label: "Ground",
        note: "Tracked",
    },
    PrintChoice {
        id: "EXPEDITED",
        label: "Expedited",
        note: "Tracked, faster",
    },
    PrintChoice {
        id: "EXPRESS",
        label: "Express",
        note: "Tracked, fastest",
    },
];

pub const THEMES: [CoverTheme; 5] = [
    CoverTheme {
        id: "midnight",
        label: "Midnight",
        background: "#1f2a44",
        text: "#ffffff",
        accent: "#e0b35a",
    },
    CoverTheme {
        id: "paper",
        label: "Paper",
        background: "#f7f4ee",
        text: "#1c1c1c",
        accent: "#b3392f",
    },
    CoverTheme {
        id: "forest",
        label: "Forest",
        background: "#23422f",
        text: "#f4f1e8",
        accent: "#a8c98f",
    },
    CoverTheme {
        id: "crimson",
        label: "Crimson",
        background: "#7a1f2b",
        text: "#fff7f0",
        accent: "#f2c4a8",
    },
    CoverTheme {
        id: "slate",
        label: "Slate",
        background: "#e9edf2",
        text: "#17212f",
        accent: "#2f6fd6",
    },
];

pub const MAX_QUANTITY: u32 = 50;

pub fn catalog(available: bool, currency: &str) -> PrintCatalog {
    PrintCatalog {
        available,
        currency: currency.to_owned(),
        bindings: BINDINGS.to_vec(),
        trims: TRIMS.to_vec(),
        inks: INKS.to_vec(),
        papers: PAPERS.to_vec(),
        finishes: FINISHES.to_vec(),
        shipping: SHIPPING.to_vec(),
        themes: THEMES.to_vec(),
        max_quantity: MAX_QUANTITY,
    }
}

/// What a customer chose.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PrintOptions {
    pub binding: String,
    pub trim: String,
    pub ink: String,
    pub paper: String,
    pub finish: String,
    pub quantity: u32,
    pub shipping: String,
    pub cover: CoverDesign,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CoverDesign {
    pub theme: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub author: String,
    /// A picture from the project (PNG or JPEG), by path.
    #[serde(default)]
    pub image: Option<String>,
    /// `full` (the picture fills the front) or `framed` (above the title).
    #[serde(default)]
    pub layout: Option<String>,
}

/// A picture placed on the cover: its name in the cover's compile and its
/// size in pixels.
#[derive(Debug, Clone)]
pub struct CoverImage {
    pub file: String,
    pub width: u32,
    pub height: u32,
}

/// Width and height of a PNG or JPEG, in pixels.
pub fn image_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") && data.len() >= 24 && &data[12..16] == b"IHDR" {
        let w = u32::from_be_bytes(data[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(data[20..24].try_into().ok()?);
        return (w > 0 && h > 0).then_some((w, h));
    }
    if data.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2;
        while i + 9 < data.len() {
            if data[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = data[i + 1];
            if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) || marker == 0xFF
            {
                i += if marker == 0xFF { 1 } else { 2 };
                continue;
            }
            let len = usize::from(u16::from_be_bytes([data[i + 2], data[i + 3]]));
            let sof = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
            if sof {
                let h = u32::from(u16::from_be_bytes([data[i + 5], data[i + 6]]));
                let w = u32::from(u16::from_be_bytes([data[i + 7], data[i + 8]]));
                return (w > 0 && h > 0).then_some((w, h));
            }
            i += 2 + len;
        }
    }
    None
}

/// The resolution a picture prints at on the cover, in dots per inch.
pub fn cover_image_dpi(product: &Product, design: &CoverDesign, image: &CoverImage) -> u32 {
    let (rw, rh) = image_region(product, design, 0.0).2;
    let s = fit_scale(rw, rh, image, design_layout(design) == "full");
    (72.0 / s).round() as u32
}

fn design_layout(design: &CoverDesign) -> &str {
    match design.layout.as_deref() {
        Some("framed") => "framed",
        _ => "full",
    }
}

/// Where the picture goes on the front panel: (x, y, (width, height)), for
/// a sheet whose front starts at `front_x` (the height is the trim's plus
/// bleed when known by the caller; this uses the trim for the size).
fn image_region(product: &Product, design: &CoverDesign, front_x: f64) -> (f64, f64, (f64, f64)) {
    let (w, h) = (product.trim.width, product.trim.height);
    if design_layout(design) == "full" {
        (front_x, 0.0, (w, h))
    } else {
        let margin = (w * 0.12).max(30.0);
        (
            front_x + margin,
            h * 0.42,
            (w - 2.0 * margin, h * 0.58 - margin),
        )
    }
}

/// Scale from pixels to points: cover the region (`fill`) or fit inside it.
fn fit_scale(rw: f64, rh: f64, image: &CoverImage, fill: bool) -> f64 {
    let (sx, sy) = (rw / f64::from(image.width), rh / f64::from(image.height));
    if fill { sx.max(sy) } else { sx.min(sy) }
}

/// A checked choice: the Lulu product id and what it needs.
#[derive(Debug, Clone)]
pub struct Product {
    pub pod_package_id: String,
    pub binding: &'static Binding,
    pub trim: &'static Trim,
    pub theme: &'static CoverTheme,
}

fn bad(message: &str) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, message)
}

/// Checks the options and builds Lulu's 27-character product id:
/// trim, ink and quality, binding, paper, finish, then no linen and no foil.
pub fn product(o: &PrintOptions) -> Result<Product, ApiError> {
    let binding = BINDINGS
        .iter()
        .find(|b| b.id == o.binding)
        .ok_or_else(|| bad("pick a binding"))?;
    let trim = TRIMS
        .iter()
        .find(|t| t.id == o.trim)
        .ok_or_else(|| bad("pick a size"))?;
    let theme = THEMES
        .iter()
        .find(|t| t.id == o.cover.theme)
        .ok_or_else(|| bad("pick a cover style"))?;
    let trim_code = match trim.id {
        "a4" => "0827X1169",
        "letter" => "0850X1100",
        "a5" => "0583X0827",
        _ => "0600X0900",
    };
    let ink = match o.ink.as_str() {
        "bw" => "BWSTD",
        "color" => "FCSTD",
        "premium" => "FCPRE",
        _ => return Err(bad("pick black and white or colour")),
    };
    let paper = match o.paper.as_str() {
        "uncoated" => "060UW444",
        "coated" => "080CW444",
        _ => return Err(bad("pick a paper")),
    };
    if o.ink == "premium" && o.paper != "coated" {
        return Err(bad("premium colour needs coated paper"));
    }
    let finish = match o.finish.as_str() {
        "matte" => "M",
        "gloss" => "G",
        _ => return Err(bad("pick a cover finish")),
    };
    let bind = match binding.id {
        "paperback" => "PB",
        "hardcover" => "CW",
        "coil" => "CO",
        _ => "SS",
    };
    if o.quantity == 0 || o.quantity > MAX_QUANTITY {
        return Err(bad("order between 1 and 50 copies"));
    }
    if !SHIPPING.iter().any(|s| s.id == o.shipping) {
        return Err(bad("pick a shipping speed"));
    }
    let title = o.cover.title.trim();
    if title.is_empty() || title.chars().count() > 120 {
        return Err(bad("give the cover a title (up to 120 characters)"));
    }
    if o.cover.subtitle.chars().count() > 200 || o.cover.author.chars().count() > 120 {
        return Err(bad("the subtitle or author is too long"));
    }
    Ok(Product {
        pod_package_id: format!("{trim_code}{ink}{bind}{paper}{finish}XX"),
        binding,
        trim,
        theme,
    })
}

/// Checks an address enough to give Lulu something it can price.
pub fn check_address(a: &Address) -> Result<(), ApiError> {
    let fields = [
        (&a.name, "name"),
        (&a.street1, "street"),
        (&a.city, "city"),
        (&a.postcode, "postcode"),
        (&a.phone_number, "phone number"),
        (&a.email, "email"),
    ];
    for (value, label) in fields {
        let v = value.trim();
        if v.is_empty() || v.chars().count() > 200 || v.chars().any(char::is_control) {
            return Err(bad(&format!("fill in the {label}")));
        }
    }
    if a.country_code.len() != 2 || !a.country_code.chars().all(|c| c.is_ascii_uppercase()) {
        return Err(bad("pick a country"));
    }
    if !a.email.contains('@') {
        return Err(bad("enter a valid email address"));
    }
    Ok(())
}

/// Width and height of the first page of a PDF, in points.
pub fn first_page_size(pdf: &[u8]) -> Option<(f64, f64)> {
    media_box(pdf).or_else(|| {
        // pdflatex keeps page objects in compressed object streams.
        let mut at = 0;
        for _ in 0..400 {
            let start = find(&pdf[at..], b"stream")? + at + 6;
            let body = match pdf.get(start) {
                Some(b'\r') if pdf.get(start + 1) == Some(&b'\n') => start + 2,
                Some(b'\n' | b'\r') => start + 1,
                _ => {
                    at = start;
                    continue;
                }
            };
            let end = find(&pdf[body..], b"endstream")? + body;
            at = end + 9;
            let mut out = Vec::new();
            let mut reader =
                std::io::Read::take(flate2::read::ZlibDecoder::new(&pdf[body..end]), 4 << 20);
            if std::io::Read::read_to_end(&mut reader, &mut out).is_ok()
                && let Some(size) = media_box(&out)
            {
                return Some(size);
            }
        }
        None
    })
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn media_box(data: &[u8]) -> Option<(f64, f64)> {
    let at = find(data, b"/MediaBox")?;
    let rest = &data[at + 9..];
    let open = rest.iter().position(|&b| b == b'[')?;
    let close = rest.iter().position(|&b| b == b']')?;
    if close < open || close - open > 200 {
        return None;
    }
    let inside = std::str::from_utf8(&rest[open + 1..close]).ok()?;
    let n: Vec<f64> = inside
        .split_whitespace()
        .filter_map(|v| v.parse().ok())
        .collect();
    (n.len() == 4).then(|| ((n[2] - n[0]).abs(), (n[3] - n[1]).abs()))
}

/// The catalog size closest to a page size, if within 3%.
pub fn matching_trim(width: f64, height: f64) -> Option<&'static Trim> {
    TRIMS.iter().find(|t| {
        ((t.width - width).abs() / t.width) < 0.03 && ((t.height - height).abs() / t.height) < 0.03
    })
}

fn escape_tex(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\textbackslash{}"),
            '{' | '}' | '$' | '&' | '#' | '_' | '%' => {
                out.push('\\');
                out.push(c);
            }
            '^' => out.push_str("\\textasciicircum{}"),
            '~' => out.push_str("\\textasciitilde{}"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn rgb(hex: &str) -> String {
    let h = hex.trim_start_matches('#');
    let part = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0);
    format!("{},{},{}", part(0), part(2), part(4))
}

/// The cover as a standalone LaTeX document: back, spine and front on one
/// sheet of `width` × `height` points, with Lulu's 0.125 in bleed.
pub fn cover_tex(
    product: &Product,
    design: &CoverDesign,
    pages: u32,
    width: f64,
    height: f64,
    image: Option<&CoverImage>,
) -> String {
    let theme = product.theme;
    let trim_w = product.trim.width;
    // Spine: Lulu's paperback rule (pages / 444 in + 0.06 in); none for
    // spiral and stapled bindings. What is left around the two panels is
    // bleed (and the board wrap of hard covers), split evenly.
    let spine = match product.binding.id {
        "paperback" | "hardcover" => (f64::from(pages) / 444.0 + 0.06) * 72.0,
        _ => 0.0,
    }
    .min((width - 2.0 * trim_w).max(0.0));
    let edge = ((width - spine - 2.0 * trim_w) / 2.0).max(0.0);
    let back_end = edge + trim_w;
    let vedge = ((height - product.trim.height) / 2.0).max(0.0);
    let front_x = back_end + spine;
    let margin = (trim_w * 0.12).max(30.0);
    let text_w = trim_w - 2.0 * margin;
    let title = escape_tex(design.title.trim());
    let subtitle = escape_tex(design.subtitle.trim());
    let author = escape_tex(design.author.trim());
    // Type sized to the panel, so a large book gets large type.
    let title_size = (trim_w * 0.07).round();
    let sub_size = (trim_w * 0.034).round();
    let author_size = (trim_w * 0.032).round();
    let small_size = (trim_w * 0.018).round().max(7.0);
    let framed = image.is_some() && design_layout(design) == "framed";
    let (band_y, title_y, sub_y) = if framed {
        (height * 0.38, height * 0.35, height * 0.22)
    } else {
        (height * 0.68, height * 0.62, height * 0.44)
    };
    let mut body = format!("\\fill[bg] (0,0) rectangle ({width:.2},{height:.2});\n");
    if let Some(img) = image {
        // Full: the picture covers the front panel and its bleed, with a
        // veil of the theme colour behind the words. Framed: it fits in a
        // box above the title.
        let (rx, ry, rw, rh, fill) = if framed {
            let (x, y, (w, h)) = image_region(product, design, front_x);
            (x, y + vedge, w, h, false)
        } else {
            (front_x, 0.0, width - front_x, height, true)
        };
        let scale = fit_scale(rw, rh, img, fill);
        let (iw, ih) = (f64::from(img.width) * scale, f64::from(img.height) * scale);
        body.push_str(&format!(
            "\\begin{{scope}}\\clip ({rx:.2},{ry:.2}) rectangle ({x2:.2},{y2:.2});\n\\node[inner sep=0pt] at ({cx:.2},{cy:.2}) {{\\includegraphics[width={iw:.2}pt,height={ih:.2}pt]{{{file}}}}};\n\\end{{scope}}\n",
            x2 = rx + rw,
            y2 = ry + rh,
            cx = rx + rw / 2.0,
            cy = ry + rh / 2.0,
            file = img.file,
        ));
        if !framed {
            body.push_str(&format!(
                "\\fill[bg,opacity=0.72] ({front_x:.2},{y1:.2}) rectangle ({width:.2},{y2:.2});\n\\fill[bg,opacity=0.72] ({front_x:.2},0) rectangle ({width:.2},{y3:.2});\n",
                y1 = height * 0.36,
                y2 = height * 0.74,
                y3 = vedge + margin + author_size * 2.2,
            ));
        }
    }
    body.push_str(&format!(
        "\\fill[accent] ({fx:.2},{band:.2}) rectangle ({width:.2},{band2:.2});\n\\node[anchor=north west,text width={text_w:.2}pt,align=left,text=fg,font=\\sffamily\\bfseries\\fontsize{{{title_size}}}{{{lead}}}\\selectfont] at ({tx:.2},{ty:.2}) {{{title}}};\n",
        fx = front_x + margin,
        band = band_y,
        band2 = band_y + 4.0,
        tx = front_x + margin,
        ty = title_y,
        lead = (title_size * 1.2).round(),
    ));
    if !subtitle.is_empty() {
        body.push_str(&format!(
            "\\node[anchor=north west,text width={text_w:.2}pt,align=left,text=fg,font=\\sffamily\\fontsize{{{sub_size}}}{{{lead}}}\\selectfont] at ({tx:.2},{ty:.2}) {{{subtitle}}};\n",
            tx = front_x + margin,
            ty = sub_y,
            lead = (sub_size * 1.25).round(),
        ));
    }
    if !author.is_empty() {
        body.push_str(&format!(
            "\\node[anchor=south west,text width={text_w:.2}pt,align=left,text=fg,font=\\sffamily\\fontsize{{{author_size}}}{{{lead}}}\\selectfont] at ({tx:.2},{ty:.2}) {{{author}}};\n",
            lead = (author_size * 1.25).round(),
            tx = front_x + margin,
            ty = vedge + margin,
        ));
    }
    if spine >= 30.0 {
        let spine_text = if author.is_empty() {
            title.clone()
        } else {
            format!("{title}\\quad\\textmd{{{author}}}")
        };
        body.push_str(&format!(
            "\\node[rotate=-90,text=fg,font=\\sffamily\\bfseries\\small] at ({sx:.2},{sy:.2}) {{{spine_text}}};\n",
            sx = back_end + spine / 2.0,
            sy = height / 2.0,
        ));
    }
    body.push_str(&format!(
        "\\node[anchor=south west,text=fg,opacity=0.7,font=\\sffamily\\fontsize{{{small_size}}}{{{lead}}}\\selectfont] at ({bx:.2},{by:.2}) {{Typeset with TexInk}};\n",
        bx = edge + margin,
        lead = (small_size * 1.2).round(),
        by = vedge + margin,
    ));
    format!(
        "\\RequirePackage{{fix-cm}}\n\
         \\documentclass{{article}}\n\
         \\usepackage{{iftex}}\n\
         \\ifPDFTeX\\usepackage[utf8]{{inputenc}}\\IfFileExists{{lmodern.sty}}{{\\usepackage[T1]{{fontenc}}\\usepackage{{lmodern}}}}{{}}\\fi\n\
         \\usepackage[paperwidth={width:.2}pt,paperheight={height:.2}pt,margin=0pt]{{geometry}}\n\
         \\usepackage{{tikz}}\n\
         \\definecolor{{bg}}{{RGB}}{{{bg}}}\n\
         \\definecolor{{fg}}{{RGB}}{{{fg}}}\n\
         \\definecolor{{accent}}{{RGB}}{{{ac}}}\n\
         \\pagestyle{{empty}}\n\
         \\begin{{document}}\n\
         \\begin{{tikzpicture}}[remember picture,overlay,x=1pt,y=1pt,shift={{(current page.south west)}}]\n\
         {body}\
         \\end{{tikzpicture}}\n\
         \\end{{document}}\n",
        bg = rgb(theme.background),
        fg = rgb(theme.text),
        ac = rgb(theme.accent),
    )
}

/// What the customer pays for Lulu's price, in cents.
pub fn price_cents(cost: f64, markup_percent: u32) -> (i64, i64) {
    let cost_cents = (cost * 100.0).ceil() as i64;
    let price = (cost * 100.0 * (100.0 + f64::from(markup_percent)) / 100.0).ceil() as i64;
    (cost_cents, price)
}

/// Our status for Lulu's.
pub fn status_of(lulu: &str) -> OrderStatus {
    match lulu {
        "IN_PRODUCTION" | "PRODUCTION_READY" => OrderStatus::InProduction,
        "SHIPPED" => OrderStatus::Shipped,
        "CANCELED" | "REJECTED" => OrderStatus::Refunded,
        "ERROR" => OrderStatus::Failed,
        _ => OrderStatus::Submitted,
    }
}

/// Lulu still lets the job be canceled.
pub fn cancellable(lulu: Option<&str>) -> bool {
    matches!(
        lulu,
        Some("CREATED" | "UNPAID" | "PAYMENT_IN_PROGRESS" | "PRODUCTION_DELAYED")
    )
}

async fn notify(ctx: &ApiContext, order: &Order, title: &str, body: &str) {
    if let Err(error) = ctx
        .db
        .notifications()
        .create(New {
            user_id: order.user_id,
            kind: Kind::Print,
            project_id: order.project_id,
            actor_id: None,
            title,
            body,
            url: &format!("/account/orders?order={}", order.id),
        })
        .await
    {
        tracing::warn!(%error, "could not notify about a print order");
    }
}

/// A paid order goes to the printer. Failures leave it `failed` for the
/// retry job, never charged twice.
pub async fn submit(ctx: &ApiContext, order: &Order) -> Result<(), ApiError> {
    let p = service(ctx)?;
    let address: Address =
        serde_json::from_value(order.address.clone()).map_err(ApiError::internal)?;
    let interior = BlobHash::parse(&order.interior_sha256).map_err(ApiError::internal)?;
    let cover = BlobHash::parse(&order.cover_sha256).map_err(ApiError::internal)?;
    let interior_url = ctx
        .storage
        .presign_get(&interior, FILE_URL_TTL)
        .await
        .map_err(ApiError::internal)?;
    let cover_url = ctx
        .storage
        .presign_get(&cover, FILE_URL_TTL)
        .await
        .map_err(ApiError::internal)?;
    let external_id = order.id.to_string();
    let result = p
        .lulu
        .create_job(&NewJob {
            external_id: &external_id,
            title: &order.title,
            pod_package_id: &order.pod_package_id,
            quantity: order.quantity as u32,
            interior_url: &interior_url,
            cover_url: &cover_url,
            address: &address,
            shipping_level: &order.shipping_level,
            contact_email: &address.email,
        })
        .await;
    match result {
        Ok(job) => {
            ctx.db
                .print_orders()
                .submitted(order.id, job.id, &job.status)
                .await?;
            if status_of(&job.status) != OrderStatus::Submitted {
                // Refused on arrival (files unreadable, say): record it now.
                let fresh = ctx.db.print_orders().get(order.id).await?;
                if let Some(fresh) = fresh {
                    return record(ctx, &fresh, &job).await;
                }
            }
            notify(
                ctx,
                order,
                &format!("Your order of “{}” is paid", order.title),
                "It is with the printer. You can still cancel it within the hour.",
            )
            .await;
            Ok(())
        }
        Err(error) => {
            tracing::warn!(%error, order = %order.id, "print job not accepted yet");
            ctx.db
                .print_orders()
                .transition(
                    order.id,
                    &[OrderStatus::Paid, OrderStatus::Failed],
                    OrderStatus::Failed,
                    Some("The printer could not be reached yet; TexInk will try again."),
                )
                .await?;
            Err(map_lulu(error))
        }
    }
}

/// Refunds a paid order in full.
pub async fn refund(ctx: &ApiContext, order: &Order, message: &str) -> Result<(), ApiError> {
    let p = service(ctx)?;
    if let Some(intent) = order.payment_intent.as_deref() {
        p.stripe
            .refund(intent, &order.id.to_string())
            .await
            .map_err(|e| {
                tracing::warn!(error = %e, "Stripe refund failed");
                ApiError::new(
                    ErrorCode::Unavailable,
                    "the refund could not be made; try again",
                )
            })?;
    }
    ctx.db
        .print_orders()
        .transition(
            order.id,
            &[
                OrderStatus::Paid,
                OrderStatus::Submitted,
                OrderStatus::Failed,
                OrderStatus::Refunded,
            ],
            OrderStatus::Refunded,
            Some(message),
        )
        .await?;
    notify(
        ctx,
        order,
        &format!("Your order of “{}” was refunded", order.title),
        message,
    )
    .await;
    Ok(())
}

/// Records what Lulu says about a job (webhook or poll).
pub async fn record(ctx: &ApiContext, order: &Order, job: &Job) -> Result<(), ApiError> {
    if matches!(
        order.status,
        OrderStatus::Canceled | OrderStatus::Refunded | OrderStatus::PendingPayment
    ) && job.status != "SHIPPED"
    {
        return Ok(());
    }
    let status = status_of(&job.status);
    let message = match job.status.as_str() {
        "REJECTED" => Some(
            job.message
                .clone()
                .unwrap_or_else(|| "The printer could not use the files.".into()),
        ),
        "CANCELED" => Some("Canceled.".to_owned()),
        _ => None,
    };
    let changed = ctx
        .db
        .print_orders()
        .record_job(
            order.id,
            JobState {
                lulu_status: &job.status,
                status: if status == OrderStatus::Refunded {
                    order.status
                } else {
                    status
                },
                message: message.as_deref(),
                tracking_urls: &job.tracking_urls,
                carrier: job.carrier.as_deref(),
                arrival_min: job.arrival_min.as_deref(),
                arrival_max: job.arrival_max.as_deref(),
            },
        )
        .await?;
    if status == OrderStatus::Refunded && job.status == "REJECTED" {
        refund(
            ctx,
            order,
            &format!(
                "The printer refused the order: {}. You were refunded in full.",
                message.as_deref().unwrap_or("no reason given")
            ),
        )
        .await?;
    } else if changed && status == OrderStatus::Shipped {
        notify(
            ctx,
            order,
            &format!("Your copies of “{}” have shipped", order.title),
            &match (&job.carrier, job.tracking_urls.first()) {
                (Some(c), Some(_)) => {
                    format!("{c} is delivering them. Track the parcel from your orders.")
                }
                _ => "Track the parcel from your orders.".to_owned(),
            },
        )
        .await;
    }
    Ok(())
}

/// Background: sends paid orders that did not reach the printer, and asks
/// Lulu about orders with no news (when webhooks are not configured).
pub async fn poll(ctx: &ApiContext, quiet_secs: i64) -> Result<usize, ApiError> {
    let Some(p) = ctx.print.as_ref() else {
        return Ok(0);
    };
    ctx.db.print_orders().expire_unpaid().await?;
    let orders = ctx.db.print_orders().to_poll(quiet_secs, 50).await?;
    let mut done = 0;
    for order in orders {
        let outcome = match order.lulu_job_id {
            None => submit(ctx, &order).await,
            Some(job) => match p.lulu.job(job).await {
                Ok(job) => record(ctx, &order, &job).await,
                Err(error) => Err(map_lulu(error)),
            },
        };
        match outcome {
            Ok(()) => done += 1,
            Err(error) => tracing::info!(order = %order.id, %error, "print order poll failed"),
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    fn options() -> PrintOptions {
        PrintOptions {
            binding: "paperback".into(),
            trim: "trade".into(),
            ink: "bw".into(),
            paper: "uncoated".into(),
            finish: "matte".into(),
            quantity: 2,
            shipping: "MAIL".into(),
            cover: CoverDesign {
                theme: "midnight".into(),
                title: "On {Things} & 100%".into(),
                subtitle: String::new(),
                author: "Ada".into(),
                image: None,
                layout: None,
            },
        }
    }

    #[test]
    fn pictures_on_covers() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(1200u32.to_be_bytes());
        png.extend(1800u32.to_be_bytes());
        assert_eq!(image_size(&png), Some((1200, 1800)));
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC0, 0, 17, 8, 0x02, 0x58, 0x03, 0x20, 3, 0,
            0, 0, 0, 0, 0, 0, 0,
        ];
        assert_eq!(image_size(&jpeg), Some((800, 600)));
        assert_eq!(image_size(b"GIF89a"), None);

        let p = product(&options()).unwrap();
        let image = CoverImage {
            file: "cover-image.png".into(),
            width: 1200,
            height: 1800,
        };
        let mut design = options().cover;
        // 6 × 9 in front filled by 1200 × 1800 px: 200 dpi.
        assert_eq!(cover_image_dpi(&p, &design, &image), 200);
        let tex = cover_tex(&p, &design, 300, 900.0, 666.0, Some(&image));
        assert!(tex.contains("\\includegraphics[width="));
        assert!(tex.contains("{cover-image.png}"));
        assert!(tex.contains("opacity=0.72"), "a veil behind the title");
        design.layout = Some("framed".into());
        let tex = cover_tex(&p, &design, 300, 900.0, 666.0, Some(&image));
        assert!(!tex.contains("opacity=0.72"));
        assert!(
            cover_image_dpi(&p, &design, &image) > 200,
            "framed is smaller"
        );
    }

    #[test]
    fn product_ids() {
        let p = product(&options()).unwrap();
        assert_eq!(p.pod_package_id, "0600X0900BWSTDPB060UW444MXX");
        assert_eq!(p.pod_package_id.len(), 27);
        let mut o = options();
        o.ink = "premium".into();
        assert!(product(&o).is_err(), "premium needs coated");
        o.paper = "coated".into();
        o.binding = "coil".into();
        o.trim = "a4".into();
        o.finish = "gloss".into();
        assert_eq!(
            product(&o).unwrap().pod_package_id,
            "0827X1169FCPRECO080CW444GXX"
        );
        o.quantity = 51;
        assert!(product(&o).is_err());
    }

    #[test]
    fn covers_escape_text_and_fit_the_sheet() {
        let p = product(&options()).unwrap();
        let tex = cover_tex(&p, &options().cover, 300, 900.0, 666.0, None);
        assert!(tex.contains("On \\{Things\\} \\& 100\\%"));
        assert!(tex.contains("paperwidth=900.00pt"));
        assert!(tex.contains("rotate=-90"), "a 300-page spine gets text");
    }

    #[test]
    fn pages_and_prices() {
        let pdf = b"%PDF-1.5\n1 0 obj << /Type /Page /MediaBox [0 0 595.276 841.89] >>";
        let (w, h) = first_page_size(pdf).unwrap();
        assert_eq!(matching_trim(w, h).unwrap().id, "a4");
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut z, b"<< /Type /Page /MediaBox [0 0 612 792] >>").unwrap();
        let mut packed =
            b"%PDF-1.5\n5 0 obj << /Type /ObjStm /Filter /FlateDecode >>\nstream\n".to_vec();
        packed.extend(z.finish().unwrap());
        packed.extend(b"\nendstream\nendobj\n");
        let (w, h) = first_page_size(&packed).unwrap();
        assert_eq!(matching_trim(w, h).unwrap().id, "letter");
        assert_eq!(price_cents(10.0, 20), (1000, 1200));
        assert_eq!(status_of("SHIPPED"), OrderStatus::Shipped);
        assert!(cancellable(Some("PRODUCTION_DELAYED")));
        assert!(!cancellable(Some("IN_PRODUCTION")));
    }
}
