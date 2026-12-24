//! The edits of gates/edits.txt, which stand for what people change between two
//! compiles of a project.

use crate::projects::Job;

pub struct Edit {
    pub kind: String,
    pub path: String,
    pub before: String,
    pub after: String,
}

/// Those of a project, each of its files as they are.
pub fn of(job: &Job) -> Vec<Edit> {
    let all = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../gates/edits.txt")).unwrap();
    let name = job.name.split(',').next().unwrap();
    let mut edits = Vec::new();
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
        edits.push(Edit { kind: kind.trim().to_owned(), path: path.to_str().unwrap().to_owned(), before, after });
    }
    edits
}

/// Edits that nobody chose, some for each file that a compile of `job` read:
/// another digit in three places, a line less, and a new rule at the end.
pub fn everywhere<'a>(files: impl Iterator<Item = (&'a str, &'a [u8])>) -> Vec<Edit> {
    let mut edits = Vec::new();
    for (path, text) in files {
        let before = String::from_utf8(text.to_vec()).unwrap();
        let mut add = |kind: &str, after: String| {
            edits.push(Edit { kind: kind.to_owned(), path: path.to_owned(), before: before.clone(), after });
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
        add("rule", format!("{before}\n.added {{\n  color: red;\n}}\n"));
    }
    edits
}
