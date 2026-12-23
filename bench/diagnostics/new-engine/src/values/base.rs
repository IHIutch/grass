//! The per-compile arena, the string table and errors.

use std::cell::{Cell, RefCell};

/// "No id" for every 32-bit id in the engine.
pub const NONE: u32 = u32::MAX;

/// A piece of source: the offsets of its start and its end in the text of the
/// whole program.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Span(pub u32, pub u32);

/// What a message points at.
#[derive(Clone)]
pub enum Place {
    Source(Span),
    /// Part of a text that is in no file, and the name it goes by.
    Text {
        name: Option<&'static str>,
        text: String,
        start: usize,
        end: usize,
    },
}

/// A place with others that matter to the message, each with a label.
#[derive(Clone)]
pub struct Marks {
    pub place: Place,
    /// None unless there are others.
    pub label: Option<String>,
    pub others: Vec<(Place, String)>,
}

impl Marks {
    pub fn at(span: Span) -> Self {
        Marks { place: Place::Source(span), label: None, others: Vec::new() }
    }

    pub fn with(span: Span, label: &str, others: Vec<(Place, String)>) -> Self {
        Marks { place: Place::Source(span), label: Some(label.to_owned()), others }
    }
}

#[derive(Clone)]
pub struct Error {
    pub message: String,
    /// The engine does not implement something the input needs. This is not a
    /// statement about the input being wrong.
    pub unsupported: bool,
    /// Unknown until the error reaches code that knows where it happened.
    pub marks: Option<Marks>,
    /// Comes from `@error`, so the call that led to it matters instead.
    pub thrown: bool,
    /// The place is that of a call which the trace has already.
    pub in_trace: bool,
    /// For the place once it is known: its label, and the others.
    pub others: Option<(&'static str, Vec<(Place, String)>)>,
    /// How to find the places of a clash between an `@extend` and a rule.
    pub clash: Option<Clash>,
    /// The same for a parent selector that cannot take the place of `&`.
    pub misfit: Option<Misfit>,
}

/// A parent selector that cannot have a suffix or anything else behind it.
#[derive(Clone, Copy)]
pub struct Misfit {
    /// The first output node of its rule, or NONE.
    pub rule: u32,
    /// Which selector in its list it is.
    pub parent: usize,
    /// Whether the message is about the last simple selector in it, or about
    /// the last compound selector.
    pub simple: bool,
    /// The text of the `&` with its suffix.
    pub child: u32,
}

/// An `@extend` or a rule, by its number in the output.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Extend(u32),
    Rule(u32),
}

/// An error that Dart Sass reports while the program runs, but that only turns
/// up here once it has ended. A second run up to `at` finds the calls that led
/// there.
#[derive(Clone, Copy)]
pub struct Clash {
    /// None if the program had ended.
    pub at: Option<Step>,
    /// The number of the `@extend` that the message is about.
    pub about: u32,
    pub against: Against,
}

#[derive(Clone, Copy)]
pub enum Against {
    /// An earlier `@extend` of the same selector.
    Extend(u32),
    /// A rule, by its number in the output. If it is known which selector in
    /// its list it is, that is here with the `@extend` that uses it.
    Rule(u32, Option<(u32, u32)>),
}

pub type R<T> = Result<T, Box<Error>>;

#[cold]
#[inline(never)]
pub fn error<T>(message: impl Into<String>) -> R<T> {
    Err(Box::new(Error {
        message: message.into(),
        unsupported: false,
        marks: None,
        thrown: false,
        in_trace: false,
        others: None,
        clash: None,
        misfit: None,
    }))
}

/// An error in a text that the program put together. `Engine` finds out which
/// source that text comes from.
#[cold]
#[inline(never)]
pub fn error_in<T>(text: &str, start: usize, end: usize, message: impl Into<String>) -> R<T> {
    let message = message.into();
    let (mut start, mut end) = (start.min(text.len()), end.min(text.len()));
    if start == end && expects(&message) {
        start = before_newlines(text.as_bytes(), start);
        end = start;
    }
    let place = Place::Text { name: None, text: text.to_owned(), start, end };
    error_at(message, Marks { place, label: None, others: Vec::new() })
}

/// An error that waits for its place, which gets a label then. If it has one
/// already, the other one is added to it.
#[cold]
#[inline(never)]
pub fn error_with<T>(message: impl Into<String>, label: &'static str, others: Vec<(Place, String)>) -> R<T> {
    error(message).map_err(|mut e: Box<Error>| {
        e.others = Some((label, others));
        e
    })
}

/// Whether a message is about something that is missing.
pub fn expects(message: &str) -> bool {
    message.get(..8).is_some_and(|m| m.eq_ignore_ascii_case("expected"))
}

