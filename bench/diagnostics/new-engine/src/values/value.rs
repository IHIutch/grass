//! Values: two words and `Copy`. Lists, maps and colors live in side tables.

use super::base::*;
use super::names::ColorIds;

/// What a value is, for matching on: see `V::k`.
#[derive(Clone, Copy, Debug)]
pub enum K {
    /// An unset variable slot. Never the result of an expression.
    Undef,
    Null,
    Bool(bool),
    /// Unit and number. See `Values::unit_*`.
    Num(u32, f64),
    /// A division that still remembers its operands, as in `font: 12px/1.5`.
    Slash(u32),
    Str(bool, u32),
    Color(u32),
    List(u32),
    Map(u32),
    Calc(u32),
    /// Only inside calculations.
    CalcOp(u32),
    Func(u32),
    Mixin(u32),
}

/// A value as it is stored and passed: the tag in the low byte, a flag in the
/// next and an id or unit in the high half, then the bits of a number or 0.
/// Two whole words stay in registers, where an enum of small fields is taken
/// apart into bytes on the stack and put together again.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct V {
    head: u64,
    bits: u64,
}

#[allow(non_snake_case, non_upper_case_globals)]
impl V {
    pub const Undef: V = V::new(0, false, 0);
    pub const Null: V = V::new(1, false, 0);

    #[inline(always)]
    const fn new(tag: u8, flag: bool, id: u32) -> V {
        V { head: tag as u64 | (flag as u64) << 8 | (id as u64) << 32, bits: 0 }
    }
    #[inline(always)]
    pub const fn Bool(b: bool) -> V {
        V::new(2, b, 0)
    }
    #[inline(always)]
    pub fn Num(unit: u32, n: f64) -> V {
        V { bits: n.to_bits(), ..V::new(3, false, unit) }
    }
    #[inline(always)]
    pub const fn Slash(id: u32) -> V {
        V::new(4, false, id)
    }
    #[inline(always)]
    pub const fn Str(quoted: bool, id: u32) -> V {
        V::new(5, quoted, id)
    }
    #[inline(always)]
    pub const fn Color(id: u32) -> V {
        V::new(6, false, id)
    }
    #[inline(always)]
    pub const fn List(id: u32) -> V {
        V::new(7, false, id)
    }
    #[inline(always)]
    pub const fn Map(id: u32) -> V {
        V::new(8, false, id)
    }
    #[inline(always)]
    pub const fn Calc(id: u32) -> V {
        V::new(9, false, id)
    }
    #[inline(always)]
    pub const fn CalcOp(id: u32) -> V {
        V::new(10, false, id)
    }
    #[inline(always)]
    pub const fn Func(id: u32) -> V {
        V::new(11, false, id)
    }
    #[allow(dead_code)]
    #[inline(always)]
    pub const fn Mixin(id: u32) -> V {
        V::new(12, false, id)
    }

    #[inline(always)]
    pub fn k(self) -> K {
        let id = (self.head >> 32) as u32;
        let flag = self.head & 0x100 != 0;
        match self.head as u8 {
            0 => K::Undef,
            1 => K::Null,
            2 => K::Bool(flag),
            3 => K::Num(id, f64::from_bits(self.bits)),
            4 => K::Slash(id),
            5 => K::Str(flag, id),
            6 => K::Color(id),
            7 => K::List(id),
            8 => K::Map(id),
            9 => K::Calc(id),
            10 => K::CalcOp(id),
            11 => K::Func(id),
            _ => K::Mixin(id),
        }
    }
    #[inline(always)]
    pub fn is_undef(self) -> bool {
        self.head == V::Undef.head
    }
    /// Undef or null.
    #[inline(always)]
    pub fn is_unset(self) -> bool {
        self.head <= V::Null.head
    }
    /// Null or false.
    #[inline(always)]
    pub fn is_falsey(self) -> bool {
        self.head == V::Null.head || self.head == V::Bool(false).head
    }
    /// The identity of a value: same words, same value.
    #[inline(always)]
    pub fn words(self) -> (u64, u64) {
        (self.head, self.bits)
    }
}

impl std::fmt::Debug for V {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.k().fmt(f)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Sep {
    Undecided,
    Space,
    Comma,
    Slash,
}

/// A view of a buffer that other lists may share. Items below `len` never
/// change, so a list can grow in place while older views stay intact.
#[derive(Clone, Copy)]
pub struct List {
    ptr: *mut V,
    pub len: u32,
    pub sep: Sep,
    pub brackets: bool,
    /// Keyword map of an argument list, NO_KEYWORDS if it has none, or NONE
    /// for an ordinary list.
    pub keywords: u32,
}

pub const NO_KEYWORDS: u32 = u32::MAX - 1;

/// Same sharing scheme as `List`: keys, values and key hashes side by side.
#[derive(Clone, Copy)]
pub struct Map {
    ptr: *mut MapEntry,
    pub len: u32,
}

#[derive(Clone, Copy)]
pub struct MapEntry {
    pub hash: u64,
    pub key: V,
    pub value: V,
}

/// Precedes the items of every list and map buffer.
#[derive(Clone, Copy)]
struct Header {
    used: u32,
    capacity: u32,
}

impl List {
    pub fn is_args(&self) -> bool {
        self.keywords != NONE
    }

