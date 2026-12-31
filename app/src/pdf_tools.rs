//! PDF tools: join several PDFs, split one into parts, turn pages. Like the
//! image tools they write new files beside the originals (`create_new`, so
//! nothing is ever replaced) and never touch what was selected.
use crate::image_tools::{free_target, placeholder};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// Larger files are refused rather than held in memory.
const MAX_FILE: u64 = 512 * 1024 * 1024;
const MAX_TOTAL: u64 = 1024 * 1024 * 1024;
/// A split that would make more files than this is refused.
pub const MAX_PARTS: usize = 500;
/// More parts than this go into a folder of their own.
const LOOSE_PARTS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Merge,
    Split,
    RotateLeft,
    RotateRight,
    Rotate180,
}
impl Tool {
    fn degrees(self) -> i64 {
        match self {
            Tool::RotateRight => 90,
            Tool::Rotate180 => 180,
            Tool::RotateLeft => 270,
            _ => 0,
        }
    }
}

pub fn readable(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    if placeholder(path) {
        return Err("Not downloaded from the cloud".into());
    }
    let size = std::fs::metadata(path).map_err(|_| "This PDF can't be opened")?.len();
    if size > MAX_FILE {
        return Err("This PDF is too large to edit here".into());
    }
    std::fs::read(path).map_err(|_| "This PDF can't be opened".into())
}

fn load(path: &Path) -> Result<Document, String> {
    let bytes = read(path)?;
    let doc = Document::load_mem(&bytes).map_err(|_| "This PDF can't be read".to_string())?;
    if doc.is_encrypted() || doc.was_encrypted() {
        return Err("This PDF is protected".into());
    }
    if doc.get_pages().is_empty() {
        return Err("This PDF has no pages".into());
    }
    Ok(doc)
}

/// How many pages a PDF has, or why the tools can't use it.
pub fn pages(path: &Path) -> Result<u32, String> {
    load(path).map(|doc| doc.get_pages().len() as u32)
}

/// "1-3, 5, 8-" → pages, one part per comma. Pages are numbered from 1.
pub fn ranges(text: &str, pages: u32) -> Result<Vec<Vec<u32>>, String> {
    let mut parts = vec![];
    for part in text.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let number = |text: &str, open: u32| -> Result<u32, String> {
            let text = text.trim();
            if text.is_empty() {
                return Ok(open);
            }
            text.parse::<u32>().map_err(|_| format!("“{part}” isn't a page or a range"))
        };
        let (from, to) = match part.split_once(['-', '–']) {
            Some((from, to)) if !(from.trim().is_empty() && to.trim().is_empty()) => {
                (number(from, 1)?, number(to, pages)?)
            }
            Some(_) => return Err(format!("“{part}” isn't a page or a range")),
            None => {
                let page = number(part, 1)?;
                (page, page)
            }
        };
        if from == 0 || to == 0 || from > pages || to > pages {
            return Err(format!("This PDF has pages 1 to {pages}"));
        }
        if from > to {
            return Err(format!("“{part}” runs backwards"));
        }
        parts.push((from..=to).collect());
    }
    if parts.is_empty() {
        return Err("Enter pages such as 1-3, 5".into());
    }
    if parts.len() > MAX_PARTS {
        return Err(format!("That makes more than {MAX_PARTS} files"));
    }
    Ok(parts)
}

fn stem(path: &Path) -> String {
    path.file_stem().map_or_else(|| "document".into(), |s| s.to_string_lossy().into_owned())
}

/// The name a split part gets: "report (page 3).pdf", "report (pages 1-3).pdf".
pub fn part_name(source: &Path, part: &[u32]) -> String {
    let stem = stem(source);
    match part {
        [page] => format!("{stem} (page {page}).pdf"),
        [first, .., last] => format!("{stem} (pages {first}-{last}).pdf"),
        [] => format!("{stem}.pdf"),
    }
}
pub fn merged_name(first: &Path) -> String {
    format!("{} (joined).pdf", stem(first))
}
pub fn rotated_name(source: &Path) -> String {
    format!("{} (rotated).pdf", stem(source))
}