/// The end of the line before `at` if only white space is in between. What is
/// missing was missing there.
pub fn before_newlines(s: &[u8], at: usize) -> usize {
    let mut found = at;
    for i in (0..at).rev() {
        match s[i] {
            b'\n' | b'\r' | 0x0c => found = i,
            b' ' | b'\t' => {}
            _ => return found,
        }
    }
    at
}

/// An error that knows where it happened.
#[cold]
#[inline(never)]
pub fn error_at<T>(message: impl Into<String>, marks: Marks) -> R<T> {
    error(message).map_err(|mut e: Box<Error>| {
        e.marks = Some(marks);
        e
    })
}

#[cold]
#[inline(never)]
pub fn unsupported<T>(what: impl Into<String>) -> R<T> {
    error(what).map_err(|mut e: Box<Error>| {
        e.unsupported = true;
        e
    })
}

/// `noun` for `count` of them.
pub fn plural(noun: &str, count: usize) -> String {
    if count == 1 { noun.to_owned() } else { format!("{noun}s") }
}

/// Adds a place to an error that has none yet.
#[cold]
#[inline(never)]
pub fn located(mut e: Box<Error>, span: Span) -> Box<Error> {
    if e.misfit.is_some() {
        return e;
    }
    match (&mut e.marks, e.others.take()) {
        (Some(marks), Some((label, _))) => marks.others.push((Place::Source(span), label.to_owned())),
        (Some(_), None) => {}
        (None, Some((label, others))) => e.marks = Some(Marks::with(span, label, others)),
        (None, None) => e.marks = Some(Marks::at(span)),
    }
    e
}

/// Bump arena. Everything allocated here is plain data, freed at once.
pub struct Bump {
    /// Vectors, not boxes: moving a box ends the pointers into it.
    chunks: RefCell<Vec<Vec<std::mem::MaybeUninit<u8>>>>,
    ptr: Cell<*mut u8>,
    end: Cell<*mut u8>,
}

const CHUNK: usize = 256 * 1024;

impl Default for Bump {
    fn default() -> Self {
        Self::new()
    }
}

impl Bump {
    pub fn new() -> Self {
        Bump {
            chunks: RefCell::new(Vec::new()),
            ptr: Cell::new(std::ptr::null_mut()),
            end: Cell::new(std::ptr::null_mut()),
        }
    }

    #[inline]
    pub fn alloc(&self, size: usize, align: usize) -> *mut u8 {
        let ptr = self.ptr.get();
        let pad = (ptr as usize).wrapping_neg() & (align - 1);
        if size + pad <= self.end.get() as usize - ptr as usize {
            // SAFETY: the range was just checked to lie inside the chunk.
            unsafe {
                let start = ptr.add(pad);
                self.ptr.set(start.add(size));
                start
            }
        } else {
            self.grow(size, align)
        }
    }

    #[cold]
    #[inline(never)]
    fn grow(&self, size: usize, align: usize) -> *mut u8 {
        let mut chunk: Vec<std::mem::MaybeUninit<u8>> = Vec::with_capacity(CHUNK.max(size + align));
        let ptr = chunk.as_mut_ptr().cast::<u8>();
        let len = chunk.capacity();
        self.chunks.borrow_mut().push(chunk);
        self.ptr.set(ptr);
        // SAFETY: one past the end of the chunk.
        self.end.set(unsafe { ptr.add(len) });
        self.alloc(size, align)
    }

    #[inline]
    pub fn str(&self, s: &[u8]) -> &str {
        let ptr = self.alloc(s.len(), 1);
        // SAFETY: fresh, large enough and disjoint; every caller passes UTF-8.
        unsafe {
            std::ptr::copy_nonoverlapping(s.as_ptr(), ptr, s.len());
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(ptr, s.len()))
        }
    }
}

#[inline]
pub fn mix(a: u64, b: u64) -> u64 {
    let r = u128::from(a ^ 0x9e37_79b9_7f4a_7c15).wrapping_mul(u128::from(b ^ 0xe703_7ed1_a0b4_28db));
    (r as u64) ^ ((r >> 64) as u64)
}

