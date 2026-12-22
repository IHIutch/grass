//! The per-compile arena, the string table and errors.

use std::cell::{Cell, RefCell};

/// "No id" for every 32-bit id in the engine.
pub const NONE: u32 = u32::MAX;

pub struct Error {
    pub message: String,
    /// The engine does not implement something the input needs. This is not a
    /// statement about the input being wrong.
    pub unsupported: bool,
}

pub type R<T> = Result<T, Box<Error>>;

#[cold]
#[inline(never)]
pub fn error<T>(message: impl Into<String>) -> R<T> {
    Err(Box::new(Error { message: message.into(), unsupported: false }))
}

#[cold]
#[inline(never)]
pub fn unsupported<T>(what: impl Into<String>) -> R<T> {
    Err(Box::new(Error { message: what.into(), unsupported: true }))
}

/// Bump arena. Everything allocated here is plain data, freed at once.
pub struct Bump {
    chunks: RefCell<Vec<Box<[std::mem::MaybeUninit<u8>]>>>,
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
        let mut chunk = Box::new_uninit_slice(CHUNK.max(size + align));
        let ptr = chunk.as_mut_ptr().cast::<u8>();
        let len = chunk.len();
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
        (
            u64::from_le_bytes(rest[..8].try_into().unwrap()),
            u64::from_le_bytes(rest[n - 8..].try_into().unwrap()),
        )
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

pub fn indent(out: &mut Vec<u8>, depth: usize) {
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
        let hash = hash_bytes(s);
        let tag = (hash >> 32) as u32;
        let mut at = hash as usize & self.mask;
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
        self.table = vec![(0, NONE); size];
        for (id, s) in self.items.iter().enumerate() {
            let hash = hash_bytes(s.as_bytes());
            let mut at = hash as usize & self.mask;
            while self.table[at].1 != NONE {
                at = (at + 1) & self.mask;
            }
            self.table[at] = ((hash >> 32) as u32, id as u32);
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
            | (matches!(c, b'{' | b'}' | b';' | b'(' | b')' | b'[' | b']' | b'#' | b'/' | b'"' | b'\'' | b'\\') as u8) << 5;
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
