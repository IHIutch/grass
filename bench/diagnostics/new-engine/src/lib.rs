use std::collections::HashMap;
#[derive(Default)]
pub struct FileTree { files: HashMap<String, Vec<u8>> }
impl FileTree {
    pub fn insert(&mut self, path: String, bytes: Vec<u8>) { self.files.insert(path, bytes); }
}
pub fn compile(_tree: &FileTree, _entry: &str, _load_paths: &[String]) -> Result<String, String> { Err("unsupported: everything".into()) }