    #[inline]
    pub fn items<'x>(&self) -> &'x [V] {
        // SAFETY: `ptr` points at `len` initialised items in the compile's
        // arena. Lists never leave the engine, which outlives every use.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len as usize) }
    }
}

impl Map {
    #[inline]
    pub fn entries<'x>(&self) -> &'x [MapEntry] {
        // SAFETY: as for `List::items`.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len as usize) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Space {
    Rgb,
    Hsl,
    Hwb,
}

#[derive(Clone, Copy, Debug)]
pub struct Color {
    pub space: Space,
    pub ch: [f64; 3],
    pub alpha: f64,
    /// How to print it: NONE to infer, FORMAT_FN for the color function
    /// notation, else the string id of the source text.
    pub format: u32,
}
pub const FORMAT_FN: u32 = u32::MAX - 1;

pub struct SlashNum {
    pub unit: u32,
    pub n: f64,
    pub left: V,
    pub right: V,
}

pub struct Calc<'a> {
    pub name: u32,
    pub args: &'a [V],
}

#[derive(Clone, Copy)]
pub struct CalcOp {
    pub op: u8,
    pub left: V,
    pub right: V,
}

/// Unit ids: 0 is unitless, below UNIT_COMPLEX a string id, else an index.
pub const UNIT_COMPLEX: u32 = 1 << 31;

#[derive(Clone, PartialEq, Eq)]
pub struct ComplexUnit {
    pub num: Vec<u32>,
    pub den: Vec<u32>,
}

#[inline]
pub fn fuzzy_eq(a: f64, b: f64) -> bool {
    a == b || ((a - b).abs() <= 1e-11 && (a * 1e11).round() == (b * 1e11).round())
}
#[inline]
pub fn fuzzy_lt(a: f64, b: f64) -> bool {
    a < b && !fuzzy_eq(a, b)
}
#[inline]
pub fn fuzzy_le(a: f64, b: f64) -> bool {
    a < b || fuzzy_eq(a, b)
}
pub fn fuzzy_int(n: f64) -> Option<i64> {
    let r = n.round();
    (n.is_finite() && fuzzy_eq(n, r) && r.abs() < 9e18).then_some(r as i64)
}
pub fn fuzzy_round(n: f64) -> f64 {
    if n > 0.0 {
        if fuzzy_lt(n % 1.0, 0.5) { n.floor() } else { n.ceil() }
    } else if fuzzy_le((n % 1.0).abs(), 0.5) {
        n.ceil()
    } else {
        n.floor()
    }
}

/// Writes a number as `inspect()` does: with every digit it needs.
pub fn write_exact(out: &mut Vec<u8>, n: f64) {
    if !n.is_finite() || n.fract() == 0.0 {
        write_f64(out, n);
    } else {
        put(out, shortest(n).as_bytes());
    }
}

/// The shortest decimal that identifies the double. Of two that are equally
/// close JavaScript takes the even one, which formatting to a fixed number of
/// digits does too.
fn shortest(n: f64) -> String {
    let text = format!("{n:e}");
    let digits = text.bytes().take_while(|&b| b != b'e').filter(u8::is_ascii_digit).count();
    let even = format!("{n:.*e}", digits - 1);
    let exact = if even.parse() == Ok(n) { even } else { text };
    let (digits, exponent) = exact.split_once('e').unwrap();
    let decimals = digits.len() as i32 - digits.find('.').map_or(digits.len() as i32, |i| i as i32 + 1);
    let decimals = decimals - exponent.parse::<i32>().unwrap();
    // More decimals than the double needs would show digits of its own.
    format!("{n:.*}", decimals.max(0) as usize)
}

/// Writes a number as CSS: at most ten decimals, rounding the shortest
/// decimal that identifies the double.
pub fn write_f64(out: &mut Vec<u8>, n: f64) {
    if !n.is_finite() {
        out.extend_from_slice(if n.is_nan() { b"NaN" } else if n < 0.0 { b"-Infinity" } else { b"Infinity" });
        return;
    }
    let start = out.len();
    let a = n.abs();
    if a < 1e5 {
        if n < 0.0 {
            out.push(b'-');
        }
        let scaled = a * 1e10;
        let rounded = scaled.round();
        // Below 1e5 the shortest decimal and the double differ by well under
        // 0.2 of the tenth decimal, so away from a tie both round alike.
        if ((scaled - rounded).abs() - 0.5).abs() > 0.2 {
            let r = rounded as u64;
            if r == 0 {
                out.truncate(start);
                out.push(b'0');
                return;
            }
            let (int, mut frac) = (r / 10_000_000_000, r % 10_000_000_000);
            write_int(out, int);
            if frac != 0 {
                let mut digits = 10;
                while frac % 100 == 0 {
                    frac /= 100;
                    digits -= 2;
                }
                if frac % 10 == 0 {
                    frac /= 10;
                    digits -= 1;
                }
                let at = out.len();
                out.resize(at + 1 + digits, b'.');
                for i in (1..=digits).rev() {
                    out[at + i] = b'0' + (frac % 10) as u8;
                    frac /= 10;
                }
            }
            return;
        }
        out.truncate(start);
    }
    write_f64_slow(out, n);
}

fn write_int(out: &mut Vec<u8>, mut n: u64) {
    if n < 10 {
        out.push(b'0' + n as u8);
        return;
    }
    let mut buf = [0u8; 20];
    let mut at = 20;
    while n > 0 {
        at -= 1;
        buf[at] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    out.extend_from_slice(&buf[at..]);
}

#[cold]
fn write_f64_slow(out: &mut Vec<u8>, n: f64) {
    let a = n.abs();
    if a.fract() == 0.0 {
        let text = if a < 9_223_372_036_854_775_808.0 { format!("{a:.0}") } else { format!("{a}") };
        if n < 0.0 && a != 0.0 {
            out.push(b'-');
        }
        put(out, text.as_bytes());
        return;
    }
    let text = shortest(a);
    let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
    let mut digits: Vec<u8> = std::iter::once(b'0').chain(int.bytes()).chain(frac.bytes().take(10)).collect();
    let point = 1 + int.len();
    if frac.len() > 10 && frac.as_bytes()[10] >= b'5' {
        let mut i = digits.len() - 1;
        while digits[i] == b'9' {
            digits[i] = b'0';
            i -= 1;
        }
        digits[i] += 1;
    }
    while digits.len() > point && digits.last() == Some(&b'0') {
        digits.pop();
    }
    let from = usize::from(digits[0] == b'0');
    if digits[from..].iter().all(|&d| d == b'0') {
        out.push(b'0');
        return;
    }
    if n < 0.0 {
        out.push(b'-');
    }
    out.extend_from_slice(&digits[from..point]);
    if digits.len() > point {
        out.push(b'.');
        out.extend_from_slice(&digits[point..]);
    }
}

/// Every value of a compile, with the text it is made of. Knows nothing of the
/// program that computes with them.
pub struct Values<'a> {
    pub strs: Strs<'a>,
    /// Text id to the id with `-` for `_`, by which Sass finds names.
    pub symbols: Col<u32>,
    pub(super) color_ids: ColorIds,
    /// Text ids of `builtins::TYPES`.
    pub type_ids: [u32; 11],
    pub lists: Vec<List>,
    pub maps: Vec<Map>,
    pub(super) colors: Vec<Color>,
    /// Color ids by hash, for finding an equal color.
    color_table: Vec<u32>,
    pub(super) slashes: Vec<SlashNum>,
    pub(super) calcs: Vec<Calc<'a>>,
    pub(super) calc_ops: Vec<CalcOp>,
    units: Vec<ComplexUnit>,
    /// Names of user functions and mixins, by callable id.
    pub callable_names: Vec<u32>,
    /// Text under construction. Users append and cut back to where they began.
    pub scratch: Vec<u8>,
}

impl<'a> Values<'a> {
    pub fn new(bump: &'a Bump) -> Self {
        let mut values = Values {
            strs: Strs::new(bump),
            symbols: Col::new(NONE),
            color_ids: [255; 512],
            type_ids: [0; 11],
            lists: Vec::with_capacity(4096),
            maps: Vec::with_capacity(1024),
            colors: Vec::with_capacity(1024),
            color_table: Vec::new(),
            slashes: Vec::with_capacity(64),
            calcs: Vec::with_capacity(256),
            calc_ops: Vec::with_capacity(256),
            units: Vec::new(),
            callable_names: Vec::new(),
            scratch: Vec::with_capacity(4096),
        };
        values.intern_fixed();
        values
    }