#[inline]
pub fn hash_bytes(s: &[u8]) -> u64 {
    let mut h = s.len() as u64;
    let mut rest = s;
    while rest.len() > 16 {
        let a = u64::from_le_bytes(rest[..8].try_into().unwrap());
        let b = u64::from_le_bytes(rest[8..16].try_into().unwrap());
        h = mix(h ^ a, b);
        rest = &rest[16..];
    }
    let n = rest.len();
    let (a, b) = if n >= 8 {
        (u64::from_le_bytes(rest[..8].try_into().unwrap()), u64::from_le_bytes(rest[n - 8..].try_into().unwrap()))
    } else if n >= 4 {
        (
            u64::from(u32::from_le_bytes(rest[..4].try_into().unwrap())),
            u64::from(u32::from_le_bytes(rest[n - 4..].try_into().unwrap())),
        )
    } else if n > 0 {
        (u64::from(rest[0]) | u64::from(rest[n / 2]) << 8 | u64::from(rest[n - 1]) << 16, 0)
    } else {
        (0, 0)
    };
    mix(h ^ a, b)
}

/// Appends bytes without a call if there are few, as there nearly always are.
#[inline(always)]
pub fn put(out: &mut Vec<u8>, s: &[u8]) {
    let n = s.len();
    if n > 32 {
        out.extend_from_slice(s);
        return;
    }
    out.reserve(32);
    let (from, len) = (s.as_ptr(), out.len());
    // SAFETY: 32 bytes are reserved, and each pair of copies stays inside the
    // first `n` bytes of both.
    unsafe {
        let to = out.as_mut_ptr().add(len);
        if n >= 16 {
            to.cast::<[u8; 16]>().write_unaligned(from.cast::<[u8; 16]>().read_unaligned());
            to.add(n - 16).cast::<[u8; 16]>().write_unaligned(from.add(n - 16).cast::<[u8; 16]>().read_unaligned());
        } else if n >= 8 {
            to.cast::<u64>().write_unaligned(from.cast::<u64>().read_unaligned());
            to.add(n - 8).cast::<u64>().write_unaligned(from.add(n - 8).cast::<u64>().read_unaligned());
        } else if n >= 4 {
            to.cast::<u32>().write_unaligned(from.cast::<u32>().read_unaligned());
            to.add(n - 4).cast::<u32>().write_unaligned(from.add(n - 4).cast::<u32>().read_unaligned());
        } else if n > 0 {
            *to = *from;
            *to.add(n / 2) = *from.add(n / 2);
            *to.add(n - 1) = *from.add(n - 1);
        }
        out.set_len(len + n);
    }
}

const SPACES: [u8; 64] = [b' '; 64];

#[inline]
pub fn indent(out: &mut Vec<u8>, depth: usize) {
    if depth > 8 {
        return indent_far(out, depth);
    }
    out.reserve(16);
    // SAFETY: 16 bytes are reserved and written.
    unsafe {
        out.as_mut_ptr().add(out.len()).cast::<[u8; 16]>().write([b' '; 16]);
        out.set_len(out.len() + depth * 2);
    }
}

#[cold]
fn indent_far(out: &mut Vec<u8>, depth: usize) {
    let mut n = depth * 2;
    while n > 64 {
        out.extend_from_slice(&SPACES);
        n -= 64;
    }
    out.extend_from_slice(&SPACES[..n]);
}

/// Appends a few ids.
#[inline(always)]
pub fn put_ids(out: &mut Vec<u32>, ids: &[u32]) {
    out.reserve(ids.len());
    for &id in ids {
        out.push(id);
    }
}

/// Appends a few ids that the vector already holds.
#[inline(always)]
pub fn put_own(ids: &mut Vec<u32>, range: std::ops::Range<usize>) {
    ids.reserve(range.len());
    for i in range {
        ids.push(ids[i]);
    }
}

/// Equality without a call, for strings that are nearly always short.
#[inline]
fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    let n = a.len();
    if n != b.len() {
        return false;
    }
    if n < 8 {
        return a.iter().zip(b).all(|(x, y)| x == y);
    }
    let word = |s: &[u8], i: usize| u64::from_le_bytes(s[i..i + 8].try_into().unwrap());
    let mut i = 0;
    while i + 8 < n {
        if word(a, i) != word(b, i) {
            return false;
        }
        i += 8;
    }
    word(a, n - 8) == word(b, n - 8)
}

/// Interned strings: equal text has an equal id.
pub struct Strs<'a> {
    bump: &'a Bump,
    items: Vec<&'a str>,
    /// Half of the hash of each text, which says where it stands, and its id.
    table: Vec<(u32, u32)>,
    mask: usize,
}

impl<'a> Strs<'a> {
    pub fn new(bump: &'a Bump) -> Self {
        const SIZE: usize = 1 << 14;
        Strs { bump, items: Vec::with_capacity(8192), table: vec![(0, NONE); SIZE], mask: SIZE - 1 }
    }

    /// Room that lives as long as the texts.
    pub fn alloc(&self, size: usize, align: usize) -> *mut u8 {
        self.bump.alloc(size, align)
    }