/// References to objects `doc` does not hold become null. Renumbering
/// leaves such references alone, and they could then name another file's
/// object once the two are joined.
fn drop_dangling(doc: &mut Document) {
    let held: HashSet<ObjectId> = doc.objects.keys().copied().collect();
    let clean = move |object: &mut Object| {
        if matches!(object, Object::Reference(id) if !held.contains(id)) {
            *object = Object::Null;
        }
    };
    // Also objects the trailer doesn't reach, which joining may keep.
    doc.traverse_objects(clean);
}

/// A page's own dictionary with what it inherits from the page tree.
fn whole_page(doc: &Document, id: ObjectId) -> Result<Dictionary, String> {
    let broken = |_| "This PDF can't be read".to_string();
    let mut page = doc.get_dictionary(id).map_err(broken)?.clone();
    for key in [&b"Resources"[..], b"MediaBox", b"CropBox", b"Rotate"] {
        let mut node = doc.get_dictionary(id).map_err(broken)?;
        // Bounded: a damaged tree may point back at itself.
        for _ in 0..64 {
            if let Ok(value) = node.get(key) {
                page.set(key.to_vec(), value.clone());
                break;
            }
            let Some(parent) = node
                .get(b"Parent")
                .ok()
                .and_then(|parent| parent.as_reference().ok())
                .and_then(|parent| doc.get_dictionary(parent).ok())
            else {
                break;
            };
            node = parent;
        }
    }
    Ok(page)
}

/// One document made of the given pages of each source, in order.
fn assemble(sources: Vec<(Document, Vec<u32>)>) -> Result<Document, String> {
    let mut out = Document::with_version("1.5");
    let mut kids: Vec<Object> = vec![];
    let mut next = 1;
    let mut version = "1.5".to_string();
    let mut taken = vec![];
    for (mut doc, wanted) in sources {
        if doc.version > version {
            version.clone_from(&doc.version);
        }
        let all = doc.get_pages();
        let mut wanted_ids = HashSet::new();
        for page in &wanted {
            let id = *all.get(page).ok_or("This PDF can't be read")?;
            let whole = whole_page(&doc, id)?;
            doc.objects.insert(id, Object::Dictionary(whole));
            wanted_ids.insert(id);
        }
        // A link or a table of contents would otherwise drag in the pages
        // left out, contents and all.
        for id in all.values().filter(|id| !wanted_ids.contains(id)) {
            doc.objects.remove(id);
        }
        drop_dangling(&mut doc);
        // (renumbering numbers pages in reading order, so look them up after)
        let position: Vec<usize> = {
            let kept: Vec<u32> = all.iter().filter(|(_, id)| wanted_ids.contains(id)).map(|(n, _)| *n).collect();
            wanted.iter().map(|page| kept.iter().position(|n| n == page).unwrap()).collect()
        };
        doc.renumber_objects_with(next);
        next = doc.max_id + 1;
        let kept: Vec<ObjectId> = doc.page_iter().collect();
        for index in position {
            taken.push(*kept.get(index).ok_or("This PDF can't be read")?);
        }
        out.objects.append(&mut doc.objects);
    }
    let tree = (next, 0);
    let catalog = (next + 1, 0);
    for id in taken {
        let page = out
            .objects
            .get_mut(&id)
            .and_then(|page| page.as_dict_mut().ok())
            .ok_or("This PDF can't be read")?;
        page.set("Parent", tree);
        kids.push(id.into());
    }
    let count = kids.len() as i64;
    out.objects.insert(
        tree,
        lopdf::dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into(),
    );
    out.objects.insert(
        catalog,
        lopdf::dictionary! { "Type" => "Catalog", "Pages" => tree }.into(),
    );
    out.trailer.set("Root", catalog);
    out.max_id = catalog.0;
    out.version = version;
    out.prune_objects();
    out.renumber_objects();
    Ok(out)
}

/// Writes a new file, removed again if writing fails.
fn write(mut doc: Document, target: &Path) -> Result<(), String> {
    use std::io::Write;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => "A file with this name appeared".to_string(),
            _ => format!("Can't create the file: {error}"),
        })?;
    let mut writer = std::io::BufWriter::new(file);
    let written = doc.save_to(&mut writer).is_ok() && writer.flush().is_ok();
    drop(writer);
    if written {
        Ok(())
    } else {
        let _ = std::fs::remove_file(target);
        Err("Can't write the file".into())
    }
}

