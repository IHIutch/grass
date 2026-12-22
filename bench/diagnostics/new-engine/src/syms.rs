//! Strings with fixed ids: `""`, `"%"`, the color names, then every builtin.

use crate::color::NAMES;
use crate::value::*;
use crate::Engine;

pub const PERCENT: u32 = 1;
pub const FIRST_COLOR: u32 = 2;
pub const FIRST_BUILTIN: u32 = FIRST_COLOR + NAMES.len() as u32;

impl<'a> Engine<'a> {
    pub fn intern_fixed(&mut self) {
        self.strs.intern_static("");
        self.strs.intern_static("%");
        for (name, _) in &NAMES {
            self.strs.intern_static(name);
        }
        for b in crate::builtins::BUILTINS {
            self.strs.intern_static(b.name);
        }
    }

    /// The color an unquoted word names, printed as written.
    pub fn named_color(&mut self, id: u32) -> Option<V> {
        let (rgb, alpha) = if (FIRST_COLOR..FIRST_BUILTIN).contains(&id) {
            (NAMES[(id - FIRST_COLOR) as usize].1, 1.0)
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