    /// The value of a division that remembers its operands.
    #[inline(always)]
    pub fn slash(&mut self, slash: SlashNum) -> V {
        self.slashes.push(slash);
        V::Slash(self.slashes.len() as u32 - 1)
    }

    // ---- lists and maps -------------------------------------------------

    fn buffer<T>(&self, capacity: usize) -> *mut T {
        let head = std::mem::size_of::<Header>();
        let ptr = self.strs.bump.alloc(head + capacity * std::mem::size_of::<T>(), 8);
        // SAFETY: freshly allocated, aligned to 8, large enough.
        unsafe {
            ptr.cast::<Header>().write(Header { used: 0, capacity: capacity as u32 });
            ptr.add(head).cast()
        }
    }

    /// Returns a pointer to `items` plus `extra`, growing in place if nobody
    /// has appended to this buffer past `len`.
    fn grown<T: Copy>(&self, ptr: *mut T, len: u32, extra: &[T]) -> *mut T {
        // SAFETY: `ptr` came from `buffer`, so a header precedes it. Slots at
        // and after `used` are unreachable from every existing view.
        unsafe {
            let total = len as usize + extra.len();
            if len > 0 {
                let head = ptr.cast::<Header>().sub(1);
                if (*head).used == len && total <= (*head).capacity as usize {
                    std::ptr::copy_nonoverlapping(extra.as_ptr(), ptr.add(len as usize), extra.len());
                    (*head).used = total as u32;
                    return ptr;
                }
            }
            let new = self.buffer::<T>((total * 2).max(4));
            std::ptr::copy_nonoverlapping(ptr, new, len as usize);
            std::ptr::copy_nonoverlapping(extra.as_ptr(), new.add(len as usize), extra.len());
            (*new.cast::<Header>().sub(1)).used = total as u32;
            new
        }
    }