/// Joins `sources` in order into one new file beside the first.
pub fn merge(
    sources: &[PathBuf],
    step: &mut dyn FnMut(usize) -> bool,
) -> Result<PathBuf, String> {
    let first = sources.first().ok_or("Select PDFs to join")?;
    let total: u64 = sources.iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum();
    if total > MAX_TOTAL {
        return Err("Together these PDFs are too large to join here".into());
    }
    let mut documents = vec![];
    for (index, path) in sources.iter().enumerate() {
        if !step(index) {
            return Err("Stopped".into());
        }
        let doc = load(path).map_err(|e| format!("{}: {e}", stem(path)))?;
        let pages = doc.get_pages().keys().copied().collect();
        documents.push((doc, pages));
    }
    let doc = assemble(documents)?;
    if !step(sources.len()) {
        return Err("Stopped".into());
    }
    let target = free_target(first.parent().unwrap_or(Path::new(".")), &merged_name(first));
    write(doc, &target)?;
    Ok(target)
}

/// Where `parts` of `source` will be written.
pub fn split_folder(source: &Path, parts: usize) -> PathBuf {
    let beside = source.parent().unwrap_or(Path::new("."));
    if parts > LOOSE_PARTS {
        free_target(beside, &format!("{} (pages)", stem(source)))
    } else {
        beside.to_path_buf()
    }
}

/// Writes each part of `source` as its own file.
pub fn split(
    source: &Path,
    parts: &[Vec<u32>],
    step: &mut dyn FnMut(usize) -> bool,
) -> Result<Vec<PathBuf>, String> {
    let doc = load(source)?;
    let folder = split_folder(source, parts.len());
    let own = parts.len() > LOOSE_PARTS;
    if own {
        std::fs::create_dir(&folder).map_err(|e| format!("Can't create the folder: {e}"))?;
    }
    let mut made = vec![];
    for (index, part) in parts.iter().enumerate() {
        if !step(index) {
            break;
        }
        let target = free_target(&folder, &part_name(source, part));
        if let Err(error) = assemble(vec![(doc.clone(), part.clone())]).and_then(|doc| write(doc, &target)) {
            if own && made.is_empty() {
                // Only ever an empty folder made above.
                let _ = std::fs::remove_dir(&folder);
            }
            return Err(error);
        }
        made.push(target);
    }
    if own && made.is_empty() {
        let _ = std::fs::remove_dir(&folder);
    }
    Ok(made)
}

