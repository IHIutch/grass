//! The lowest layer: text, values and everything computed from values alone.
//! Each module uses only the ones before it: `base`, `number`, `color`,
//! `value`, `text`, `ops`, `calc`, `sass_modules`, `deprecated`, `builtins`,
//! `signatures`.

mod base;
pub mod builtins;
pub mod calc;
pub mod color;
pub mod deprecated;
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