    pub fn list(&mut self, items: &[V], sep: Sep, brackets: bool) -> V {
        self.arg_list(items, sep, brackets, NONE)
    }

    pub fn arg_list(&mut self, items: &[V], sep: Sep, brackets: bool, keywords: u32) -> V {
        let ptr = self.buffer::<V>(items.len());
        // SAFETY: `ptr` has room for the items.
        unsafe {
            std::ptr::copy_nonoverlapping(items.as_ptr(), ptr, items.len());
            (*ptr.cast::<Header>().sub(1)).used = items.len() as u32;
        }
        self.push_list(List { ptr, len: items.len() as u32, sep, brackets, keywords })
    }

    fn push_list(&mut self, list: List) -> V {
        self.lists.push(list);
        V::List(self.lists.len() as u32 - 1)
    }

    pub fn list_push(&mut self, list: List, item: V, sep: Sep) -> V {
        let ptr = self.grown(list.ptr, list.len, &[item]);
        self.push_list(List { ptr, len: list.len + 1, sep, brackets: list.brackets, keywords: NONE })
    }

    pub fn map(&mut self, entries: &[MapEntry]) -> V {
        let ptr = self.grown(std::ptr::NonNull::dangling().as_ptr(), 0, entries);
        self.maps.push(Map { ptr, len: entries.len() as u32 });
        V::Map(self.maps.len() as u32 - 1)
    }

    #[inline]
    pub fn map_find(&self, map: Map, key: V) -> Option<usize> {
        let hash = self.hash(key);
        self.map_find_hashed(map, key, hash)
    }

    #[inline]
    fn map_find_hashed(&self, map: Map, key: V, hash: u64) -> Option<usize> {
        map.entries().iter().position(|e| e.hash == hash && self.eq(e.key, key))
    }

    /// `map` with every entry of `other` set, in Sass order.
    pub fn map_merge(&mut self, map: Map, other: &[MapEntry]) -> V {
        let mut out = map;
        let mut owned = false;
        for e in other {
            match self.map_find_hashed(out, e.key, e.hash) {
                Some(at) => {
                    if !owned {
                        let copy: Vec<MapEntry> = out.entries().to_vec();
                        out.ptr = self.grown(std::ptr::NonNull::dangling().as_ptr(), 0, &copy);
                        owned = true;
                    }
                    // SAFETY: `out` was copied above and is not shared yet.
                    unsafe { (*out.ptr.add(at)).value = e.value };
                }
                None => {
                    out.ptr = self.grown(out.ptr, out.len, &[*e]);
                    out.len += 1;
                }
            }
        }
        self.maps.push(out);
        V::Map(self.maps.len() as u32 - 1)
    }

    pub fn entry(&self, key: V, value: V) -> MapEntry {
        MapEntry { hash: self.hash(key), key, value }
    }

    /// The value as a map, treating `()` as an empty one.
    pub fn as_map(&self, v: V) -> Option<Map> {
        match v.k() {
            K::Map(m) => Some(self.maps[m as usize]),
            K::List(l) if self.lists[l as usize].len == 0 => {
                Some(Map { ptr: std::ptr::NonNull::dangling().as_ptr(), len: 0 })
            }
            _ => None,
        }
    }

    /// The value seen as a list: maps become pairs, other values one item.
    pub fn as_list(&mut self, v: V) -> List {
        match v.k() {
            K::List(l) => self.lists[l as usize],
            K::Map(m) => {
                let map = self.maps[m as usize];
                let pairs: Vec<V> = map
                    .entries()
                    .iter()
                    .map(|e| self.list(&[e.key, e.value], Sep::Space, false))
                    .collect();
                let sep = if pairs.is_empty() { Sep::Undecided } else { Sep::Comma };
                self.temp_list(&pairs, sep)
            }
            _ => self.temp_list(&[v], Sep::Undecided),
        }
    }

    fn temp_list(&mut self, items: &[V], sep: Sep) -> List {
        self.list(items, sep, false);
        self.lists.pop().unwrap()
    }

    // ---- units ----------------------------------------------------------

    pub fn unit_parts(&self, unit: u32) -> ComplexUnit {
        if unit == 0 {
            ComplexUnit { num: vec![], den: vec![] }
        } else if unit < UNIT_COMPLEX {
            ComplexUnit { num: vec![unit], den: vec![] }
        } else {
            self.units[(unit - UNIT_COMPLEX) as usize].clone()
        }
    }

