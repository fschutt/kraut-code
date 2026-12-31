//! Office document reading & writing directly reusing `azlin-office-core` (`azoffice`).
//!
//! Pure Rust, zero `libazul`, bounded zip-bomb checks:
//! - Read `.docx`, `.odt`, and `.xlsx` into clean Markdown (for `Read` tool, `kraut doc`, and GUI)
//! - Write Markdown into a real `.docx` file (`kraut doc input.md --to-docx output.docx`)
//!
//! Gives every provider — including free and local models — a built-in "Claude Desktop"
//! document workflow without external tools like LibreOffice or pandoc.

use azoffice::docx::{self, Block, Document, Kind, Run};
use azoffice::docx_read;
use azoffice::odf;
use azoffice::package::Limits;
use azoffice::xlsx_peek::{Peek, PeekValue};
use regex::Regex;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

/// Returns `true` when `path` is a supported Office document (`.docx`, `.odt`, `.xlsx`).
pub fn is_office_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(ext.to_ascii_lowercase().as_str(), "docx" | "odt" | "xlsx")
}

/// Returns `true` when `path` has an HTML extension (`.html` or `.htm`).
pub fn is_html_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(ext.to_ascii_lowercase().as_str(), "html" | "htm")
}

fn replace_with_re(
    slot: &OnceLock<Option<Regex>>,
    pattern: &str,
    input: &str,
    rep: &str,
) -> String {
    if let Some(re) = slot.get_or_init(|| Regex::new(pattern).ok()).as_ref() {
        re.replace_all(input, rep).into_owned()
    } else {
        input.to_string()
    }
}