    #[inline]
    pub fn get(&self, id: u32) -> &'a str {
        self.items[id as usize]
    }

    /// Interns text that already lives as long as the compile.
    #[inline]
    pub fn intern_static(&mut self, s: &'a str) -> u32 {
        self.intern_with(s.as_bytes(), |_| s)
    }

    #[inline]
    pub fn intern(&mut self, s: &str) -> u32 {
        let bump = self.bump;
        self.intern_with(s.as_bytes(), |_| bump.str(s.as_bytes()))
    }

    #[inline]
    fn intern_with(&mut self, s: &[u8], make: impl FnOnce(&[u8]) -> &'a str) -> u32 {
        let tag = (hash_bytes(s) >> 32) as u32;
        let mut at = tag as usize & self.mask;
        loop {
            let (t, id) = self.table[at];
            if id == NONE {
                break;
            }
            if t == tag && same_bytes(self.items[id as usize].as_bytes(), s) {
                return id;
            }
            at = (at + 1) & self.mask;
        }
        let id = self.items.len() as u32;
        self.items.push(make(s));
        self.table[at] = (tag, id);
        if self.items.len() * 2 > self.table.len() {
            self.rehash();
        }
        id
    }

    #[cold]
    fn rehash(&mut self) {
        let size = self.table.len() * 2;
        self.mask = size - 1;
        for (tag, id) in std::mem::replace(&mut self.table, vec![(0, NONE); size]) {
            if id != NONE {
                let mut at = tag as usize & self.mask;
                while self.table[at].1 != NONE {
                    at = (at + 1) & self.mask;
                }
                self.table[at] = (tag, id);
            }
        }
    }
}

/// A growable id-indexed column with a default for ids never written.
pub struct Col<T: Copy> {
    v: Vec<T>,
    default: T,
}

impl<T: Copy> Col<T> {
    pub fn new(default: T) -> Self {
        Col { v: Vec::new(), default }
    }
    #[inline]
    pub fn get(&self, i: u32) -> T {
        self.v.get(i as usize).copied().unwrap_or(self.default)
    }
    #[inline]
    pub fn set(&mut self, i: u32, value: T) {
        if i as usize >= self.v.len() {
            self.v.resize((i as usize + 1).next_power_of_two().max(4096), self.default);
        }
        self.v[i as usize] = value;
    }
}

/// Bytes that may end or change raw text such as a selector.
#[inline]
pub fn stops_raw(c: u8) -> bool {
    CLASS[c as usize] & 32 != 0
}
#[inline]
pub fn is_name_start(c: u8) -> bool {
    CLASS[c as usize] & 1 != 0
}
#[inline]
pub fn is_name(c: u8) -> bool {
    CLASS[c as usize] & 2 != 0
}
#[inline]
pub fn is_space(c: u8) -> bool {
    CLASS[c as usize] & 4 != 0
}
#[inline]
pub fn is_newline(c: u8) -> bool {
    matches!(c, b'\n' | b'\r' | 0x0c)
}

/// Whether a binary operator can start with this.
#[inline]
pub fn is_operator(c: u8) -> bool {
    CLASS[c as usize] & 8 != 0
}
/// Whether this always ends a value.
#[inline]
pub fn ends_value(c: u8) -> bool {
    CLASS[c as usize] & 16 != 0
}

static CLASS: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let c = i as u8;
        let start = c.is_ascii_alphabetic() || c == b'_' || c >= 0x80;
        t[i] = start as u8
            | ((start || c.is_ascii_digit() || c == b'-') as u8) << 1
            | (matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0c) as u8) << 2
            | (matches!(c, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'a' | b'o') as u8) << 3
            | (matches!(c, b';' | b'}' | b')' | b']' | b'{' | b':' | b',') as u8) << 4
            | (matches!(c, b'{' | b'}' | b';' | b'(' | b')' | b'[' | b']' | b'#' | b'/' | b'"' | b'\'' | b'\\' | b'!')
                as u8)
                << 5;
        i += 1;
    }
    t
};

/// A name without its vendor prefix.
pub fn unvendor(name: &str) -> &str {
    let b = name.as_bytes();
    if b.len() < 2 || b[0] != b'-' || b[1] == b'-' {
        return name;
    }
    name[1..].find('-').map_or(name, |i| &name[i + 2..])
}

/// How much white space and comments `s` starts with.
pub fn space(s: &str) -> usize {
    let mut at = 0;
    loop {
        let rest = &s[at..];
        at += match rest.as_bytes() {
            [b'/', b'/', ..] => rest.find('\n').unwrap_or(rest.len()),
            [b'/', b'*', ..] => rest[2..].find("*/").map_or(rest.len(), |i| i + 4),
            [c, ..] if is_space(*c) => 1,
            _ => return at,
        }
    }
}