    pub fn unit_from(&mut self, unit: ComplexUnit) -> u32 {
        if unit.den.is_empty() && unit.num.len() < 2 {
            return unit.num.first().copied().unwrap_or(0);
        }
        let at = self.units.iter().position(|u| *u == unit).unwrap_or_else(|| {
            self.units.push(unit);
            self.units.len() - 1
        });
        UNIT_COMPLEX + at as u32
    }

    /// (dimension, size of one unit in the dimension's base unit)
    fn unit_scale(&self, unit: u32) -> Option<(u8, f64)> {
        use std::f64::consts::PI;
        Some(match self.strs.get(unit) {
            "px" => (0, 1.0),
            "in" => (0, 96.0),
            "cm" => (0, 96.0 / 2.54),
            "mm" => (0, 96.0 / 25.4),
            "q" | "Q" => (0, 96.0 / 101.6),
            "pt" => (0, 4.0 / 3.0),
            "pc" => (0, 16.0),
            "deg" => (1, 1.0),
            "grad" => (1, 0.9),
            "rad" => (1, 180.0 / PI),
            "turn" => (1, 360.0),
            "s" => (2, 1.0),
            "ms" => (2, 0.001),
            "Hz" => (3, 1.0),
            "kHz" => (3, 1000.0),
            "dpi" => (4, 1.0),
            "dpcm" => (4, 2.54),
            "dppx" => (4, 96.0),
            _ => return None,
        })
    }

    /// Factor that converts a number in `from` to `to`, if they are the same
    /// kind of simple unit.
    pub fn unit_factor(&self, from: u32, to: u32) -> Option<f64> {
        if from == to {
            return Some(1.0);
        }
        if from == 0 || to == 0 {
            return None;
        }
        if from >= UNIT_COMPLEX || to >= UNIT_COMPLEX {
            let (f, t) = (self.unit_parts(from), self.unit_parts(to));
            if f.num.len() != t.num.len() || f.den.len() != t.den.len() {
                return None;
            }
            let mut factor = 1.0;
            for (from, to, invert) in [(f.num, t.num, false), (f.den, t.den, true)] {
                let mut to = to;
                for u in from {
                    let at = to.iter().position(|&t| self.unit_factor(u, t).is_some())?;
                    let step = self.unit_factor(u, to.remove(at))?;
                    factor *= if invert { 1.0 / step } else { step };
                }
            }
            return Some(factor);
        }
        let (d1, s1) = self.unit_scale(from)?;
        let (d2, s2) = self.unit_scale(to)?;
        (d1 == d2).then(|| s1 / s2)
    }

    /// Whether two numbers can be compared or added.
    pub fn unit_compatible(&self, a: u32, b: u32) -> bool {
        a == b || a == 0 || b == 0 || self.unit_factor(a, b).is_some()
    }

    pub fn write_unit(&self, out: &mut Vec<u8>, unit: u32) {
        if unit < UNIT_COMPLEX {
            put(out, self.strs.get(unit).as_bytes());
        }
    }

    /// The unit as `unit()` returns it.
    pub fn unit_string(&self, unit: u32) -> String {
        let u = self.unit_parts(unit);
        let join = |ids: &[u32]| ids.iter().map(|&i| self.strs.get(i)).collect::<Vec<_>>().join("*");
        match (u.num.len(), u.den.len()) {
            (_, 0) => join(&u.num),
            (0, 1) => format!("{}^-1", join(&u.den)),
            (0, _) => format!("({})^-1", join(&u.den)),
            (_, 1) => format!("{}/{}", join(&u.num), join(&u.den)),
            _ => format!("{}/({})", join(&u.num), join(&u.den)),
        }
    }

    /// Multiplies (or divides) two numbers with their units.
    pub fn num_mul(&mut self, (u1, a): (u32, f64), (u2, b): (u32, f64), divide: bool) -> V {
        let mut n = if divide { a / b } else { a * b };
        if u2 == 0 {
            return V::Num(u1, n);
        }
        if u1 == 0 && !divide {
            return V::Num(u2, n);
        }
        if u1 == u2 && divide {
            return V::Num(0, n);
        }
        let mut left = self.unit_parts(u1);
        let right = self.unit_parts(u2);
        let (mut num, mut den) = if divide { (right.den, right.num) } else { (right.num, right.den) };
        // Cancel each unit of one side against a compatible one on the other.
        let mut cancel = |tops: &mut Vec<u32>, bottoms: &mut Vec<u32>, this: &Self| {
            tops.retain(|&t| {
                let hit = bottoms.iter().position(|&b| this.unit_factor(t, b).is_some());
                if let Some(at) = hit {
                    n *= this.unit_factor(t, bottoms.remove(at)).unwrap();
                }
                hit.is_none()
            });
        };
        cancel(&mut left.num, &mut den, self);
        cancel(&mut num, &mut left.den, self);
        left.num.extend(num);
        left.den.extend(den);
        let unit = self.unit_from(left);
        V::Num(unit, n)
    }

