//! One compile at a time. A text goes over as its length and its bytes.

use new_engine::host::{Context, Importer, Loaded, Syntax};
use new_engine::{compile, FileTree, Options};

#[link(wasm_import_module = "host")]
extern "C" {
    /// The answer is a buffer from `space` that starts with a kind: 0 for
    /// nothing, 1 for a URL or SCSS, 2 for the indented syntax, 3 for CSS, 4 for
    /// an error.
    fn ask(load: u32, url: *const u8, length: usize) -> *mut u8;
}

#[no_mangle]
pub extern "C" fn space(length: usize) -> *mut u8 {
    Vec::leak(vec![0; length]).as_mut_ptr()
}

/// Takes a buffer that `space` made: four bytes with the length, and the rest.
unsafe fn taken(at: *mut u8) -> Vec<u8> {
    let length = at.cast::<u32>().read_unaligned() as usize;
    Vec::from_raw_parts(at, length + 4, length + 4).split_off(4)
}

struct Remote;

impl Remote {
    fn ask(&self, load: bool, url: &str) -> Result<Option<(u8, String)>, String> {
        // SAFETY: JavaScript fills a buffer that `space` made.
        let mut answer = unsafe { taken(ask(load.into(), url.as_ptr(), url.len())) };
        let text = String::from_utf8(answer.split_off(1)).map_err(|e| e.to_string())?;
        match answer[0] {
            0 => Ok(None),
            4 => Err(text),
            kind => Ok(Some((kind, text))),
        }
    }
}

impl Importer for Remote {
    fn canonicalize(&self, url: &str, _: &Context) -> Result<Option<String>, String> {
        Ok(self.ask(false, url)?.map(|(_, url)| url))
    }

    fn load(&self, url: &str) -> Result<Option<Loaded>, String> {
        let syntax = |kind| [Syntax::Scss, Syntax::Sass, Syntax::Css][kind as usize - 1];
        let loaded = |(kind, text)| Loaded { text, syntax: syntax(kind), source_map_url: Some(url.to_owned()) };
        Ok(self.ask(true, url)?.map(loaded))
    }
}

/// Compiles what has this URL. Returns the CSS or the error, which starts with
/// "Error: ", with its length before it. `free` frees it.
#[no_mangle]
pub extern "C" fn run(url: *mut u8) -> *mut u8 {
    // SAFETY: as above.
    let url = String::from_utf8(unsafe { taken(url) }).unwrap();
    let options = Options { entry: Some(&Remote), ..Options::default() };
    let text = match compile(&FileTree::default(), &url, &options) {
        Ok(output) => output.css,
        Err(e) => e.error.text(&options.style),
    };
    let mut out = (text.len() as u32).to_le_bytes().to_vec();
    out.extend(text.as_bytes());
    Box::leak(out.into_boxed_slice()).as_mut_ptr()
}

#[no_mangle]
pub extern "C" fn free(at: *mut u8) {
    // SAFETY: `run` made it.
    drop(unsafe { taken(at) });
}