fn decode_html_entities_single_pass(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after_amp = &rest[amp + 1..];
        if let Some(semi) = after_amp.find(';')
            && semi <= 12
        {
            let entity = &after_amp[..semi];
            let decoded: Option<char> = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after_amp[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after_amp;
    }
    out.push_str(rest);
    out
}

/// Converts HTML into readable Markdown by stripping scripts/styles/comments and mapping
/// headings, paragraphs, line breaks, list items, inline code, `<pre>` blocks, links,
/// blockquotes, rules, and common HTML entities.
pub fn html_to_markdown(html: &str) -> String {
    static STRIP_BLOCKS: OnceLock<Option<Regex>> = OnceLock::new();
    static PRE_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static INLINE_CODE_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static LINK_DQ_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static LINK_SQ_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static HEADING_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static LI_OPEN_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static LI_CLOSE_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static BR_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static HR_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static BLOCKQUOTE_OPEN_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static TR_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static BLOCK_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static TAG_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static MANY_NL_RE: OnceLock<Option<Regex>> = OnceLock::new();

    let stripped = replace_with_re(
        &STRIP_BLOCKS,
        r"(?is)<!--.*?-->|<script\b[^>]*>.*?</script>|<style\b[^>]*>.*?</style>|<noscript\b[^>]*>.*?</noscript>|<svg\b[^>]*>.*?</svg>|<head\b[^>]*>.*?</head>",
        html,
        "",
    );

    // Pick a placeholder prefix guaranteed not to appear in the source HTML.
    let mut marker = "KRAUTPREBLOCK".to_string();
    while stripped.contains(&marker) {
        marker.push('X');
    }

    let mut pre_blocks: Vec<String> = Vec::new();
    let with_pre_placeholders = if let Some(re) = PRE_RE
        .get_or_init(|| Regex::new(r"(?is)<pre\b[^>]*>(.*?)</pre>").ok())
        .as_ref()
    {
        re.replace_all(&stripped, |caps: &regex::Captures<'_>| {
            let inner_no_tags = replace_with_re(&TAG_RE, r"(?is)<[^>]+>", &caps[1], "");
            let decoded = decode_html_entities_single_pass(&inner_no_tags);
            let idx = pre_blocks.len();
            pre_blocks.push(decoded.trim_matches('\n').to_string());
            format!("\n\n{marker}{idx}END\n\n")
        })
        .into_owned()
    } else {
        stripped
    };

    let with_code = if let Some(re) = INLINE_CODE_RE
        .get_or_init(|| Regex::new(r"(?is)<code\b[^>]*>(.*?)</code>").ok())
        .as_ref()
    {
        re.replace_all(&with_pre_placeholders, |caps: &regex::Captures<'_>| {
            let inner = replace_with_re(&TAG_RE, r"(?is)<[^>]+>", &caps[1], "");
            format!("`{}`", inner.replace('\n', " ").trim())
        })
        .into_owned()
    } else {
        with_pre_placeholders
    };

    let convert_link = |input: &str, slot: &OnceLock<Option<Regex>>, pattern: &str| -> String {
        if let Some(re) = slot.get_or_init(|| Regex::new(pattern).ok()).as_ref() {
            re.replace_all(input, |caps: &regex::Captures<'_>| {
                let href = caps[1].trim();
                let label_raw = replace_with_re(&TAG_RE, r"(?is)<[^>]+>", &caps[2], "");
                let label = label_raw.trim();
                if href.is_empty() {
                    label.to_string()
                } else if label.is_empty() {
                    href.to_string()
                } else {
                    format!("[{label}]({href})")
                }
            })
            .into_owned()
        } else {
            input.to_string()
        }
    };
    let with_links_dq = convert_link(
        &with_code,
        &LINK_DQ_RE,
        r#"(?is)<a\b[^>]*\bhref\s*=\s*"([^"]*)"[^>]*>(.*?)</a>"#,
    );
    let with_links = convert_link(
        &with_links_dq,
        &LINK_SQ_RE,
        r#"(?is)<a\b[^>]*\bhref\s*=\s*'([^']*)'[^>]*>(.*?)</a>"#,
    );

    let with_headings = if let Some(re) = HEADING_RE
        .get_or_init(|| Regex::new(r"(?is)<h([1-6])\b[^>]*>(.*?)</h[1-6]>").ok())
        .as_ref()
    {
        re.replace_all(&with_links, |caps: &regex::Captures<'_>| {
            let level = caps[1].parse::<usize>().unwrap_or(1).clamp(1, 6);
            let inner = replace_with_re(&TAG_RE, r"(?is)<[^>]+>", &caps[2], "");
            format!("\n\n{} {}\n\n", "#".repeat(level), inner.trim())
        })
        .into_owned()
    } else {
        with_links
    };

    let s = replace_with_re(&LI_OPEN_RE, r"(?is)<li\b[^>]*>", &with_headings, "\n- ");
    let s = replace_with_re(&LI_CLOSE_RE, r"(?is)</li>", &s, "\n");
    let s = replace_with_re(&BR_RE, r"(?is)<br\s*/?>", &s, "\n");
    let s = replace_with_re(&HR_RE, r"(?is)<hr\s*/?>", &s, "\n\n---\n\n");
    let s = replace_with_re(
        &BLOCKQUOTE_OPEN_RE,
        r"(?is)<blockquote\b[^>]*>",
        &s,
        "\n\n> ",
    );
    let s = replace_with_re(&TR_RE, r"(?is)</?tr\b[^>]*>", &s, "\n");
    let s = replace_with_re(
        &BLOCK_RE,
        r"(?is)</?(p|div|section|article|header|footer|main|nav|ul|ol|table|blockquote)\b[^>]*>",
        &s,
        "\n\n",
    );
    let no_tags = replace_with_re(&TAG_RE, r"(?is)<[^>]+>", &s, "");
    let decoded = decode_html_entities_single_pass(&no_tags);

    let normalized_lines: Vec<String> = decoded
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .lines()
        .map(|line| {
            let collapsed: String = line
                .split([' ', '\t'])
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            collapsed
        })
        .collect();
    let joined = normalized_lines.join("\n");
    let mut result = replace_with_re(&MANY_NL_RE, r"\n{3,}", &joined, "\n\n")
        .trim()
        .to_string();

    for (idx, code) in pre_blocks.iter().enumerate() {
        let token = format!("{marker}{idx}END");
        let fenced = format!("```\n{code}\n```");
        result = result.replace(&token, &fenced);
    }

    result
}

