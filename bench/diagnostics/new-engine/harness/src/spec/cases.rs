//! The cases of sass-spec that Grass is checked on: those of
//! `run-sass-specs.py` in the root of the repository, under the same names.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use crate::{add, load, Input};

const EXPECTED: [&str; 4] = ["output.css", "error", "warning", "options.yml"];
const INPUTS: [&str; 2] = ["input.scss", "input.sass"];

pub struct Case {
    pub name: String,
    pub path: PathBuf,
}

/// Every case with the files that say something about it.
pub struct Cases {
    pub all: Vec<Case>,
    texts: HashMap<PathBuf, String>,
}

impl Cases {
    /// Every case below `root`. Their files go into `input`.
    pub fn collect(root: &Path, input: &mut Input) -> Cases {
        let mut cases = Cases { all: Vec::new(), texts: HashMap::new() };
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let paths: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
            let archives = paths.iter().any(|p| p.extension().is_some_and(|e| e == "hrx"));
            for path in paths {
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "hrx") {
                    cases.unpack(input, root, &path);
                } else if INPUTS.iter().any(|input| path.ends_with(input)) && !archives {
                    let name = dir.strip_prefix(root).unwrap().to_str().unwrap().to_owned();
                    cases.all.push(Case { name, path });
                } else if is_expected(&path) {
                    cases.texts.insert(path.clone(), std::fs::read_to_string(&path).unwrap());
                }
            }
        }
        load(root, input);
        let Cases { all, texts } = &mut cases;
        let beside = |case: &Case, name: &str| texts.get(&case.path.with_file_name(name));
        all.retain(|c| {
            let todo = beside(c, "options.yml").is_some_and(|o| o.contains(":todo:"));
            !todo && (beside(c, "output.css").is_some() || beside(c, "error").is_some())
        });
        all.sort_by(|a, b| a.name.cmp(&b.name));
        cases
    }

    /// Adds the files of an archive under the directory it stands for.
    fn unpack(&mut self, input: &mut Input, root: &Path, file: &Path) {
        let dir = file.with_extension("");
        let archive = file.strip_prefix(root).unwrap().to_str().unwrap();
        let text = std::fs::read_to_string(file).unwrap();
        let mut parts = Vec::new();
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            if let Some(name) = line.strip_prefix("<===>") {
                parts.push((name.trim().to_owned(), at, at + line.len()));
            }
            at += line.len();
        }
        for (i, (name, _, start)) in parts.iter().enumerate() {
            let end = parts.get(i + 1).map_or(text.len(), |p| p.1);
            if name.is_empty() {
                continue;
            }
            let body = &text[*start..end];
            let body = if i + 1 < parts.len() { body.strip_suffix('\n').unwrap_or(body) } else { body };
            let path = dir.join(name);
            for parent in path.ancestors().skip(1).take_while(|p| p.starts_with(&dir)) {
                input.grass.dirs.insert(parent.to_path_buf());
            }
            if is_expected(&path) {
                self.texts.insert(path.clone(), body.to_owned());
            }
            if [".scss", ".sass", ".css"].iter().any(|e| name.ends_with(e)) {
                add(input, &path, body.as_bytes().to_vec());
            }
            if INPUTS.iter().any(|input| path.ends_with(input)) {
                let test = name[..name.len() - INPUTS[0].len()].trim_end_matches('/');
                let test = if test.is_empty() { "root" } else { test };
                self.all.push(Case { name: format!("{archive}::{test}"), path });
            }
        }
    }

    /// What the file `name` next to a case says.
    pub fn expected(&self, case: &Path, name: &str) -> Option<&str> {
        self.texts.get(&case.with_file_name(name)).map(|t| &t[..])
    }

    /// Whether `options.yml` in a directory above has `dart-sass` under one of
    /// these keys.
    pub fn option(&self, root: &Path, case: &Path, keys: &[&str]) -> bool {
        let above = case.ancestors().skip(1).take_while(|p| p.starts_with(root));
        above.filter_map(|dir| self.texts.get(&dir.join("options.yml"))).any(|text| {
            let mut key = "";
            text.lines().any(|line| {
                if !line.trim_start().starts_with('-') {
                    key = line.trim_end();
                }
                keys.contains(&key) && line.trim() == "- dart-sass"
            })
        })
    }
}

fn is_expected(path: &Path) -> bool {
    path.file_name().is_some_and(|n| EXPECTED.iter().any(|e| n == *e))
}
