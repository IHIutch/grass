use bumpalo::Bump;
use codemap::Spanned;
use smallvec::SmallVec;

use crate::arena::AstArena;

use super::AstExpr;

/// The immutable, arena-backed form of an interpolation, used for AST storage.
/// Built from an [`InterpolationBuilder`] via [`InterpolationBuilder::finish`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Interpolation<'a> {
    pub contents: &'a [InterpolationPart<'a>],
}

impl<'a> Interpolation<'a> {
    pub fn is_empty(&self) -> bool {
        self.contents.is_empty()
    }

    pub fn initial_plain(&self) -> &str {
        match self.contents.first() {
            Some(InterpolationPart::String(s)) => s,
            _ => "",
        }
    }

    pub fn as_plain(&self) -> Option<&str> {
        if self.contents.is_empty() {
            Some("")
        } else if self.contents.len() > 1 {
            None
        } else {
            match self.contents.first()? {
                InterpolationPart::String(s) => Some(s),
                InterpolationPart::Expr(..) => None,
            }
        }
    }

    pub fn trailing_string(&self) -> &str {
        match self.contents.last() {
            Some(InterpolationPart::String(s)) => s,
            Some(InterpolationPart::Expr(..)) | None => "",
        }
    }

    pub fn iter(&self) -> std::slice::Iter<'_, InterpolationPart<'a>> {
        self.contents.iter()
    }
}

impl<'a> IntoIterator for Interpolation<'a> {
    type Item = &'a InterpolationPart<'a>;
    type IntoIter = std::slice::Iter<'a, InterpolationPart<'a>>;

    fn into_iter(self) -> Self::IntoIter {
        self.contents.iter()
    }
}