/// Extracts `.docx`, `.odt`, or `.xlsx` into clean Markdown for models, CLI, and GUI previews.
pub fn read_office_as_markdown(path: &Path) -> Result<String, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "docx" => docx_bytes_to_markdown(&bytes),
        "odt" => {
            let kind = odf::kind(&bytes).ok_or_else(|| {
                "not a recognized OpenDocument text/presentation file".to_string()
            })?;
            let docx_bytes = odf::convert(&bytes, kind, &Limits::default())
                .map_err(|e| format!("ODT conversion refused: {e:?}"))?;
            docx_bytes_to_markdown(&docx_bytes)
        }
        "xlsx" => xlsx_bytes_to_markdown(&bytes),
        other => Err(format!(
            "unsupported office extension '.{other}' (expected .docx, .odt, or .xlsx)"
        )),
    }
}

/// Converts `.docx` bytes to Markdown using `azoffice::docx_read::read`.
pub fn docx_bytes_to_markdown(bytes: &[u8]) -> Result<String, String> {
    let read = docx_read::read(bytes, &Limits::default())
        .map_err(|e| format!("DOCX read refused: {e:?}"))?;
    let mut out = String::new();
    if !read.document.title.trim().is_empty() {
        out.push_str("# ");
        out.push_str(read.document.title.trim());
        out.push_str("\n\n");
    }
    for block in &read.document.blocks {
        match &block.kind {
            Kind::Heading(level) => {
                let n = usize::from((*level).clamp(1, 6));
                out.push_str(&"#".repeat(n));
                out.push(' ');
                out.push_str(&block.text());
                out.push_str("\n\n");
            }
            Kind::Bullet(indent) => {
                out.push_str(&"  ".repeat(usize::from(*indent)));
                out.push_str("- ");
                out.push_str(&block.text());
                out.push('\n');
            }
            Kind::Numbered(indent) => {
                out.push_str(&"  ".repeat(usize::from(*indent)));
                out.push_str("1. ");
                out.push_str(&block.text());
                out.push('\n');
            }
            Kind::Check { indent, checked } => {
                out.push_str(&"  ".repeat(usize::from(*indent)));
                out.push_str(if *checked { "- [x] " } else { "- [ ] " });
                out.push_str(&block.text());
                out.push('\n');
            }
            Kind::Code => {
                out.push_str("```\n");
                out.push_str(&block.text());
                out.push_str("\n```\n\n");
            }
            Kind::Rule => out.push_str("---\n\n"),
            Kind::PageBreak => out.push_str("\n---\n\n"),
            Kind::Image { alt, .. } => {
                out.push_str(&format!("![{}]()\n\n", alt.trim()));
            }
            Kind::Linked { src, alt } => {
                out.push_str(&format!("![{}]({})\n\n", alt.trim(), src.trim()));
            }
            Kind::Table(table) => {
                for (r_idx, row) in table.rows.iter().enumerate() {
                    out.push('|');
                    for cell in row {
                        out.push(' ');
                        out.push_str(&cell.replace('\n', " "));
                        out.push_str(" |");
                    }
                    out.push('\n');
                    if r_idx == 0 {
                        out.push('|');
                        for _ in row {
                            out.push_str(" --- |");
                        }
                        out.push('\n');
                    }
                }
                out.push('\n');
            }
            Kind::Paragraph => {
                let text = block.text();
                if !text.trim().is_empty() {
                    out.push_str(&text);
                    out.push_str("\n\n");
                }
            }
        }
    }
    if read.blocks_cut > 0 {
        out.push_str(&format!(
            "\n*(truncated: {} additional block(s) omitted)*\n",
            read.blocks_cut
        ));
    }
    Ok(out.trim_end().to_string())
}