/// A copy of `source` with every page turned.
pub fn rotate(source: &Path, tool: Tool) -> Result<PathBuf, String> {
    let mut doc = load(source)?;
    for id in doc.get_pages().into_values().collect::<Vec<_>>() {
        let mut page = whole_page(&doc, id)?;
        let now = page
            .get(b"Rotate")
            .ok()
            .and_then(|r| doc.dereference(r).ok())
            .and_then(|(_, r)| r.as_i64().ok())
            .unwrap_or(0);
        page.set("Rotate", (now + tool.degrees()).rem_euclid(360));
        doc.objects.insert(id, page.into());
    }
    let target = free_target(source.parent().unwrap_or(Path::new(".")), &rotated_name(source));
    write(doc, &target)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{Stream, dictionary};

    /// A PDF whose pages say "`name` 1", "`name` 2"… with an inherited page size.
    fn sample(folder: &Path, name: &str, count: u32) -> PathBuf {
        let mut doc = Document::with_version("1.5");
        let tree = doc.new_object_id();
        let mut kids: Vec<Object> = vec![];
        for page in 1..=count {
            let content = doc.add_object(Stream::new(dictionary! {}, format!("({name} {page}) Tj").into_bytes()));
            let id = doc.add_object(dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => content });
            kids.push(id.into());
        }
        let box_: Vec<Object> = vec![0.into(), 0.into(), 300.into(), 400.into()];
        doc.objects.insert(tree, dictionary! {
            "Type" => "Pages", "Kids" => kids, "Count" => count as i64, "MediaBox" => box_, "Rotate" => 90,
        }.into());
        let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
        doc.trailer.set("Root", root);
        let path = folder.join(format!("{name}.pdf"));
        doc.save(&path).unwrap();
        path
    }
    fn texts(path: &Path) -> Vec<String> {
        let doc = Document::load(path).unwrap();
        doc.page_iter()
            .map(|id| String::from_utf8_lossy(&doc.get_page_content(id)).trim().to_string())
            .collect()
    }

    #[test]
    fn ranges_read_like_a_print_dialog() {
        assert_eq!(ranges("1-3, 5", 8).unwrap(), vec![vec![1, 2, 3], vec![5]]);
        assert_eq!(ranges("7-; -2", 8).unwrap(), vec![vec![7, 8], vec![1, 2]]);
        for bad in ["", " , ", "9", "0", "3-1", "two", "-"] {
            assert!(ranges(bad, 8).is_err(), "{bad}");
        }
    }
    #[test]
    fn joining_keeps_every_page_in_order_and_the_originals() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (sample(dir.path(), "a", 2), sample(dir.path(), "b", 3));
        let before = std::fs::read(&a).unwrap();
        let made = merge(&[b.clone(), a.clone()], &mut |_| true).unwrap();
        assert_eq!(made, dir.path().join("b (joined).pdf"));
        assert_eq!(texts(&made), ["(b 1) Tj", "(b 2) Tj", "(b 3) Tj", "(a 1) Tj", "(a 2) Tj"]);
        // What pages inherited from their old tree comes with them.
        let doc = Document::load(&made).unwrap();
        for id in doc.page_iter() {
            let page = doc.get_dictionary(id).unwrap();
            assert!(page.has(b"MediaBox") && page.get(b"Rotate").unwrap().as_i64().unwrap() == 90);
        }
        assert_eq!(std::fs::read(&a).unwrap(), before);
        // Joining again never replaces the first result.
        assert_eq!(merge(&[b, a], &mut |_| true).unwrap(), dir.path().join("b (joined) 2.pdf"));
    }
    #[test]
    fn splitting_writes_only_the_chosen_pages() {
        let dir = tempfile::tempdir().unwrap();
        let source = sample(dir.path(), "book", 6);
        let made = split(&source, &[vec![2, 3], vec![6]], &mut |_| true).unwrap();
        assert_eq!(made[0], dir.path().join("book (pages 2-3).pdf"));
        assert_eq!(texts(&made[0]), ["(book 2) Tj", "(book 3) Tj"]);
        assert_eq!(texts(&made[1]), ["(book 6) Tj"]);
        assert!(!String::from_utf8_lossy(&std::fs::read(&made[1]).unwrap()).contains("book 1"));
        // Many parts get a folder; stopping early keeps what was made.
        let every: Vec<Vec<u32>> = (1..=6).map(|n| vec![n]).collect();
        let made = split(&source, &every, &mut |index| index < 2).unwrap();
        assert_eq!(made.len(), 2);
        assert_eq!(made[0].parent().unwrap(), dir.path().join("book (pages)"));
    }
    #[test]
    fn turning_adds_to_the_turn_a_page_already_has() {
        let dir = tempfile::tempdir().unwrap();
        let source = sample(dir.path(), "scan", 2);
        for (tool, turned) in [(Tool::RotateRight, 180), (Tool::RotateLeft, 0), (Tool::Rotate180, 270)] {
            let doc = Document::load(rotate(&source, tool).unwrap()).unwrap();
            for id in doc.page_iter() {
                assert_eq!(doc.get_dictionary(id).unwrap().get(b"Rotate").unwrap().as_i64().unwrap(), turned);
            }
        }
    }
    #[test]
    fn a_broken_file_is_refused_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let broken = dir.path().join("broken.pdf");
        std::fs::write(&broken, b"%PDF-1.4 not really").unwrap();
        assert!(pages(&broken).is_err());
        assert!(merge(&[broken.clone(), broken], &mut |_| true).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
