//! A Word document's layout for the preview: title, headings, paragraphs with
//! bold / italic / underline, bulleted and numbered lists, tables and rules,
//! read from the package's XML. WHY: the preview used to be Windows' cached
//! thumbnail when it had one (not for a file just downloaded) and otherwise one
//! run of plain text with every paragraph crowded together, so the same file
//! looked different on first and later opens and never read like a document.
//! Nothing is fetched or run: no relationships followed, no embedded objects.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;

/// Paragraphs and table cells read at most, so a huge document stays quick.
const MAX_BLOCKS: usize = 600;
const MAX_CHARS: usize = 60_000;
const MAX_XML: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strike: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub link: bool,
    /// Font size in half points, when the run sets one.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub size: u16,
}

fn is_zero(n: &u16) -> bool {
    *n == 0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Body,
    Title,
    Subtitle,
    /// Heading 1 to 6.
    Heading(u8),
    Quote,
    Code,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

/// A table row: its cells, each its paragraphs' runs.
pub type Row = Vec<Vec<Vec<Span>>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Block {
    Para {
        kind: Kind,
        spans: Vec<Span>,
        #[serde(default)]
        align: Align,
        /// List level (0 = top) and the marker shown ("•", "1.", "a)").
        #[serde(default, skip_serializing_if = "Option::is_none")]
        list: Option<(u8, String)>,
        /// A line drawn under the paragraph (its bottom border).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        rule_below: bool,
    },
    /// Rows of cells; each cell its paragraphs' text runs, one entry per paragraph.
    Table { rows: Vec<Row>, header: bool },
    /// A horizontal line, or a page break.
    Rule,
}

impl Block {
    #[cfg(test)]
    pub fn plain(&self) -> String {
        match self {
            Block::Para { spans, list, .. } => {
                let text: String = spans.iter().map(|s| s.text.as_str()).collect();
                match list {
                    Some((_, marker)) => format!("{marker} {text}"),
                    None => text,
                }
            }
            Block::Table { rows, .. } => rows
                .iter()
                .map(|r| {
                    r.iter()
                        .map(|c| c.iter().map(|p| p.iter().map(|s| s.text.as_str()).collect::<String>()).collect::<Vec<_>>().join(" "))
                        .collect::<Vec<_>>()
                        .join("\t")
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Block::Rule => String::new(),
        }
    }
}

fn entry(archive: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, name: &str) -> Option<Vec<u8>> {
    let entry = archive.by_name(name).ok()?;
    if entry.size() > MAX_XML {
        return None;
    }
    let mut xml = Vec::new();
    entry.take(MAX_XML).read_to_end(&mut xml).ok()?;
    Some(xml)
}

fn attr(e: &quick_xml::events::BytesStart, name: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name)
        .and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()))
}

/// A run property that is on unless its val says off.
fn on(e: &quick_xml::events::BytesStart) -> bool {
    !matches!(attr(e, b"val").as_deref(), Some("0" | "false" | "off" | "none"))
}

#[derive(Clone, Default)]
struct StyleInfo {
    kind: Option<Kind>,
    bold: bool,
    italic: bool,
    based_on: Option<String>,
    list: Option<(String, u8)>,
}

