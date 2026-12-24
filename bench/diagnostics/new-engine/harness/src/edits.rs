//! The edits of gates/edits.txt, which stand for what people change between two
//! compiles of a project.

use std::path::Path;

use crate::projects::Job;
use new_engine::FileTree;

/// What a file is before and after an edit, or None if there is none.
#[derive(Clone)]
pub struct Change {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

pub struct Edit {
    pub kind: String,
    pub changes: Vec<Change>,
}

impl Edit {
    /// What to tell the engine about it, or about taking it back.
    pub fn files(&self, back: bool) -> new_engine::Edits {
        let text = |c: &Change| if back { c.before.clone() } else { c.after.clone() };
        self.changes.iter().map(|c| (c.path.clone(), text(c).map(String::into_bytes))).collect()
    }

    /// The files after it.
    pub fn tree(&self, before: &FileTree) -> FileTree {
        let mut tree = before.clone();
        for (path, text) in self.files(false) {
            match text {
                Some(text) => tree.insert(path, text),
                None => tree.remove(&path),
            }
        }
        tree
    }
}

/// Those of a project. Lines of the same kind are one edit of several files.
pub fn of(job: &Job) -> Vec<Edit> {
    let all = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../gates/edits.txt")).unwrap();
    let name = job.name.split(',').next().unwrap();
    let mut edits: Vec<Edit> = Vec::new();
    for line in all.lines() {
        let [project, kind, file, from, to] = line.splitn(5, '|').collect::<Vec<_>>()[..] else { panic!("{line}") };
        if project.trim() != name {
            continue;
        }
        let path = job.root.join(file.trim());
        let before =
            if path == job.entry { job.file("text") } else { std::fs::read_to_string(&path).expect("a file to edit") };
        let (from, to) = (from.trim(), to.trim().replace("\\n", "\n"));
        let after = if from.is_empty() {
            format!("{before}{to}")
        } else {
            assert!(before.contains(from), "{line}");
            before.replacen(from, &to, 1)
        };
        let change = Change { path: path.to_str().unwrap().to_owned(), before: Some(before), after: Some(after) };
        match edits.last_mut() {
            Some(last) if last.kind == kind.trim() => last.changes.push(change),
            _ => edits.push(Edit { kind: kind.trim().to_owned(), changes: vec![change] }),
        }
    }
    edits
}

/// Edits that nobody chose, some for each file that a compile of `job` read:
/// another digit in three places, a line less, new names with a rule that uses
/// them, a new file that it loads, and no such file any more.
pub fn everywhere<'a>(files: impl Iterator<Item = (&'a str, &'a [u8])>) -> Vec<Edit> {
    let mut edits = Vec::new();
    for (path, text) in files {
        let before = String::from_utf8(text.to_vec()).unwrap();
        let mut add = |kind: &str, after: String| {
            let change = Change { path: path.to_owned(), before: Some(before.clone()), after: Some(after) };
            edits.push(Edit { kind: kind.to_owned(), changes: vec![change] });
        };
        for part in 1..4 {
            let from = before.len() * part / 4;
            let at = |(i, b): (usize, u8)| (i >= from && b.is_ascii_digit()).then_some(i);
            if let Some(i) = before.bytes().enumerate().find_map(at) {
                let digit = if before.as_bytes()[i] == b'1' { "3" } else { "1" };
                add("digit", format!("{}{digit}{}", &before[..i], &before[i + 1..]));
            }
        }
        let ends: Vec<usize> = before.match_indices('\n').map(|(i, _)| i + 1).collect();
        if ends.len() > 2 {
            let (from, to) = (ends[ends.len() / 2 - 1], ends[ends.len() / 2]);
            add("line", format!("{}{}", &before[..from], &before[to..]));
        }
        let names = if path.ends_with(".sass") {
            "$added: 1px\n=added\n  top: $added\n.added\n  +added\n"
        } else {
            "$added: 1px;\n@mixin added {\n  top: $added;\n}\n.added {\n  @include added;\n}\n"
        };
        add("names", format!("{before}\n{names}"));
        add("load", format!("@use \"added-file\" as *{}\n{before}", if path.ends_with(".sass") { "" } else { ";" }));
        let new = Path::new(path).with_file_name("_added-file.scss").to_str().unwrap().to_owned();
        let text = "$added: 2px;\n.added-file {\n  top: $added;\n}\n".to_owned();
        edits.last_mut().unwrap().changes.push(Change { path: new, before: None, after: Some(text) });
        let gone = Change { path: path.to_owned(), before: Some(before), after: None };
        edits.push(Edit { kind: "gone".to_owned(), changes: vec![gone] });
    }
    edits
}
