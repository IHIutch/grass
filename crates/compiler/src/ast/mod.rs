pub use args::*;
pub(crate) use css::*;
pub use expr::*;
pub(crate) use interpolation::InlineBuilder as InterpolationBuilder;
pub use interpolation::{Interpolation, InterpolationPart, InterpolationPartBuilder};
pub(crate) use media::*;
pub(crate) use mixin::*;
pub use stmt::*;
pub(crate) use style::*;
pub(crate) use unknown::*;

pub use args::ArgumentResult;

mod args;
mod css;
mod expr;
pub(crate) mod interpolation;
mod media;
mod mixin;
mod stmt;
mod style;
mod unknown;

/// Erase the parse lifetime for storage in runtime values.
///
/// # Safety
///
/// All borrowed nodes and text must be backed by the same immutable arena
/// allocations or genuinely static data. Keep that arena alive through the
/// last access to the sheet and every derived reference, including copies
/// in closures returned to custom functions. The driver uses the shared
/// scope pool for this. The standalone parser permanently retains its arena.
pub(crate) unsafe fn erase_stylesheet_lifetime<'a>(sheet: StyleSheet<'a>) -> StyleSheet<'static> {
    std::mem::transmute(sheet)
}

/// Erase a custom signature for the visitor-local cache.
///
/// # Safety
///
/// The declaration and its defaults must borrow only from the current
/// compilation arena or static data. Keep all copies in the visitor and
/// its binding frames. Never cache them on reusable options or builtins.
pub(crate) unsafe fn erase_argument_declaration_lifetime<'a>(
    decl: ArgumentDeclaration<'a>,
) -> ArgumentDeclaration<'static> {
    std::mem::transmute(decl)
}