    // ---- equality -------------------------------------------------------

    #[inline]
    pub fn eq(&self, a: V, b: V) -> bool {
        match (a.k(), b.k()) {
            (K::Str(_, a), K::Str(_, b)) => a == b,
            (K::Num(u1, a), K::Num(u2, b)) => {
                if u1 == u2 {
                    fuzzy_eq(a, b)
                } else {
                    self.unit_factor(u1, u2).is_some_and(|f| fuzzy_eq(a * f, b))
                }
            }
            (K::Null, K::Null) => true,
            (K::Bool(a), K::Bool(b)) => a == b,
            _ => self.eq_slow(a, b),
        }
    }

    #[inline(never)]
    fn eq_slow(&self, a: V, b: V) -> bool {
        match (a.k(), b.k()) {
            (K::Slash(s), _) => self.eq(self.unslash_id(s), b),
            (_, K::Slash(s)) => self.eq(a, self.unslash_id(s)),
            (K::Color(a), K::Color(b)) => a == b || self.color_eq(a, b),
            (K::List(a), K::List(b)) => {
                let (x, y) = (self.lists[a as usize], self.lists[b as usize]);
                a == b
                    || (x.len == y.len
                        && x.sep == y.sep
                        && x.brackets == y.brackets
                        && x.items().iter().zip(y.items()).all(|(&a, &b)| self.eq(a, b)))
            }
            (K::Map(a), K::Map(b)) => {
                let (x, y) = (self.maps[a as usize], self.maps[b as usize]);
                a == b
                    || (x.len == y.len
                        && x.entries().iter().all(|e| {
                            self.map_find_hashed(y, e.key, e.hash)
                                .is_some_and(|at| self.eq(y.entries()[at].value, e.value))
                        }))
            }
            (K::Map(m), K::List(l)) | (K::List(l), K::Map(m)) => {
                self.maps[m as usize].len == 0 && self.lists[l as usize].len == 0
            }
            (K::Calc(a), K::Calc(b)) => {
                let (x, y) = (&self.calcs[a as usize], &self.calcs[b as usize]);
                a == b
                    || (x.name == y.name
                        && x.args.len() == y.args.len()
                        && x.args.iter().zip(y.args).all(|(&a, &b)| self.eq(a, b)))
            }
            (K::CalcOp(a), K::CalcOp(b)) => {
                let (x, y) = (self.calc_ops[a as usize], self.calc_ops[b as usize]);
                x.op == y.op && self.eq(x.left, y.left) && self.eq(x.right, y.right)
            }
            (K::Func(a), K::Func(b)) | (K::Mixin(a), K::Mixin(b)) => a == b,
            _ => false,
        }
    }

    fn color_eq(&self, a: u32, b: u32) -> bool {
        let (a, b) = (&self.colors[a as usize], &self.colors[b as usize]);
        let (x, y) = if a.space == b.space { (a.ch, b.ch) } else { (a.rgb(), b.rgb()) };
        fuzzy_eq(a.alpha, b.alpha) && (0..3).all(|i| fuzzy_eq(x[i], y[i]))
    }

    /// Equal values have equal hashes.
    #[inline]
    pub fn hash(&self, v: V) -> u64 {
        match v.k() {
            K::Str(_, id) => mix(u64::from(id), 1),
            K::Num(0, n) => mix((n * 1e11).round().to_bits(), 2),
            K::Null => 3,
            K::Bool(b) => 4 + u64::from(b),
            _ => self.hash_slow(v),
        }
    }

    #[inline(never)]
    fn hash_slow(&self, v: V) -> u64 {
        match v.k() {
            K::Num(u, n) => match (u < UNIT_COMPLEX).then(|| self.unit_scale(u)).flatten() {
                Some((d, scale)) => mix((n * scale * 1e11).round().to_bits(), 10 + u64::from(d)),
                // Complex units compare by value; let equality tell them apart.
                None if u >= UNIT_COMPLEX => 9,
                None => mix((n * 1e11).round().to_bits(), 100 + u64::from(u)),
            },
            K::Slash(s) => self.hash(self.unslash_id(s)),
            K::Color(c) => {
                // Rounded coarsely: conversions between spaces are not exact.
                let rgb = self.colors[c as usize].rgb();
                rgb.iter().fold(20, |h, c| mix(h, c.round() as i64 as u64))
            }
            K::List(l) => {
                let l = self.lists[l as usize];
                l.items().iter().fold(30 + u64::from(l.len), |h, &v| mix(h, self.hash(v)))
            }
            K::Map(m) => {
                let m = self.maps[m as usize];
                if m.len == 0 {
                    return 30;
                }
                m.entries().iter().fold(31, |h, e| h.wrapping_add(mix(e.hash, self.hash(e.value))))
            }
            K::Func(f) => mix(u64::from(f), 40),
            K::Mixin(f) => mix(u64::from(f), 41),
            _ => 50,
        }
    }

