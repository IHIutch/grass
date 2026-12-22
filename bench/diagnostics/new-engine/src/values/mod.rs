//! The lowest layer: text, values and everything computed from values alone.
//! Each module uses only the ones before it: `base`, `number`, `color`,
//! `value`, `text`, `ops`, `calc`, `builtins`, `signatures`.

mod base;
pub mod builtins;
pub mod calc;
mod color;
mod number;
mod ops;
pub mod sass_modules;
pub mod signatures;
mod text;
mod value;

pub use base::*;
pub use color::Color;
pub use number::*;
pub use ops::*;
pub use text::*;
pub use value::*;
