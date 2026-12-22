//! Strings with fixed ids: `""`, `"%"`, every builtin, then the color names
//! that are not builtins too.

use crate::color::NAMES;
use crate::value::*;
use crate::Engine;

pub const PERCENT: u32 = 1;
pub const FIRST_BUILTIN: u32 = 2;

/// Fixed string id to index in `NAMES`, or 255.
pub type ColorIds = [u8; 512];

impl<'a> Engine<'a> {
    pub fn intern_fixed(&mut self) {
        self.strs.intern_static("");
        self.strs.intern_static("%");
        for b in crate::builtins::BUILTINS {
            self.strs.intern_static(b.name);
        }
        for (i, (name, _)) in NAMES.iter().enumerate() {
            let id = self.strs.intern_static(name);
            self.color_ids[id as usize] = i as u8;
        }
        self.type_ids = crate::builtins::TYPES.map(|name| self.strs.intern_static(name));
    }

    /// The color an unquoted word names, printed as written.
    pub fn named_color(&mut self, id: u32) -> Option<V> {
        let known = self.color_ids.get(id as usize).copied().unwrap_or(255);
        let (rgb, alpha) = if known != 255 {
            (NAMES[known as usize].1, 1.0)
        } else {
            let text = self.strs.get(id);
            if text.len() > 20 || !text.bytes().any(|b| b.is_ascii_uppercase()) && text != "transparent" {
                return None;
            }
            let lower = text.to_ascii_lowercase();
            if lower == "transparent" {
                (0, 0.0)
            } else {
                (NAMES.iter().find(|n| n.0 == lower)?.1, 1.0)
            }
        };
        let mut c = Color::from_hex(rgb, alpha);
        c.format = id;
        Some(self.color(c))
    }
}