/// Paragraph styles: their kind (from the style's name or outline level, so a
/// translated "Überschrift 1" is a heading too) and run look.
fn styles(xml: &[u8]) -> HashMap<String, StyleInfo> {
    use quick_xml::{Reader, events::Event};
    let mut out = HashMap::new();
    let mut reader = Reader::from_reader(xml);
    let mut id: Option<String> = None;
    let mut info = StyleInfo::default();
    let mut in_rpr = false;
    let mut num_id = None;
    let mut ilvl = 0u8;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let name = e.local_name();
                match name.as_ref() {
                    b"style" => {
                        id = (attr(&e, b"type").as_deref() == Some("paragraph")).then(|| attr(&e, b"styleId")).flatten();
                        info = StyleInfo::default();
                        num_id = None;
                        ilvl = 0;
                    }
                    b"name" if id.is_some() => {
                        let n = attr(&e, b"val").unwrap_or_default().to_ascii_lowercase();
                        info.kind = kind_from_name(&n).or(info.kind);
                    }
                    b"basedOn" if id.is_some() => info.based_on = attr(&e, b"val"),
                    b"outlineLvl" if id.is_some() && info.kind.is_none() => {
                        if let Some(l) = attr(&e, b"val").and_then(|v| v.parse::<u8>().ok()).filter(|l| *l < 6) {
                            info.kind = Some(Kind::Heading(l + 1));
                        }
                    }
                    b"rPr" => in_rpr = true,
                    b"b" if in_rpr && id.is_some() => info.bold = on(&e),
                    b"i" if in_rpr && id.is_some() => info.italic = on(&e),
                    b"numId" if id.is_some() => num_id = attr(&e, b"val"),
                    b"ilvl" if id.is_some() => ilvl = attr(&e, b"val").and_then(|v| v.parse().ok()).unwrap_or(0),
                    _ => {}
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"rPr" => in_rpr = false,
                b"style" => {
                    if let Some(id) = id.take() {
                        let mut done = std::mem::take(&mut info);
                        done.list = num_id.take().filter(|n| n != "0").map(|n| (n, ilvl));
                        out.insert(id, done);
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

fn kind_from_name(n: &str) -> Option<Kind> {
    let n = n.trim();
    if n == "title" {
        return Some(Kind::Title);
    }
    if n == "subtitle" {
        return Some(Kind::Subtitle);
    }
    if n.contains("quote") {
        return Some(Kind::Quote);
    }
    if n.contains("code") || n == "html preformatted" || n == "plain text" {
        return Some(Kind::Code);
    }
    let level = n.strip_prefix("heading").map(str::trim)?;
    level.parse::<u8>().ok().filter(|l| (1..=9).contains(l)).map(|l| Kind::Heading(l.min(6)))
}

/// Each list's format per level: (numFmt, lvlText, start).
type Numbering = HashMap<String, HashMap<u8, (String, String, u32)>>;

fn numbering(xml: &[u8]) -> Numbering {
    use quick_xml::{Reader, events::Event};
    let mut abstracts: HashMap<String, HashMap<u8, (String, String, u32)>> = HashMap::new();
    let mut nums: HashMap<String, String> = HashMap::new();
    let mut reader = Reader::from_reader(xml);
    let mut abs: Option<String> = None;
    let mut lvl: Option<u8> = None;
    let mut num: Option<String> = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                b"abstractNum" => abs = attr(&e, b"abstractNumId"),
                b"lvl" => lvl = attr(&e, b"ilvl").and_then(|v| v.parse().ok()),
                b"numFmt" | b"lvlText" | b"start" => {
                    if let (Some(a), Some(l)) = (&abs, lvl) {
                        let slot = abstracts.entry(a.clone()).or_default().entry(l).or_insert(("decimal".into(), "%1.".into(), 1));
                        let v = attr(&e, b"val").unwrap_or_default();
                        match e.local_name().as_ref() {
                            b"numFmt" => slot.0 = v,
                            b"lvlText" => slot.1 = v,
                            _ => slot.2 = v.parse().unwrap_or(1),
                        }
                    }
                }
                b"num" => num = attr(&e, b"numId"),
                b"abstractNumId" => {
                    if let (Some(n), Some(a)) = (&num, attr(&e, b"val")) {
                        nums.insert(n.clone(), a);
                    }
                }
                _ => {}
            },
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"abstractNum" => abs = None,
                b"lvl" => lvl = None,
                b"num" => num = None,
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    nums.into_iter().filter_map(|(n, a)| abstracts.get(&a).map(|l| (n, l.clone()))).collect()
}

/// A short paragraph set all in bold, or in large type, with no style saying
/// so: many documents make their headings that way ("Summary" in bold). Its
/// level follows its size.
fn looks_like_heading(spans: &[Span]) -> Option<Kind> {
    let text: String = spans.iter().map(|s| s.text.as_str()).collect();
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 90 || text.contains('\n') || text.ends_with(['.', ',', ';', ':']) && !text.ends_with("...") {
        return None;
    }
    let shown: Vec<&Span> = spans.iter().filter(|s| !s.text.trim().is_empty()).collect();
    let bold = shown.iter().all(|s| s.bold);
    let size = shown.iter().map(|s| s.size).max().unwrap_or(0);
    match (bold, size) {
        (_, 40..) => Some(Kind::Heading(1)),
        (true, 30..) => Some(Kind::Heading(1)),
        (_, 32..) => Some(Kind::Heading(2)),
        (true, 26..) => Some(Kind::Heading(2)),
        (true, _) => Some(Kind::Heading(3)),
        _ => None,
    }
}

fn roman(mut n: u32) -> String {
    let table = [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")];
    let mut out = String::new();
    for (v, s) in table {
        while n >= v {
            out.push_str(s);
            n -= v;
        }
    }
    out
}

fn letter(n: u32) -> String {
    let n = n.max(1) - 1;
    let c = (b'a' + (n % 26) as u8) as char;
    c.to_string().repeat(n as usize / 26 + 1)
}

fn format_number(fmt: &str, n: u32) -> String {
    match fmt {
        "lowerLetter" => letter(n),
        "upperLetter" => letter(n).to_uppercase(),
        "lowerRoman" => roman(n),
        "upperRoman" => roman(n).to_uppercase(),
        _ => n.to_string(),
    }
}

/// The marker for an item at `level` of list `num`, counting as it goes.
fn marker(numbering: &Numbering, counters: &mut HashMap<String, [u32; 9]>, num: &str, level: u8) -> String {
    let level = level.min(8);
    let levels = numbering.get(num);
    let (fmt, text, start) = levels.and_then(|l| l.get(&level)).cloned().unwrap_or(("bullet".into(), "•".into(), 1));
    if fmt == "bullet" || fmt == "none" {
        return match level % 3 {
            0 => "•",
            1 => "◦",
            _ => "▪",
        }
        .into();
    }
    let counts = counters.entry(num.to_string()).or_insert([0; 9]);
    let l = level as usize;
    counts[l] = if counts[l] == 0 { start } else { counts[l] + 1 };
    for deeper in counts.iter_mut().skip(l + 1) {
        *deeper = 0;
    }
    // lvlText such as "%1." or "%1.%2)" names each level's number.
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' && let Some(d) = chars.peek().and_then(|d| d.to_digit(10)) {
            chars.next();
            let at = (d as usize).saturating_sub(1).min(8);
            let f = levels.and_then(|l| l.get(&(at as u8))).map(|x| x.0.as_str()).unwrap_or("decimal");
            let value = if counts[at] == 0 { 1 } else { counts[at] };
            out.push_str(&format_number(f, value));
        } else {
            out.push(c);
        }
    }
    if out.trim().is_empty() { format!("{}.", counts[l]) } else { out }
}

#[derive(Default)]
struct Para {
    style: Option<String>,
    spans: Vec<Span>,
    align: Align,
    num: Option<String>,
    ilvl: u8,
    rule_below: bool,
    page_break: bool,
}

/// Reads a .docx into blocks. `cancelled` is checked as it goes.
pub fn read(bytes: &[u8], cancelled: &dyn Fn() -> bool) -> Result<Vec<Block>, String> {
    use quick_xml::{Reader, events::Event};
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let document = entry(&mut archive, "word/document.xml").ok_or("Missing DOCX body")?;
    let styles = entry(&mut archive, "word/styles.xml").map(|x| styles(&x)).unwrap_or_default();
    let numbering = entry(&mut archive, "word/numbering.xml").map(|x| numbering(&x)).unwrap_or_default();
    let style = |id: &str| -> StyleInfo {
        // Follow basedOn a few steps for the kind and list.
        let mut found = styles.get(id).cloned().unwrap_or_default();
        let mut next = found.based_on.clone();
        for _ in 0..4 {
            let Some(parent) = next.as_ref().and_then(|b| styles.get(b)) else { break };
            found.kind = found.kind.or(parent.kind);
            found.list = found.list.clone().or(parent.list.clone());
            next = parent.based_on.clone();
        }
        found
    };

    let mut blocks: Vec<Block> = Vec::new();
    let mut chars = 0usize;
    let mut counters: HashMap<String, [u32; 9]> = HashMap::new();
    let mut reader = Reader::from_reader(document.as_slice());
    let mut para: Option<Para> = None;
    let mut run = Span::default();
    let mut in_rpr = false;
    let mut in_ppr = false;
    let mut in_text = false;
    let mut in_pbdr = false;
    let mut link_depth = 0u32;
    // Tables: a stack, so a table in a cell is read as that cell's text.
    let mut tables: Vec<(Vec<Row>, bool)> = Vec::new();
    let mut header_row = false;
    let mut skip_depth = 0u32;
    let full = |blocks: &Vec<Block>, chars: usize| blocks.len() >= MAX_BLOCKS || chars >= MAX_CHARS;
    loop {
        if cancelled() {
            return Err("Cancelled".into());
        }
        let event = reader.read_event();
        match event {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let empty = matches!(event, Ok(Event::Empty(_)));
                let name = e.local_name();
                if skip_depth > 0 {
                    if !empty {
                        skip_depth += 1;
                    }
                    continue;
                }
                match name.as_ref() {
                    // Deleted text, field instructions and drawings' own text boxes are not shown.
                    b"del" | b"instrText" | b"delText" | b"fallback" | b"Fallback" if !empty => skip_depth = 1,
                    b"tbl" if !empty => tables.push((Vec::new(), false)),
                    b"tr" if !empty => {
                        header_row = false;
                        if let Some((rows, _)) = tables.last_mut() {
                            rows.push(Vec::new());
                        }
                    }
                    b"tblHeader" => header_row = on(e),
                    b"tc" if !empty => {
                        if let Some(row) = tables.last_mut().and_then(|(rows, _)| rows.last_mut()) {
                            row.push(Vec::new());
                        }
                    }
                    b"p" if !empty => para = Some(Para::default()),
                    b"pPr" if !empty => in_ppr = true,
                    b"pStyle" if in_ppr => {
                        if let Some(p) = para.as_mut() {
                            p.style = attr(e, b"val");
                        }
                    }
                    b"jc" if in_ppr => {
                        if let Some(p) = para.as_mut() {
                            p.align = match attr(e, b"val").as_deref() {
                                Some("center") => Align::Center,
                                Some("right" | "end") => Align::End,
                                _ => Align::Start,
                            };
                        }
                    }
                    b"numId" if in_ppr => {
                        if let Some(p) = para.as_mut() {
                            p.num = attr(e, b"val");
                        }
                    }
                    b"ilvl" if in_ppr => {
                        if let Some(p) = para.as_mut() {
                            p.ilvl = attr(e, b"val").and_then(|v| v.parse().ok()).unwrap_or(0);
                        }
                    }
                    b"pBdr" if !empty => in_pbdr = true,
                    b"bottom" if in_pbdr && !in_rpr => {
                        if let Some(p) = para.as_mut() {
                            p.rule_below = on(e);
                        }
                    }
                    b"hyperlink" if !empty => link_depth += 1,
                    b"r" if !empty => run = Span { link: link_depth > 0, ..Default::default() },
                    b"rPr" if !empty => in_rpr = true,
                    b"b" if in_rpr && !in_ppr => run.bold = on(e),
                    b"i" if in_rpr && !in_ppr => run.italic = on(e),
                    b"u" if in_rpr && !in_ppr => run.underline = on(e),
                    b"strike" if in_rpr && !in_ppr => run.strike = on(e),
                    b"sz" if in_rpr && !in_ppr => run.size = attr(e, b"val").and_then(|v| v.parse().ok()).unwrap_or(0),
                    b"t" if !empty => in_text = true,
                    b"tab" if !in_ppr => run.text.push('\t'),
                    b"br" | b"cr" => {
                        if attr(e, b"type").as_deref() == Some("page") {
                            if let Some(p) = para.as_mut() {
                                p.page_break = true;
                            }
                        } else {
                            run.text.push('\n');
                        }
                    }
                    b"noBreakHyphen" => run.text.push('-'),
                    _ => {}
                }
            }
            Ok(Event::End(ref e)) => {
                if skip_depth > 0 {
                    skip_depth -= 1;
                    continue;
                }
                match e.local_name().as_ref() {
                    b"t" => in_text = false,
                    b"rPr" => in_rpr = false,
                    b"pPr" => in_ppr = false,
                    b"pBdr" => in_pbdr = false,
                    b"hyperlink" => link_depth = link_depth.saturating_sub(1),
                    b"r" => {
                        if let Some(p) = para.as_mut()
                            && !run.text.is_empty()
                        {
                            let span = std::mem::take(&mut run);
                            // Runs with the same look are one span.
                            match p.spans.last_mut() {
                                Some(last)
                                    if (last.bold, last.italic, last.underline, last.strike, last.link, last.size)
                                        == (span.bold, span.italic, span.underline, span.strike, span.link, span.size) =>
                                {
                                    last.text.push_str(&span.text)
                                }
                                _ => p.spans.push(span),
                            }
                        }
                    }
                    b"p" => {
                        let Some(p) = para.take() else { continue };
                        let info = p.style.as_deref().map(style).unwrap_or_default();
                        let mut spans = p.spans;
                        if info.bold || info.italic {
                            for s in &mut spans {
                                s.bold |= info.bold;
                                s.italic |= info.italic;
                            }
                        }
                        let text_len: usize = spans.iter().map(|s| s.text.chars().count()).sum();
                        chars += text_len;
                        if let Some((rows, _)) = tables.last_mut() {
                            if let Some(cell) = rows.last_mut().and_then(|r| r.last_mut()) {
                                cell.push(spans);
                            }
                            continue;
                        }
                        if full(&blocks, chars) {
                            break;
                        }
                        let list = p
                            .num
                            .clone()
                            .map(|n| (n, p.ilvl))
                            .or(info.list.clone())
                            .filter(|(n, _)| n != "0")
                            .map(|(n, l)| (l, marker(&numbering, &mut counters, &n, l)));
                        let kind = info.kind.unwrap_or_else(|| looks_like_heading(&spans).unwrap_or_default());
                        let blank = spans.iter().all(|s| s.text.trim().is_empty());
                        if blank && list.is_none() {
                            if p.rule_below {
                                blocks.push(Block::Rule);
                            } else if !matches!(blocks.last(), None | Some(Block::Rule))
                                && !matches!(blocks.last(), Some(Block::Para { spans, .. }) if spans.is_empty())
                            {
                                // One empty paragraph is kept as space between blocks; runs of them are one.
                                blocks.push(Block::Para { kind: Kind::Body, spans: vec![], align: Align::Start, list: None, rule_below: false });
                            }
                        } else {
                            blocks.push(Block::Para { kind, spans, align: p.align, list, rule_below: p.rule_below });
                        }
                        if p.page_break {
                            blocks.push(Block::Rule);
                        }
                    }
                    b"tr" => {
                        if header_row && let Some((rows, header)) = tables.last_mut() && rows.len() == 1 {
                            *header = true;
                        }
                    }
                    b"tbl" => {
                        if let Some((rows, header)) = tables.pop() {
                            let rows: Vec<_> = rows.into_iter().filter(|r| !r.is_empty()).collect();
                            if let Some((outer, _)) = tables.last_mut() {
                                // A table in a cell: its text goes into that cell.
                                if let Some(cell) = outer.last_mut().and_then(|r| r.last_mut()) {
                                    for row in rows {
                                        cell.push(row.into_iter().flatten().flatten().collect());
                                    }
                                }
                            } else if !rows.is_empty() {
                                // A one-row-one-cell table is a boxed paragraph: kept as a table.
                                blocks.push(Block::Table { rows, header });
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(ref t)) if in_text && skip_depth == 0 => {
                if let Ok(v) = t.decode() {
                    run.text.push_str(&quick_xml::escape::unescape(&v).map(|c| c.into_owned()).unwrap_or_else(|_| v.into_owned()));
                }
            }
            Ok(Event::GeneralRef(ref r)) if in_text && skip_depth == 0 => {
                if let Ok(name) = r.decode() {
                    let reference = format!("&{name};");
                    if let Ok(c) = quick_xml::escape::unescape(&reference) {
                        run.text.push_str(&c);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(e.to_string()),
            _ => {}
        }
        if full(&blocks, chars) {
            break;
        }
    }
    while matches!(blocks.last(), Some(Block::Rule | Block::Para { .. })) {
        match blocks.last() {
            Some(Block::Rule) => {
                blocks.pop();
            }
            Some(Block::Para { spans, list: None, .. }) if spans.is_empty() => {
                blocks.pop();
            }
            _ => break,
        }
    }
    Ok(blocks)
}

/// Escapes what Markdown would read as syntax.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '~' | '#' => {
                out.push('\\');
                out.push(c);
            }
            '\t' => out.push_str("    "),
            '\r' => {}
            _ => out.push(c),
        }
    }
    out
}

/// Runs as inline Markdown: emphasis markers sit inside the spaces around a
/// run, since "** bold**" is not bold; a break inside a paragraph stays one.
fn inline(spans: &[Span], in_table: bool) -> String {
    let mut out = String::new();
    for span in spans {
        let text = escape(&span.text);
        let text = if in_table { text.replace('\n', " ") } else { text.replace('\n', "  \n") };
        let core = text.trim();
        if core.is_empty() {
            out.push_str(&text);
            continue;
        }
        let lead = &text[..text.len() - text.trim_start().len()];
        let trail = &text[text.trim_end().len()..];
        let mut wrapped = core.to_string();
        if span.strike {
            wrapped = format!("~~{wrapped}~~");
        }
        if span.italic {
            wrapped = format!("*{wrapped}*");
        }
        if span.bold {
            wrapped = format!("**{wrapped}**");
        }
        out.push_str(lead);
        out.push_str(&wrapped);
        out.push_str(trail);
    }
    out
}

/// The document as Markdown, shown with the same reader as a .md file.
pub fn markdown(blocks: &[Block]) -> String {
    let titled = blocks.iter().any(|b| matches!(b, Block::Para { kind: Kind::Title, .. }));
    let mut out = String::new();
    let mut last_list = false;
    // The alignment of the `<div align>` left open around the paragraphs
    // so far; Markdown has none of its own, and a centred cover page came
    // out as a left-aligned stack at the top.
    let mut open_align = Align::Start;
    // Empty paragraphs in a row: Word documents space their cover pages
    // and sections with them, and they were dropped.
    let mut blank_run = 0usize;
    let close_div = |out: &mut String, open_align: &mut Align| {
        if *open_align != Align::Start {
            out.push_str("</div>\n\n");
            *open_align = Align::Start;
        }
    };
    for block in blocks {
        if !matches!(block, Block::Para { list: None, .. }) {
            close_div(&mut out, &mut open_align);
            blank_run = 0;
        }
        match block {
            Block::Para { kind, spans, list, rule_below, align } => {
                // A heading is bold already: its runs' own bold would only add markers.
                let text = if matches!(kind, Kind::Title | Kind::Heading(_)) && list.is_none() {
                    let plain: Vec<Span> = spans.iter().map(|s| Span { bold: false, ..s.clone() }).collect();
                    inline(&plain, false)
                } else {
                    inline(spans, false)
                };
                if let Some((level, marker)) = list {
                    // Items of one list stay together; a level is four spaces in.
                    if !last_list && !out.is_empty() && !out.ends_with("\n\n") {
                        out.push('\n');
                    }
                    let indent = "    ".repeat(*level as usize);
                    let numbered = marker.trim_end_matches(['.', ')']).chars().all(|c| c.is_ascii_digit()) && !marker.trim_end_matches(['.', ')']).is_empty();
                    if numbered {
                        out.push_str(&format!("{indent}{}. {text}\n", marker.trim_end_matches(['.', ')'])));
                    } else if marker.chars().all(|c| matches!(c, '•' | '◦' | '▪')) {
                        out.push_str(&format!("{indent}- {text}\n"));
                    } else {
                        out.push_str(&format!("{indent}- {} {text}\n", escape(marker)));
                    }
                    last_list = true;
                    continue;
                }
                if last_list {
                    out.push('\n');
                }
                last_list = false;
                if text.trim().is_empty() {
                    // Kept as space, two lines at most, never at the start.
                    blank_run += 1;
                    if blank_run <= 2 && !out.trim().is_empty() && !out.ends_with("---\n\n") {
                        out.push_str("&nbsp;\n\n");
                    }
                    continue;
                }
                blank_run = 0;
                if *align != open_align {
                    close_div(&mut out, &mut open_align);
                    match align {
                        Align::Center => out.push_str("<div align=\"center\">\n\n"),
                        Align::End => out.push_str("<div align=\"right\">\n\n"),
                        Align::Start => {}
                    }
                    open_align = *align;
                }
                let start = text.trim_start();
                // A paragraph that starts like a list item or a heading is text.
                let start = if start.starts_with(['-', '+', '=']) {
                    format!("\\{start}")
                } else if let Some((n, rest)) = start.split_once(". ").filter(|(n, _)| !n.is_empty() && n.len() < 10 && n.chars().all(|c| c.is_ascii_digit())) {
                    format!("{n}\\. {rest}")
                } else {
                    start.to_string()
                };
                let shift = usize::from(titled);
                match kind {
                    Kind::Title => out.push_str(&format!("# {start}\n")),
                    Kind::Heading(l) => out.push_str(&format!("{} {start}\n", "#".repeat((*l as usize + shift).min(6)))),
                    Kind::Subtitle => out.push_str(&format!("*{}*\n", start.trim())),
                    Kind::Quote => out.push_str(&format!("> {start}\n")),
                    Kind::Code => {
                        let plain: String = spans.iter().map(|s| s.text.as_str()).collect();
                        out.push_str(&format!("```\n{}\n```\n", plain.replace("```", "``\u{200b}`")));
                    }
                    Kind::Body => out.push_str(&format!("{start}\n")),
                }
                if *rule_below {
                    out.push_str("\n---\n");
                }
                out.push('\n');
            }
            Block::Table { rows, .. } => {
                if last_list {
                    out.push('\n');
                }
                last_list = false;
                let width = rows.iter().map(Vec::len).max().unwrap_or(0);
                if width == 0 {
                    continue;
                }
                let cell = |c: &Vec<Vec<Span>>| {
                    c.iter().map(|p| inline(p, true)).filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join(" · ").trim().to_string()
                };
                for (i, row) in rows.iter().enumerate() {
                    let mut cells: Vec<String> = row.iter().map(cell).collect();
                    cells.resize(width, String::new());
                    out.push_str(&format!("| {} |\n", cells.join(" | ")));
                    if i == 0 {
                        out.push_str(&format!("|{}\n", " --- |".repeat(width)));
                    }
                }
                out.push('\n');
            }
            Block::Rule => {
                if last_list {
                    out.push('\n');
                }
                last_list = false;
                out.push_str("---\n\n");
            }
        }
    }
    close_div(&mut out, &mut open_align);
    out.trim_end().to_string() + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn docx(document: &str, styles: &str, numbering: &str) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("word/document.xml", opts).unwrap();
            zip.write_all(document.as_bytes()).unwrap();
            if !styles.is_empty() {
                zip.start_file("word/styles.xml", opts).unwrap();
                zip.write_all(styles.as_bytes()).unwrap();
            }
            if !numbering.is_empty() {
                zip.start_file("word/numbering.xml", opts).unwrap();
                zip.write_all(numbering.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        out.into_inner()
    }

    #[test]
    fn headings_lists_tables_and_run_looks_are_read() {
        let styles = r#"<w:styles xmlns:w="w">
            <w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/></w:style>
            <w:style w:type="paragraph" w:styleId="berschrift1"><w:name w:val="heading 1"/></w:style>
            <w:style w:type="paragraph" w:styleId="Mine"><w:name w:val="Mine"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>
        </w:styles>"#;
        let numbering = r#"<w:numbering xmlns:w="w">
            <w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/></w:lvl></w:abstractNum>
            <w:abstractNum w:abstractNumId="2"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl>
              <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%2)"/></w:lvl></w:abstractNum>
            <w:num w:numId="5"><w:abstractNumId w:val="1"/></w:num>
            <w:num w:numId="6"><w:abstractNumId w:val="2"/></w:num>
        </w:numbering>"#;
        let body = r#"<w:document xmlns:w="w"><w:body>
            <w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>Summary</w:t></w:r></w:p>
            <w:p><w:pPr><w:pStyle w:val="berschrift1"/></w:pPr><w:r><w:t>One</w:t></w:r></w:p>
            <w:p><w:pPr><w:pStyle w:val="Mine"/></w:pPr><w:r><w:t>Two</w:t></w:r></w:p>
            <w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Bold: </w:t></w:r><w:r><w:t>plain &amp; more</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="5"/></w:numPr></w:pPr><w:r><w:t>dot</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="6"/></w:numPr></w:pPr><w:r><w:t>first</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="6"/></w:numPr></w:pPr><w:r><w:t>sub</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="6"/></w:numPr></w:pPr><w:r><w:t>second</w:t></w:r></w:p>
            <w:p><w:pPr><w:pBdr><w:bottom w:val="single"/></w:pBdr></w:pPr></w:p>
            <w:tbl><w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr>
              <w:tr><w:tc><w:p><w:r><w:t>1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>2</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            <w:p><w:del><w:r><w:delText>gone</w:delText></w:r></w:del><w:r><w:t>kept</w:t></w:r></w:p>
        </w:body></w:document>"#;
        let blocks = read(&docx(body, styles, numbering), &|| false).unwrap();
        let kinds: Vec<_> = blocks
            .iter()
            .map(|b| match b {
                Block::Para { kind, list, .. } => format!("{kind:?}{}", list.as_ref().map(|(l, m)| format!(" {l}{m}")).unwrap_or_default()),
                Block::Table { header, rows } => format!("table {} {header}", rows.len()),
                Block::Rule => "rule".into(),
            })
            .collect();
        assert_eq!(
            kinds,
            ["Title", "Heading(1)", "Heading(2)", "Body", "Body 0•", "Body 01.", "Body 1a)", "Body 02.", "rule", "table 2 true", "Body"]
        );
        let Block::Para { spans, .. } = &blocks[3] else { panic!() };
        assert_eq!(spans.len(), 2);
        assert!(spans[0].bold && !spans[1].bold);
        assert_eq!(spans[1].text, "plain & more");
        assert_eq!(blocks[10].plain(), "kept");
    }

    #[test]
    fn markdown_keeps_headings_lists_tables_and_escapes_text() {
        let span = |t: &str, bold: bool| Span { text: t.into(), bold, ..Default::default() };
        let para = |kind, spans, list: Option<(u8, &str)>| Block::Para {
            kind,
            spans,
            align: Align::Start,
            list: list.map(|(l, m)| (l, m.to_string())),
            rule_below: false,
        };
        let blocks = vec![
            para(Kind::Title, vec![span("Summary", false)], None),
            para(Kind::Heading(1), vec![span("1. Hexagon", false)], None),
            para(Kind::Body, vec![span("Architecture: ", true), span("a*b_c", false)], None),
            para(Kind::Body, vec![span("dot", false)], Some((0, "•"))),
            para(Kind::Body, vec![span("sub", false)], Some((1, "1."))),
            Block::Table { rows: vec![vec![vec![vec![span("A|B", false)]], vec![vec![span("C", false)]]]], header: true },
            Block::Rule,
        ];
        let md = markdown(&blocks);
        assert_eq!(
            md,
            "# Summary\n\n## 1\\. Hexagon\n\n**Architecture:** a\\*b\\_c\n\n- dot\n    1. sub\n\n| A\\|B | C |\n| --- | --- |\n\n---\n"
        );
    }

    #[test]
    fn a_document_without_styles_or_numbering_still_reads() {
        let body = r#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:t>only</w:t></w:r></w:p><w:p/><w:p/><w:p><w:r><w:t>two</w:t></w:r></w:p><w:p/></w:body></w:document>"#;
        let blocks = read(&docx(body, "", ""), &|| false).unwrap();
        assert_eq!(blocks.len(), 2, "{blocks:?}");
        assert_eq!(blocks[0].plain(), "only");
        assert_eq!(blocks[1].plain(), "two");
    }
}

#[cfg(test)]
mod real_files {
    /// `SEEK_DOCX_DIR=<folder> cargo test docx_layout::real_files -- --ignored --nocapture`: every .docx there as Markdown.
    #[test]
    #[ignore = "reads .docx files from a folder named in SEEK_DOCX_DIR"]
    fn real_documents_convert() {
        let dir = std::env::var("SEEK_DOCX_DIR").unwrap();
        let out = std::env::var("SEEK_DOCX_OUT").ok();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx")) {
                let bytes = std::fs::read(&path).unwrap();
                let started = std::time::Instant::now();
                match super::read(&bytes, &|| false) {
                    Ok(blocks) => {
                        let md = super::markdown(&blocks);
                        println!("{} {} blocks {} chars {:?}", path.display(), blocks.len(), md.len(), started.elapsed());
                        if let Some(out) = &out {
                            std::fs::write(std::path::Path::new(out).join(format!("{}.md", path.file_stem().unwrap().to_string_lossy())), md).unwrap();
                        }
                    }
                    Err(e) => println!("{} ERROR {e}", path.display()),
                }
            }
        }
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    fn para(text: &str, align: Align) -> Block {
        Block::Para {
            kind: Kind::Body,
            spans: vec![Span { text: text.into(), ..Default::default() }],
            align,
            list: None,
            rule_below: false,
        }
    }
    #[test]
    fn centred_paragraphs_and_blank_lines_survive() {
        let blocks = [
            para("FLOW CRM", Align::Center),
            para("A PROJECT REPORT", Align::Center),
            para("", Align::Center),
            para("", Align::Center),
            para("", Align::Center),
            para("Submitted by", Align::Center),
            para("Body text", Align::Start),
            para("Signed", Align::End),
        ];
        let md = markdown(&blocks);
        assert_eq!(
            md,
            "<div align=\"center\">\n\nFLOW CRM\n\nA PROJECT REPORT\n\n&nbsp;\n\n&nbsp;\n\nSubmitted by\n\n</div>\n\nBody text\n\n<div align=\"right\">\n\nSigned\n\n</div>\n"
        );
    }
    #[test]
    fn a_document_never_starts_with_blank_space() {
        let md = markdown(&[para("", Align::Start), para("Hello", Align::Start)]);
        assert_eq!(md, "Hello\n");
    }
}

#[cfg(test)]
mod survey {
    /// Reads every .docx in SEEK_DOCX_SURVEY (read-only) and prints, per
    /// file, the text kept against the text in the document, the block
    /// count and the longest block: lost text or one huge block shows a
    /// document the reader lays out badly.
    #[test]
    #[ignore = "Explicit folder of .docx files required"]
    fn survey_folder() {
        let dir = std::path::PathBuf::from(std::env::var_os("SEEK_DOCX_SURVEY").unwrap());
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("docx")) {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let raw = raw_text(&bytes);
            match super::read(&bytes, &|| false) {
                Ok(blocks) => {
                    let kept: usize = blocks.iter().map(|b| b.plain().chars().filter(|c| !c.is_whitespace()).count()).sum();
                    let longest = blocks.iter().map(|b| b.plain().chars().count()).max().unwrap_or(0);
                    println!(
                        "SURVEY|{}|raw {}|kept {}|blocks {}|longest {}",
                        path.file_name().unwrap().to_string_lossy(),
                        raw,
                        kept,
                        blocks.len(),
                        longest
                    );
                }
                Err(e) => println!("SURVEY|{}|ERROR {e}", path.file_name().unwrap().to_string_lossy()),
            }
        }
    }
    fn raw_text(bytes: &[u8]) -> usize {
        let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else { return 0 };
        let Some(xml) = super::entry(&mut zip, "word/document.xml") else { return 0 };
        let mut reader = quick_xml::Reader::from_reader(xml.as_slice());
        let mut buf = Vec::new();
        let mut inside = false;
        let mut n = 0;
        loop {
            match reader.read_event_into(&mut buf) {
                Ok(quick_xml::events::Event::Start(e)) if e.name().as_ref() == b"w:t" => inside = true,
                Ok(quick_xml::events::Event::End(e)) if e.name().as_ref() == b"w:t" => inside = false,
                Ok(quick_xml::events::Event::Text(t)) if inside => {
                    n += String::from_utf8_lossy(t.as_ref()).chars().filter(|c| !c.is_whitespace()).count()
                }
                Ok(quick_xml::events::Event::Eof) | Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
        n
    }
}
