//! The per-compile arena, the string table and errors.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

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

#[derive(Clone, Default)]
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
pub fn error<T>(message: impl Into<String>) -> R<T> {
    Err(Box::new(Error { message: message.into(), ..Error::default() }))
}

/// An error in a text that the program put together. `Engine` finds out which
/// source that text comes from.
#[cold]
pub fn error_in<T>(text: &str, start: usize, end: usize, message: impl Into<String>) -> R<T> {
    let (start, end) = (start.min(text.len()), end.min(text.len()));
    let place = Place::Text { name: None, text: text.to_owned(), start, end };
    error_at(message, Marks { place, label: None, others: Vec::new() })
}

/// An error that waits for its place, which gets a label then. If it has one
/// already, the other one is added to it.
#[cold]
pub fn error_with<T>(message: impl Into<String>, label: &'static str, others: Vec<(Place, String)>) -> R<T> {
    Err(Box::new(Error { message: message.into(), others: Some((label, others)), ..Error::default() }))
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
pub fn error_at<T>(message: impl Into<String>, marks: Marks) -> R<T> {
    Err(Box::new(Error { message: message.into(), marks: Some(marks), ..Error::default() }))
}

#[cold]
pub fn unsupported<T>(what: impl Into<String>) -> R<T> {
    Err(Box::new(Error { message: what.into(), unsupported: true, ..Error::default() }))
}

/// `noun` for `count` of them.
pub fn plural(noun: &str, count: usize) -> String {
    if count == 1 { noun.to_owned() } else { format!("{noun}s") }
}

/// Adds a place to an error that has none yet.
#[cold]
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
        let none = std::ptr::null_mut();
        Bump { chunks: RefCell::default(), ptr: Cell::new(none), end: Cell::new(none) }
    }
}

impl Bump {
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
    let (pairs, rest) = s.as_chunks::<16>();
    for &pair in pairs {
        let pair = u128::from_le_bytes(pair);
        h = mix(h ^ pair as u64, (pair >> 64) as u64);
    }
    // Two words that cover the rest.
    let (a, b) = if let (Some(&a), Some(&b)) = (rest.first_chunk(), rest.last_chunk()) {
        (u64::from_le_bytes(a), u64::from_le_bytes(b))
    } else if let (Some(&a), Some(&b)) = (rest.first_chunk(), rest.last_chunk()) {
        (u32::from_le_bytes(a).into(), u32::from_le_bytes(b).into())
    } else {
        (rest.iter().fold(0, |word, &b| word << 8 | u64::from(b)), 0)
    };
    mix(h ^ a, b)
}

/// Where the byte is, or the length if it is nowhere.
#[inline]
pub fn find_byte(byte: u8, s: &[u8]) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    let (words, rest) = s.as_chunks();
    for (i, &word) in words.iter().enumerate() {
        let x = u64::from_le_bytes(word) ^ (u64::from(byte) * ONES);
        let found = x.wrapping_sub(ONES) & !x & (0x80 * ONES);
        if found != 0 {
            return i * 8 + found.trailing_zeros() as usize / 8;
        }
    }
    rest.iter().position(|&b| b == byte).map_or(s.len(), |i| words.len() * 8 + i)
}

/// Equality without a call.
#[inline]
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && match (a.last_chunk::<8>(), b.last_chunk()) {
            (Some(x), Some(y)) => x == y && a.as_chunks::<8>().0.iter().eq(b.as_chunks().0),
            _ => a.iter().eq(b),
        }
}

/// Hash tables whose keys nobody picks to make them slow.
pub type Table<K, T> = HashMap<K, T, BuildHasherDefault<Mixer>>;
#[derive(Default)]
pub struct Mixer(u64);
impl Hasher for Mixer {
    fn write(&mut self, bytes: &[u8]) {
        self.0 = mix(self.0, hash_bytes(bytes));
    }
    /// Only follows a text, which counts already.
    fn write_u8(&mut self, _: u8) {}
    fn write_u32(&mut self, n: u32) {
        self.write_u64(n.into());
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = mix(self.0, n);
    }
    fn finish(&self) -> u64 {
        self.0
    }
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

/// The white space before a line at this depth.
#[inline]
pub fn indent(out: &mut Vec<u8>, depth: usize) {
    out.resize(out.len() + depth * 2, b' ');
}

/// Interned strings: equal text has an equal id.
pub struct Strs<'a> {
    bump: &'a Bump,
    items: Vec<&'a str>,
    /// Half of the hash of each text, which says where it stands, and its id.
    table: Vec<(u32, u32)>,
}

impl<'a> Strs<'a> {
    pub fn new(bump: &'a Bump) -> Self {
        Strs { bump, items: Vec::new(), table: vec![(0, NONE); 1 << 14] }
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
        self.intern_with(s, |_| s)
    }

    #[inline]
    pub fn intern(&mut self, s: &str) -> u32 {
        self.intern_with(s, |bump| bump.str(s.as_bytes()))
    }

    /// Where the text with this hash and id stands, or could.
    #[inline]
    fn place(&self, tag: u32, is: impl Fn(u32) -> bool) -> usize {
        let mask = self.table.len() - 1;
        let mut at = tag as usize & mask;
        while self.table[at].1 != NONE && !(self.table[at].0 == tag && is(self.table[at].1)) {
            at = (at + 1) & mask;
        }
        at
    }

    /// `make` gives a text that lives as long as the compile.
    #[inline]
    fn intern_with(&mut self, s: &str, make: impl FnOnce(&'a Bump) -> &'a str) -> u32 {
        let tag = (hash_bytes(s.as_bytes()) >> 32) as u32;
        let at = self.place(tag, |id| same(self.items[id as usize].as_bytes(), s.as_bytes()));
        if self.table[at].1 != NONE {
            return self.table[at].1;
        }
        let id = self.items.len() as u32;
        self.items.push(make(self.bump));
        self.table[at] = (tag, id);
        if self.items.len() * 2 > self.table.len() {
            let more = vec![(0, NONE); self.table.len() * 2];
            for (tag, id) in std::mem::replace(&mut self.table, more).into_iter().filter(|old| old.1 != NONE) {
                let at = self.place(tag, |_| false);
                self.table[at] = (tag, id);
            }
        }
        id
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
    match name.as_bytes() {
        [b'-', c, ..] if *c != b'-' => name[1..].find('-').map_or(name, |i| &name[i + 2..]),
        _ => name,
    }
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
