//! Values: two words and `Copy`. Lists, maps and colors live in side tables.

use super::base::*;
use super::color::{self, Color};
use super::deprecated::Deprecation;
use super::number::*;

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
    /// The text id of the namespace it goes by, or `NONE`, and its number. That
    /// of a built-in one is a place in `sass_modules` with `MEMBER`.
    Module(u32, u32),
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

macro_rules! ids {
    ($($kind:ident $tag:literal)*) => {
        $(#[inline(always)]
        pub const fn $kind(id: u32) -> V {
            V::new($tag, false, id)
        })*
    };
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
    ids! { Slash 4 Color 6 List 7 Map 8 Calc 9 CalcOp 10 Func 11 Mixin 12 }

    #[inline(always)]
    pub const fn Str(quoted: bool, id: u32) -> V {
        V::new(5, quoted, id)
    }
    #[inline(always)]
    pub const fn Module(name: u32, id: u32) -> V {
        V { bits: name as u64, ..V::new(13, false, id) }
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
            12 => K::Mixin(id),
            _ => K::Module(self.bits as u32, id),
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

/// Same sharing scheme as `List`.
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

/// Text id of `%`. That of the empty text is 0.
pub const PERCENT: u32 = 1;
/// Text id of the first name that `Values::new` is given.
pub const FIRST_NAME: u32 = 2;

/// Tags in a function slot and in `V::Func`; no tag means a callable id.
pub const BUILTIN: u32 = 1 << 31;
pub const PLAIN: u32 = 1 << 30;
/// A function of a built-in module, which `sass_modules` numbers.
pub const MEMBER: u32 = 1 << 29;

/// Every value of a compile, with the text it is made of. Knows nothing of the
/// program that computes with them.
pub struct Values<'a> {
    pub(super) strs: Strs<'a>,
    /// Text id of each color name to its color.
    color_names: Table<u32, u32>,
    lists: Vec<List>,
    maps: Vec<Map>,
    pub(super) colors: Vec<Color>,
    /// Color ids by everything a color is made of.
    color_ids: Table<[u64; 5], u32>,
    pub(super) slashes: Vec<SlashNum>,
    pub(super) calcs: Vec<Calc<'a>>,
    pub(super) calc_ops: Vec<CalcOp>,
    units: Vec<ComplexUnit>,
    /// Names of user functions and mixins, by callable id.
    pub(super) callable_names: Vec<u32>,
    /// Text under construction. Users append and cut back to where they began.
    pub(super) scratch: Vec<u8>,
    /// Keyword arguments that something looked at. Others are an error.
    pub keywords_read: Vec<u32>,
    /// What `unique-id()` returned last, as a number.
    pub(super) last_id: u64,
    /// Whether anyone wants to know about warnings.
    pub tell: bool,
    /// What the built-in function that runs had to say so far.
    pub said: Vec<(Option<Deprecation>, String)>,
    /// It was called by its global name.
    pub global: bool,
}

impl<'a> Values<'a> {
    /// `first` are the names that get the first ids, from `FIRST_NAME` on.
    pub fn new(bump: &'a Bump, first: impl Iterator<Item = &'static str>) -> Self {
        let mut values = Values {
            strs: Strs::new(bump),
            color_names: Table::default(),
            lists: Vec::new(),
            maps: Vec::new(),
            colors: Vec::new(),
            color_ids: Table::default(),
            slashes: Vec::new(),
            calcs: Vec::new(),
            calc_ops: Vec::new(),
            units: Vec::new(),
            callable_names: Vec::new(),
            scratch: Vec::new(),
            keywords_read: Vec::new(),
            last_id: 0,
            tell: false,
            said: Vec::new(),
            global: false,
        };
        let strs = &mut values.strs;
        strs.intern_static("");
        strs.intern_static("%");
        first.for_each(|name| {
            strs.intern_static(name);
        });
        values.color_names = color::NAMES.iter().map(|&(name, rgb)| (strs.intern_static(name), rgb)).collect();
        values
    }

    // ---- text -----------------------------------------------------------

    #[inline]
    pub fn text(&self, id: u32) -> &'a str {
        self.strs.get(id)
    }

    #[inline]
    pub fn intern(&mut self, s: &str) -> u32 {
        self.strs.intern(s)
    }

    /// Interns text that already lives as long as the compile.
    #[inline]
    pub fn intern_static(&mut self, s: &'a str) -> u32 {
        self.strs.intern_static(s)
    }

    /// The id variables, functions and mixins go by: `_` and `-` are equal.
    #[inline]
    pub fn symbol(&mut self, name: &'a str) -> u32 {
        let id = self.strs.intern_static(name);
        self.symbol_of(id)
    }

    /// `symbol` for a text that has an id.
    #[inline]
    pub fn symbol_of(&mut self, id: u32) -> u32 {
        let name = self.strs.get(id);
        if find_byte(b'_', name.as_bytes()) < name.len() { self.strs.intern(&name.replace('_', "-")) } else { id }
    }

    /// Gives the user function or mixin with the next id its name.
    pub fn name_callable(&mut self, name: u32) {
        self.callable_names.push(name);
    }

    /// The value of a division that remembers its operands.
    #[inline(always)]
    pub fn slash(&mut self, slash: SlashNum) -> V {
        self.slashes.push(slash);
        V::Slash(self.slashes.len() as u32 - 1)
    }

    /// What it was divided from.
    pub fn slash_parts(&self, id: u32) -> (V, V) {
        let s = &self.slashes[id as usize];
        (s.left, s.right)
    }

    // ---- lists and maps -------------------------------------------------

    #[inline]
    pub fn list_at(&self, id: u32) -> List {
        self.lists[id as usize]
    }

    pub fn color_at(&self, id: u32) -> Color {
        self.colors[id as usize]
    }

    #[inline]
    pub fn map_at(&self, id: u32) -> Map {
        self.maps[id as usize]
    }

    /// Returns a pointer to `items` plus `extra`, growing in place if nobody
    /// has appended to this buffer past `len`.
    fn grown<T: Copy>(&self, ptr: *mut T, len: u32, extra: &[T]) -> *mut T {
        // SAFETY: unless `len` is 0, `ptr` came from here, so a header precedes
        // it. Slots at and after `used` are unreachable from every existing view.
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
            let capacity = (total * 2).max(4);
            let size = std::mem::size_of::<Header>() + capacity * std::mem::size_of::<T>();
            let head = self.strs.alloc(size, 8).cast::<Header>();
            head.write(Header { used: total as u32, capacity: capacity as u32 });
            let new = head.add(1).cast::<T>();
            std::ptr::copy_nonoverlapping(ptr, new, len as usize);
            std::ptr::copy_nonoverlapping(extra.as_ptr(), new.add(len as usize), extra.len());
            new
        }
    }

    pub fn list(&mut self, items: &[V], sep: Sep, brackets: bool) -> V {
        self.arg_list(items, sep, brackets, NONE)
    }

    pub fn arg_list(&mut self, items: &[V], sep: Sep, brackets: bool, keywords: u32) -> V {
        let ptr = self.grown(std::ptr::NonNull::dangling().as_ptr(), 0, items);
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
        // Finding the places of all entries only pays off for many of `other`.
        let mut places = Places::for_len(if other.len() < 8 { 0 } else { map.len as usize + other.len() });
        places.add_all(map.entries());
        for e in other {
            match places.find(self, out.entries(), e.key, e.hash) {
                Some(at) => {
                    if !owned {
                        out.ptr = self.grown(std::ptr::NonNull::dangling().as_ptr(), 0, out.entries());
                        owned = true;
                    }
                    // SAFETY: `out` was copied above and is not shared yet.
                    unsafe { (*out.ptr.add(at)).value = e.value };
                }
                None => {
                    out.ptr = self.grown(out.ptr, out.len, &[*e]);
                    out.len += 1;
                    places.add(out.entries());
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
                let pairs: Vec<V> =
                    map.entries().iter().map(|e| self.list(&[e.key, e.value], Sep::Space, false)).collect();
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

    // ---- calculations ---------------------------------------------------

    pub fn new_calc(&mut self, name: u32, args: &[V]) -> V {
        let args = self.temp_list(args, Sep::Comma).items();
        self.calcs.push(Calc { name, args });
        V::Calc(self.calcs.len() as u32 - 1)
    }

    /// The name and the arguments of a calculation.
    pub fn calc_at(&self, id: u32) -> (&'a str, &'a [V]) {
        let Calc { name, args } = self.calcs[id as usize];
        (self.text(name), args)
    }

    pub fn calc_op_at(&self, id: u32) -> CalcOp {
        self.calc_ops[id as usize]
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

    /// The dimension, and how many of the unit are as much as one of the
    /// largest one. The quotients of these are exactly the factors of Dart Sass.
    fn unit_scale(&self, unit: u32) -> Option<(u8, f64)> {
        use std::f64::consts::PI;
        Some(match self.strs.get(unit) {
            "px" => (0, 96.0),
            "in" => (0, 1.0),
            "cm" => (0, 2.54),
            "mm" => (0, 25.4),
            "q" | "Q" => (0, 101.6),
            "pt" => (0, 72.0),
            "pc" => (0, 6.0),
            "deg" => (1, 360.0),
            "grad" => (1, 400.0),
            "rad" => (1, 2.0 * PI),
            "turn" => (1, 1.0),
            "s" => (2, 1.0),
            "ms" => (2, 1000.0),
            "Hz" => (3, 1000.0),
            "kHz" => (3, 1.0),
            "dpi" => (4, 1.0),
            "dpcm" => (4, 1.0 / 2.54),
            "dppx" => (4, 1.0 / 96.0),
            _ => return None,
        })
    }

    /// Factor that converts a number in `from` to `to`, if they are the same
    /// kind of simple unit.
    pub fn unit_factor(&self, from: u32, to: u32) -> Option<f64> {
        if from == to {
            return Some(1.0);
        }
        if from >= UNIT_COMPLEX || to >= UNIT_COMPLEX {
            let (f, t) = (self.unit_parts(from), self.unit_parts(to));
            if f.num.len() != t.num.len() || f.den.len() != t.den.len() {
                return None;
            }
            let mut factor = 1.0;
            for (from, mut to, invert) in [(f.num, t.num, false), (f.den, t.den, true)] {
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
        (d1 == d2).then(|| s2 / s1)
    }

    /// Whether two numbers can be compared or added.
    pub fn unit_compatible(&self, a: u32, b: u32) -> bool {
        a == 0 || b == 0 || self.unit_factor(a, b).is_some()
    }

    /// Writes a simple unit behind a number, whose exponent it must not be.
    pub fn write_unit(&self, out: &mut Vec<u8>, unit: u32) {
        let name = self.strs.get(unit).as_bytes();
        match name {
            [b'e' | b'E', b'0'..=b'9', ..] | [b'e' | b'E', b'-', b'0'..=b'9', ..] => {
                put(out, b"\\65 ");
                put(out, &name[1..]);
            }
            _ => put(out, name),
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
            (K::Num(u1, a), K::Num(u2, b)) => self.unit_factor(u1, u2).is_some_and(|f| fuzzy_eq(a * f, b)),
            (K::Null, K::Null) => true,
            (K::Bool(a), K::Bool(b)) => a == b,
            (K::Slash(s), _) => self.eq(self.unslash_id(s), b),
            (_, K::Slash(s)) => self.eq(a, self.unslash_id(s)),
            (K::Color(a), K::Color(b)) => self.colors[a as usize].equals(&self.colors[b as usize]),
            (K::List(a), K::List(b)) => {
                let (x, y) = (self.lists[a as usize], self.lists[b as usize]);
                x.len == y.len
                    && x.sep == y.sep
                    && x.brackets == y.brackets
                    && x.items().iter().zip(y.items()).all(|(&a, &b)| self.eq(a, b))
            }
            (K::Map(a), K::Map(b)) => {
                let (x, y) = (self.maps[a as usize], self.maps[b as usize]);
                x.len == y.len
                    && x.entries().iter().all(|e| {
                        self.map_find_hashed(y, e.key, e.hash).is_some_and(|at| self.eq(y.entries()[at].value, e.value))
                    })
            }
            (K::Map(m), K::List(l)) | (K::List(l), K::Map(m)) => {
                self.maps[m as usize].len == 0 && self.lists[l as usize].len == 0
            }
            (K::Calc(a), K::Calc(b)) => {
                let (x, y) = (&self.calcs[a as usize], &self.calcs[b as usize]);
                x.name == y.name
                    && x.args.len() == y.args.len()
                    && x.args.iter().zip(y.args).all(|(&a, &b)| self.eq(a, b))
            }
            (K::CalcOp(a), K::CalcOp(b)) => {
                let (x, y) = (self.calc_ops[a as usize], self.calc_ops[b as usize]);
                x.op == y.op && self.eq(x.left, y.left) && self.eq(x.right, y.right)
            }
            (K::Func(a), K::Func(b)) | (K::Mixin(a), K::Mixin(b)) | (K::Module(_, a), K::Module(_, b)) => a == b,
            _ => false,
        }
    }

    /// Equal values have equal hashes.
    #[inline]
    pub fn hash(&self, v: V) -> u64 {
        match v.k() {
            K::Str(_, id) => mix(u64::from(id), 1),
            K::Num(0, n) => mix((n * 1e11).round().to_bits(), 2),
            K::Num(u, n) => match (u < UNIT_COMPLEX).then(|| self.unit_scale(u)).flatten() {
                Some((d, scale)) => {
                    // In the unit that Dart Sass takes, since it rounds: in, deg, s, Hz or dpi.
                    let base = [1.0, 360.0, 1.0, 1000.0, 1.0][d as usize];
                    mix((n * (base / scale) * 1e11).round().to_bits(), 10 + u64::from(d))
                }
                // Complex units compare by value; let equality tell them apart.
                None if u >= UNIT_COMPLEX => 9,
                None => mix((n * 1e11).round().to_bits(), 100 + u64::from(u)),
            },
            K::Slash(s) => self.hash(self.unslash_id(s)),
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
        let [x, y, z] = c.ch.map(f64::to_bits);
        let kind = (c.space as u64) << 40 | u64::from(c.missing) << 32 | u64::from(c.format);
        let id = *self.color_ids.entry([x, y, z, c.alpha.to_bits(), kind]).or_insert_with(|| {
            self.colors.push(c);
            self.colors.len() as u32 - 1
        });
        V::Color(id)
    }

    pub fn str(&mut self, quoted: bool, s: &str) -> V {
        V::Str(quoted, self.strs.intern(s))
    }

    /// The color an unquoted word names, printed as written.
    pub fn named_color(&mut self, id: u32) -> Option<V> {
        let text = self.strs.get(id);
        let rgb = match self.color_names.get(&id) {
            Some(&rgb) => rgb,
            None if !text.bytes().any(|b| b.is_ascii_uppercase()) => return None,
            None => color::named(&text.to_ascii_lowercase())?,
        };
        let mut c = Color::from_hex(rgb, if text.eq_ignore_ascii_case("transparent") { 0.0 } else { 1.0 });
        c.format = id;
        Some(self.color(c))
    }

    /// The text id of the name of its type.
    pub fn type_name(&mut self, v: V) -> u32 {
        self.strs.intern_static(match v.k() {
            K::Undef | K::Null => "null",
            K::Bool(_) => "bool",
            K::Num(..) | K::Slash(_) => "number",
            K::Str(..) => "string",
            K::Color(_) => "color",
            K::List(l) if self.list_at(l).is_args() => "arglist",
            K::List(_) => "list",
            K::Map(_) => "map",
            K::Calc(_) | K::CalcOp(_) => "calculation",
            K::Func(_) => "function",
            K::Mixin(_) => "mixin",
            K::Module(..) => "module",
        })
    }
}

/// Where the keys of a map that is being made are, by their hashes. A short map
/// has no table: looking at every entry is faster.
pub(super) struct Places(Option<Table<u64, usize>>);

impl Places {
    /// For a map that gets at most `len` entries.
    pub(super) fn for_len(len: usize) -> Self {
        Places((len > 16).then(|| Table::with_capacity_and_hasher(len, Default::default())))
    }

    pub(super) fn find(&self, v: &Values, entries: &[MapEntry], key: V, hash: u64) -> Option<usize> {
        let same = |e: &MapEntry| e.hash == hash && v.eq(e.key, key);
        let first = match &self.0 {
            Some(table) => *table.get(&hash)?,
            None => 0,
        };
        entries[first..].iter().position(same).map(|at| first + at)
    }

    /// Adds the last of these entries.
    pub(super) fn add(&mut self, entries: &[MapEntry]) {
        if let Some(table) = &mut self.0 {
            table.entry(entries[entries.len() - 1].hash).or_insert(entries.len() - 1);
        }
    }

    fn add_all(&mut self, entries: &[MapEntry]) {
        (1..=entries.len()).for_each(|end| self.add(&entries[..end]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use color::{MISSING, Space};

    #[test]
    fn equal_colors_share_an_id() {
        let bump = Bump::default();
        let mut values = Values::new(&bump, std::iter::empty());
        let mut id = |missing| values.color(Color::new(Space::Oklab, [0.5, 0.0, 0.0], missing, 1.0));
        let (zero, again, none, other) = (id(0), id(0), id(MISSING[1]), id(MISSING[2]));
        assert!(zero == again && zero != none && none != other);
    }
}