    #[inline]
    pub fn unslash(&self, v: V) -> V {
        match v.k() {
            K::Slash(s) => self.unslash_id(s),
            _ => v,
        }
    }

    fn unslash_id(&self, s: u32) -> V {
        let s = &self.slashes[s as usize];
        V::Num(s.unit, s.n)
    }

    /// Equal colors get the same id, so that a function called again with an
    /// equal color is found to have run before.
    pub fn color(&mut self, c: Color) -> V {
        if cfg!(feature = "no-color-ids") {
            self.colors.push(c);
            return V::Color(self.colors.len() as u32 - 1);
        }
        let bits = |c: &Color| {
            let [x, y, z] = c.ch.map(f64::to_bits);
            [x, y, z, c.alpha.to_bits(), (c.space as u64) << 32 | u64::from(c.format)]
        };
        let new = bits(&c);
        let hash = new.iter().fold(0, |h, &b| mix(h ^ b, 13));
        if (self.colors.len() + 1) * 2 > self.color_table.len() {
            let size = (self.color_table.len() * 2).max(1024);
            self.color_table = vec![NONE; size];
            for (i, c) in self.colors.iter().enumerate() {
                let mut at = bits(c).iter().fold(0, |h, &b| mix(h ^ b, 13)) as usize & (size - 1);
                while self.color_table[at] != NONE {
                    at = (at + 1) & (size - 1);
                }
                self.color_table[at] = i as u32;
            }
        }
        let mask = self.color_table.len() - 1;
        let mut at = hash as usize & mask;
        loop {
            let id = self.color_table[at];
            if id == NONE {
                self.color_table[at] = self.colors.len() as u32;
                self.colors.push(c);
                return V::Color(self.colors.len() as u32 - 1);
            }
            if bits(&self.colors[id as usize]) == new {
                return V::Color(id);
            }
            at = (at + 1) & mask;
        }
    }

    pub fn str(&mut self, quoted: bool, s: &str) -> V {
        V::Str(quoted, self.strs.intern(s))
    }

    // ---- text -----------------------------------------------------------

    pub fn is_blank(&self, v: V) -> bool {
        match v.k() {
            K::Null => true,
            K::Str(false, 0) => true,
            K::List(l) => {
                let l = self.lists[l as usize];
                !l.brackets && l.items().iter().all(|&v| self.is_blank(v))
            }
            _ => false,
        }
    }

    pub fn inspect(&self, v: V) -> String {
        let mut out = Vec::new();
        match self.write(&mut out, v, true, true) {
            Ok(()) => String::from_utf8_lossy(&out).into_owned(),
            Err(e) => e.message,
        }
    }

    /// Writes a value as CSS, or as Sass source with `inspect`.
    pub fn write(&self, out: &mut Vec<u8>, v: V, inspect: bool, quote: bool) -> R<()> {
        match v.k() {
            K::Num(u, n) if u < UNIT_COMPLEX && n.is_finite() => {
                if inspect { write_exact(out, n) } else { write_f64(out, n) }
                put(out, self.strs.get(u).as_bytes());
            }
            K::Str(quoted, id) => {
                let s = self.strs.get(id);
                if quoted && quote {
                    write_quoted(out, s);
                } else {
                    write_unquoted(out, s);
                }
            }
            K::Color(c) => {
                let color = &self.colors[c as usize];
                if color.ch.iter().chain([&color.alpha]).any(|n| !n.is_finite()) {
                    return unsupported("a color with an infinite channel");
                }
                self.write_color(out, c, inspect);
            }
            K::Null | K::Undef => {
                if inspect {
                    put(out, b"null");
                }
            }
            K::Bool(b) => out.extend_from_slice(if b { b"true" } else { b"false" }),
            K::Num(u, n) => {
                put(out, b"calc(");
                self.write_calc_num(out, u, n, inspect)?;
                out.push(b')');
            }
            K::Slash(s) => {
                let s = &self.slashes[s as usize];
                self.write(out, s.left, inspect, quote)?;
                out.push(b'/');
                self.write(out, s.right, inspect, quote)?;
            }
            K::List(l) => return self.write_list(out, self.lists[l as usize], inspect, quote),
            K::Map(m) => {
                if !inspect {
                    return error(format!("{} isn't a valid CSS value.", self.inspect(v)));
                }
                out.push(b'(');
                for (i, e) in self.maps[m as usize].entries().iter().enumerate() {
                    if i > 0 {
                        put(out, b", ");
                    }
                    self.write_map_part(out, e.key)?;
                    put(out, b": ");
                    self.write_map_part(out, e.value)?;
                }
                out.push(b')');
            }
            K::Calc(c) => {
                let calc = &self.calcs[c as usize];
                put(out, self.strs.get(calc.name).as_bytes());
                out.push(b'(');
                for (i, &arg) in calc.args.iter().enumerate() {
                    if i > 0 {
                        put(out, b", ");
                    }
                    self.write_calc_arg(out, arg, inspect)?;
                }
                out.push(b')');
            }
            K::CalcOp(_) => self.write_calc_arg(out, v, inspect)?,
            K::Func(f) => {
                if !inspect {
                    return error(format!("{} isn't a valid CSS value.", self.inspect(v)));
                }
                put(out, b"get-function(");
                write_quoted(out, self.function_name(f));
                out.push(b')');
            }
            K::Mixin(_) => return unsupported("writing a mixin reference"),
        }
        Ok(())
    }