/// Converts `.xlsx` bytes to Markdown tables (first 200 rows × 24 cols per sheet) via `azoffice::xlsx_peek`.
pub fn xlsx_bytes_to_markdown(bytes: &[u8]) -> Result<String, String> {
    let first = Peek::open(bytes, None).map_err(|e| format!("XLSX peek refused: {e:?}"))?;
    let sheet_count = first.info.sheets.len();
    let mut out = String::new();
    for idx in 0..sheet_count.min(16) {
        let peek =
            Peek::open(bytes, Some(idx)).map_err(|e| format!("XLSX sheet {idx} refused: {e:?}"))?;
        let name = peek
            .info
            .sheets
            .get(idx)
            .map(|s| s.name.as_str())
            .unwrap_or("Sheet");
        out.push_str(&format!("## Sheet: {name}\n\n"));
        let max_row = peek.extent.0.min(200);
        let max_col = peek.extent.1.min(24);
        if max_row == 0 || max_col == 0 {
            out.push_str("*(empty sheet)*\n\n");
            continue;
        }
        let window = peek.window((0, max_row), (0, max_col));
        let mut grid: BTreeMap<u32, BTreeMap<u32, String>> = BTreeMap::new();
        for cell in window.cells {
            let text = match cell.value {
                PeekValue::Empty => String::new(),
                PeekValue::Number(n) => {
                    if n.fract() == 0.0 && n.abs() < 1e15 {
                        format!("{n:.0}")
                    } else {
                        n.to_string()
                    }
                }
                PeekValue::Text(t) => t.replace('\n', " "),
                PeekValue::Boolean(b) => b.to_string(),
                PeekValue::Error(e) => e,
            };
            if !text.is_empty() {
                grid.entry(cell.row).or_default().insert(cell.column, text);
            }
        }
        let mut wrote_header = false;
        for row_cells in grid.values() {
            out.push('|');
            for c in 0..max_col {
                out.push(' ');
                out.push_str(row_cells.get(&c).map(String::as_str).unwrap_or(""));
                out.push_str(" |");
            }
            out.push('\n');
            if !wrote_header {
                out.push('|');
                for _ in 0..max_col {
                    out.push_str(" --- |");
                }
                out.push('\n');
                wrote_header = true;
            }
        }
        if peek.truncated || peek.extent.0 > 200 || peek.extent.1 > 24 {
            out.push_str("\n*(preview truncated to first 200 rows × 24 columns)*\n");
        }
        out.push('\n');
    }
    Ok(out.trim_end().to_string())
}

