//! `@extend`.

use crate::base::*;
use crate::Engine;

pub struct Extend {
    pub rule: u32,
}

impl<'a> Engine<'a> {
    pub fn add_extend(&mut self, _text: u32, _optional: bool) -> R<()> {
        unsupported("@extend")
    }

    pub fn run_extends(&mut self) -> R<()> {
        Ok(())
    }
}