    fn write_map_part(&self, out: &mut Vec<u8>, v: V) -> R<()> {
        let parens = match v.k() {
            K::List(l) => {
                let l = self.lists[l as usize];
                l.sep == Sep::Comma && !l.brackets
            }
            _ => false,
        };
        if parens {
            out.push(b'(');
        }
        self.write(out, v, true, true)?;
        if parens {
            out.push(b')');
        }
        Ok(())
    }

    fn write_list(&self, out: &mut Vec<u8>, list: List, inspect: bool, quote: bool) -> R<()> {
        if list.brackets {
            out.push(b'[');
        } else if list.len == 0 {
            if !inspect {
                return error("() isn't a valid CSS value.");
            }
            put(out, b"()");
            return Ok(());
        }
        let singleton = inspect && list.len == 1 && matches!(list.sep, Sep::Comma | Sep::Slash);
        if singleton && !list.brackets {
            out.push(b'(');
        }
        let sep: &[u8] = match list.sep {
            Sep::Comma => b", ",
            Sep::Slash => b" / ",
            _ => b" ",
        };
        let mut first = true;
        for &item in list.items() {
            if !inspect && self.is_blank(item) {
                continue;
            }
            if !first {
                put(out, sep);
            }
            first = false;
            let parens = inspect && self.needs_parens(list.sep, item);
            if parens {
                out.push(b'(');
            }
            self.write(out, item, inspect, quote)?;
            if parens {
                out.push(b')');
            }
        }
        if singleton {
            out.push(if list.sep == Sep::Comma { b',' } else { b'/' });
            if !list.brackets {
                out.push(b')');
            }
        }
        if list.brackets {
            out.push(b']');
        }
        Ok(())
    }

    fn needs_parens(&self, outer: Sep, v: V) -> bool {
        let K::List(l) = v.k() else { return false };
        let l = self.lists[l as usize];
        if l.len < 2 || l.brackets {
            return false;
        }
        match outer {
            Sep::Comma => l.sep == Sep::Comma,
            Sep::Slash => matches!(l.sep, Sep::Comma | Sep::Slash),
            _ => l.sep != Sep::Undecided,
        }
    }
}

/// Printable ASCII only, so it can be written as it is.
#[inline]
pub fn plain_text(s: &[u8]) -> bool {
    const ONES: u64 = 0x0101_0101_0101_0101;
    let odd = |x: u64| (x | x.wrapping_sub(0x20 * ONES)) & (0x80 * ONES) != 0;
    let mut i = 0;
    while let Some(word) = s.get(i..i + 8) {
        if odd(u64::from_le_bytes(word.try_into().unwrap())) {
            return false;
        }
        i += 8;
    }
    s[i..].iter().all(|b| (b' '..0x80).contains(b))
}

pub fn write_unquoted(out: &mut Vec<u8>, s: &str) {
    // Private-use characters need escapes; newlines collapse to a space.
    if plain_text(s.as_bytes()) {
        put(out, s.as_bytes());
        return;
    }
    let mut after_newline = false;
    for c in s.chars() {
        match c {
            '\n' => {
                out.push(b' ');
                after_newline = true;
            }
            ' ' if after_newline => {}
            _ => {
                if is_private_use(c) {
                    put(out, format!("\\{:x}", c as u32).as_bytes());
                } else {
                    put(out, c.encode_utf8(&mut [0; 4]).as_bytes());
                }
                after_newline = false;
            }
        }
    }
}

fn is_private_use(c: char) -> bool {
    matches!(c as u32, 0xe000..=0xf8ff | 0xf0000..=0xffffd | 0x100000..=0x10fffd)
}

pub fn write_quoted(out: &mut Vec<u8>, s: &str) {
    let plain = s.bytes().all(|b| b >= b' ' && b != b'"' && b != b'\\' && b != 0x7f && b < 0xee);
    if plain {
        out.push(b'"');
        put(out, s.as_bytes());
        out.push(b'"');
        return;
    }
    let has_double = s.contains('"');
    let quote = if has_double && !s.contains('\'') { '\'' } else { '"' };
    out.push(quote as u8);
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\t' => out.push(b'\t'),
            _ if (c as u32) < 0x20 || c as u32 == 0x7f || is_private_use(c) => {
                put(out, format!("\\{:x}", c as u32).as_bytes());
                if chars.peek().is_some_and(|&n| n.is_ascii_hexdigit() || n == ' ' || n == '\t') {
                    out.push(b' ');
                }
            }
            _ => {
                if c == '\\' || c == quote {
                    out.push(b'\\');
                }
                put(out, c.encode_utf8(&mut [0; 4]).as_bytes());
            }
        }
    }
    out.push(quote as u8);
}