/// Converts simple Markdown into a real `.docx` file via `azoffice::docx::write`.
pub fn write_markdown_to_docx(markdown: &str, out_path: &Path) -> Result<usize, String> {
    let mut blocks = Vec::new();
    let mut in_code = false;
    let mut code_buf = Vec::new();
    for raw in markdown.lines() {
        let trimmed = raw.trim_start();
        if trimmed.starts_with("```") {
            if in_code {
                blocks.push(Block::new(
                    Kind::Code,
                    vec![Run::plain(&code_buf.join("\n"))],
                ));
                code_buf.clear();
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            code_buf.push(raw);
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            blocks.push(Block::new(Kind::Heading(1), vec![Run::plain(rest)]));
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            blocks.push(Block::new(Kind::Heading(2), vec![Run::plain(rest)]));
        } else if let Some(rest) = trimmed.strip_prefix("### ") {
            blocks.push(Block::new(Kind::Heading(3), vec![Run::plain(rest)]));
        } else if let Some(rest) = trimmed
            .strip_prefix("- [x] ")
            .or_else(|| trimmed.strip_prefix("- [X] "))
        {
            blocks.push(Block::new(
                Kind::Check {
                    indent: 0,
                    checked: true,
                },
                vec![Run::plain(rest)],
            ));
        } else if let Some(rest) = trimmed.strip_prefix("- [ ] ") {
            blocks.push(Block::new(
                Kind::Check {
                    indent: 0,
                    checked: false,
                },
                vec![Run::plain(rest)],
            ));
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            blocks.push(Block::new(Kind::Bullet(0), vec![Run::plain(rest)]));
        } else if trimmed == "---" {
            blocks.push(Block::new(Kind::Rule, Vec::new()));
        } else {
            blocks.push(Block::paragraph(trimmed));
        }
    }
    if in_code && !code_buf.is_empty() {
        blocks.push(Block::new(
            Kind::Code,
            vec![Run::plain(&code_buf.join("\n"))],
        ));
    }
    let doc = Document {
        title: String::new(),
        blocks,
        images: Vec::new(),
        modified_unix: 0,
    };
    let bytes = docx::write(&doc)?;
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    std::fs::write(out_path, &bytes)
        .map_err(|e| format!("failed to write {}: {e}", out_path.display()))?;
    Ok(bytes.len())
}

/// Optional HTML -> PDF renderer registered by builds that link the GUI/PDF engine.
pub type HtmlToPdfFn = fn(&str) -> Result<Vec<u8>, String>;

static HTML_TO_PDF_FN: OnceLock<HtmlToPdfFn> = OnceLock::new();

/// Registers the process-wide HTML -> PDF backend (first registration wins).
pub fn register_html_to_pdf_fn(f: HtmlToPdfFn) {
    let _ = HTML_TO_PDF_FN.set(f);
}

/// Renders HTML to PDF bytes using the registered GUI/PDF backend.
pub fn html_to_pdf_bytes(html: &str) -> Result<Vec<u8>, String> {
    match HTML_TO_PDF_FN.get() {
        Some(render) => render(html),
        None => Err(
            "HTML -> PDF export requires the GUI/PDF build (install the standard kraut binary)"
                .to_string(),
        ),
    }
}

/// Renders HTML to PDF bytes and writes them to `out_path`, returning the byte count written.
pub fn write_html_to_pdf(html: &str, out_path: &Path) -> Result<usize, String> {
    let bytes = html_to_pdf_bytes(html)?;
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    std::fs::write(out_path, &bytes)
        .map_err(|e| format!("failed to write {}: {e}", out_path.display()))?;
    Ok(bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_docx_roundtrip_via_azoffice() {
        let md = "# Quarterly Plan\n\nSummary paragraph.\n\n- Ship v0.1.5\n- [x] Reuse azoffice\n";
        let dir = std::env::temp_dir().join(format!("kraut-docx-test-{}", uuid::Uuid::new_v4()));
        let docx_path = dir.join("plan.docx");
        let size = write_markdown_to_docx(md, &docx_path).expect("write docx");
        assert!(size > 100);
        let back = read_office_as_markdown(&docx_path).expect("read docx");
        assert!(back.contains("# Quarterly Plan"));
        assert!(back.contains("Summary paragraph."));
        assert!(back.contains("- Ship v0.1.5"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn html_to_markdown_converts_structure_and_strips_scripts() {
        assert!(is_html_path(Path::new("report.html")));
        assert!(is_html_path(Path::new("INDEX.HTM")));
        assert!(!is_html_path(Path::new("notes.md")));
        assert!(!is_office_path(Path::new("report.html")));

        let html = r#"
            <html>
              <head><title>Ignored</title><style>body{display:none}</style></head>
              <body>
                <script>alert('x')</script>
                <h1>Main &amp; Title</h1>
                <p>Use <code>Vec&lt;T&gt;</code> and visit <a href="https://example.com">Docs</a>.<br/>Next line.</p>
                <ul><li>Alpha</li><li>Beta &#x27;2&#x27;</li></ul>
                <pre><code>fn main() {
    println!("hi &lt;world&gt;");
}</code></pre>
              </body>
            </html>
        "#;
        let md = html_to_markdown(html);
        assert!(!md.contains("alert("));
        assert!(!md.contains("display:none"));
        assert!(md.contains("# Main & Title"));
        assert!(md.contains("`Vec<T>`"));
        assert!(md.contains("[Docs](https://example.com)"));
        assert!(md.contains("- Alpha"));
        assert!(md.contains("- Beta '2'"));
        assert!(md.contains("```\nfn main() {\n    println!(\"hi <world>\");\n}\n```"));
    }
}