/// Keep one part inline internally. The public sass_ast builder still
/// accepts a Vec in struct literals and exposes it through `contents`.
pub(crate) type InterpolationBuilder<'a> =
    PartsBuilder<SmallVec<[InterpolationPartBuilder<'a>; 1]>>;

#[derive(Debug, Clone, Default)]
pub struct PartsBuilder<Parts> {
    pub contents: Parts,
}

impl<'a, Parts> PartsBuilder<Parts>
where
    Parts: Default
        + std::ops::DerefMut<Target = [InterpolationPartBuilder<'a>]>
        + Extend<InterpolationPartBuilder<'a>>
        + FromIterator<InterpolationPartBuilder<'a>>
        + IntoIterator<Item = InterpolationPartBuilder<'a>>,
    Parts::IntoIter: ExactSizeIterator,
{
    pub fn new() -> Self {
        Self::default()
    }

    /// Reopens an already-finished [`Interpolation`] for further mutation,
    /// cloning its parts into a new builder (rare — only needed where a
    /// finished interpolation must be extended, e.g. CSS-native `if()`'s
    /// adjacent-raw-item extension).
    pub fn from_interpolation(interp: Interpolation<'a>) -> Self {
        Self {
            contents: interp
                .contents
                .iter()
                .map(|part| match part {
                    InterpolationPart::String(s) => {
                        InterpolationPartBuilder::String((*s).to_owned())
                    }
                    InterpolationPart::Expr(e) => InterpolationPartBuilder::Expr(e.clone()),
                })
                .collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.contents.is_empty()
    }

    pub fn new_with_expr(e: Spanned<AstExpr<'a>>) -> Self {
        Self {
            contents: [InterpolationPartBuilder::Expr(e)].into_iter().collect(),
        }
    }

    pub fn new_plain(s: String) -> Self {
        Self {
            contents: [InterpolationPartBuilder::String(s)].into_iter().collect(),
        }
    }

    pub fn add_expr(&mut self, expr: Spanned<AstExpr<'a>>) {
        self.contents.extend([InterpolationPartBuilder::Expr(expr)]);
    }

    pub fn add_string(&mut self, s: String) {
        match self.contents.last_mut() {
            Some(InterpolationPartBuilder::String(existing)) => existing.push_str(&s),
            _ => self.contents.extend([InterpolationPartBuilder::String(s)]),
        }
    }

    /// Like `add_string`, but takes a borrowed `&str`. Avoids an extra
    /// allocation at call sites that would otherwise build a throwaway
    /// `String` purely to hand it to `add_string`.
    pub fn add_str(&mut self, s: &str) {
        match self.contents.last_mut() {
            Some(InterpolationPartBuilder::String(existing)) => existing.push_str(s),
            _ => self
                .contents
                .extend([InterpolationPartBuilder::String(s.to_owned())]),
        }
    }

    /// Returns a mutable handle to the trailing string part, creating an
    /// empty one if the interpolation is empty or ends in an expression.
    /// Appends made through this handle merge into the existing text
    /// without any intermediate `String` allocation.
    pub fn trailing_string_mut<'b>(&'b mut self) -> &'b mut String
    where
        'a: 'b,
    {
        if !matches!(
            self.contents.last(),
            Some(InterpolationPartBuilder::String(_))
        ) {
            self.contents
                .extend([InterpolationPartBuilder::String(String::new())]);
        }

        match self.contents.last_mut() {
            Some(InterpolationPartBuilder::String(s)) => s,
            _ => unreachable!(),
        }
    }

    pub fn add_char(&mut self, c: char) {
        match self.contents.last_mut() {
            Some(InterpolationPartBuilder::String(existing)) => existing.push(c),
            _ => {
                let mut text = String::with_capacity(16);
                text.push(c);
                self.contents
                    .extend([InterpolationPartBuilder::String(text)]);
            }
        }
    }

    pub fn add_interpolation(&mut self, other: Self) {
        self.contents.extend(other.contents);
    }

    pub fn initial_plain<'b>(&'b self) -> &'b str
    where
        'a: 'b,
    {
        match self.contents.first() {
            Some(InterpolationPartBuilder::String(s)) => s,
            _ => "",
        }
    }

    pub fn as_plain<'b>(&'b self) -> Option<&'b str>
    where
        'a: 'b,
    {
        if self.contents.is_empty() {
            Some("")
        } else if self.contents.len() > 1 {
            None
        } else {
            match self.contents.first()? {
                InterpolationPartBuilder::String(s) => Some(s),
                InterpolationPartBuilder::Expr(..) => None,
            }
        }
    }

    pub fn trailing_string<'b>(&'b self) -> &'b str
    where
        'a: 'b,
    {
        match self.contents.last() {
            Some(InterpolationPartBuilder::String(s)) => s,
            Some(InterpolationPartBuilder::Expr(..)) | None => "",
        }
    }

    /// Copy text into the arena so the builder can drop its heap buffers.
    pub fn finish(self, arena: &'a Bump) -> Interpolation<'a> {
        let finish_part = |part| match part {
            InterpolationPartBuilder::String(s) => InterpolationPart::String(arena.alloc_str(&s)),
            InterpolationPartBuilder::Expr(e) => InterpolationPart::Expr(e),
        };
        let mut parts = self.contents.into_iter();
        let contents = match parts.len() {
            0 => &[][..],
            1 => std::slice::from_ref(arena.alloc_node(finish_part(parts.next().unwrap()))),
            _ => arena.alloc_nodes(parts.map(finish_part)),
        };
        Interpolation { contents }
    }
}

/// The immutable, arena-backed form of an interpolation part, used for AST
/// storage. See [`InterpolationPartBuilder`] for the mutable builder form.
#[derive(Debug, Clone)]
pub enum InterpolationPart<'a> {
    String(&'a str),
    Expr(Spanned<AstExpr<'a>>),
}

/// The mutable, `std::String`-backed builder form of an interpolation part,
/// used incrementally by the parser. See [`InterpolationPart`] for the
/// finished, arena-backed storage form.
#[derive(Debug, Clone)]
pub enum InterpolationPartBuilder<'a> {
    String(String),
    Expr(Spanned<AstExpr<'a>>),
}
