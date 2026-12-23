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

const TYPES: [&str; 12] =
    ["null", "bool", "number", "string", "color", "arglist", "list", "map", "calculation", "function", "mixin", "module"];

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
    /// Text id to the id with `-` for `_`, by which Sass finds names.
    symbols: Col<u32>,
    /// Text id to index in `color::NAMES`, or 255. Their ids come early.
    color_ids: [u8; 512],
    /// Text ids of `TYPES`.
    type_ids: [u32; 12],
    lists: Vec<List>,
    maps: Vec<Map>,
    pub(super) colors: Vec<Color>,
    /// Color ids by hash, for finding an equal color.
    color_table: Vec<u32>,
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
            symbols: Col::new(NONE),
            color_ids: [255; 512],
            type_ids: [0; 12],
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
        for (i, (name, _)) in color::NAMES.iter().enumerate() {
            values.color_ids[strs.intern_static(name) as usize] = i as u8;
        }
        values.type_ids = TYPES.map(|name| strs.intern_static(name));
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
        let known = self.symbols.get(id);
        if known != NONE {
            return known;
        }
        let sym = self.symbol_of(id);
        self.symbols.set(id, sym);
        sym
    }

    /// `symbol` for a text that is not a name in the source.
    pub fn symbol_of(&mut self, id: u32) -> u32 {
        let name = self.strs.get(id);
        if name.contains('_') { self.strs.intern(&name.replace('_', "-")) } else { id }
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

    fn buffer<T>(&self, capacity: usize) -> *mut T {
        let head = std::mem::size_of::<Header>();
        let ptr = self.strs.alloc(head + capacity * std::mem::size_of::<T>(), 8);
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
        // Finding the places of all entries only pays off for many of `other`.
        let mut places = Places::for_len(if other.len() < 8 { 0 } else { map.len as usize + other.len() });
        places.add_all(map.entries());
        for e in other {
            match places.find(self, out.entries(), e.key, e.hash) {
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

    // ---- calculations ---------------------------------------------------

    pub fn new_calc(&mut self, name: u32, args: &[V]) -> V {
        let ptr = self.strs.alloc(std::mem::size_of_val(args), 8).cast::<V>();
        // SAFETY: freshly allocated for exactly these items.
        let kept: &'a [V] = unsafe {
            std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len());
            std::slice::from_raw_parts(ptr, args.len())
        };
        self.calcs.push(Calc { name, args: kept });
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
        (d1 == d2).then(|| s2 / s1)
    }

    /// Whether two numbers can be compared or added.
    pub fn unit_compatible(&self, a: u32, b: u32) -> bool {
        a == b || a == 0 || b == 0 || self.unit_factor(a, b).is_some()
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
            (K::Color(a), K::Color(b)) => a == b || self.colors[a as usize].equals(&self.colors[b as usize]),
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
            K::Null => 3,
            K::Bool(b) => 4 + u64::from(b),
            _ => self.hash_slow(v),
        }
    }

    #[inline(never)]
    fn hash_slow(&self, v: V) -> u64 {
        match v.k() {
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
            K::Color(c) => {
                let c = &self.colors[c as usize];
                if !c.space.is_legacy() {
                    return c.ch.iter().fold(21, |h, c| mix(h, (c * 1e11).round().to_bits()));
                }
                // Rounded coarsely: conversions between spaces are not exact.
                c.to(color::Space::Rgb).ch.iter().fold(20, |h, c| mix(h, c.round() as i64 as u64))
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
            K::Module(_, id) => mix(u64::from(id), 42),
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
            [x, y, z, c.alpha.to_bits(), (c.space as u64) << 40 | u64::from(c.missing) << 32 | u64::from(c.format)]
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

    /// The color an unquoted word names, printed as written.
    pub fn named_color(&mut self, id: u32) -> Option<V> {
        let known = self.color_ids.get(id as usize).copied().unwrap_or(255);
        let (rgb, alpha) = if known != 255 {
            (color::NAMES[known as usize].1, 1.0)
        } else {
            let text = self.strs.get(id);
            if text.len() > 20 || !text.bytes().any(|b| b.is_ascii_uppercase()) && text != "transparent" {
                return None;
            }
            let lower = text.to_ascii_lowercase();
            if lower == "transparent" {
                (0, 0.0)
            } else {
                (color::named(&lower)?, 1.0)
            }
        };
        let mut c = Color::from_hex(rgb, alpha);
        c.format = id;
        Some(self.color(c))
    }

    /// The text id of the name of its type.
    pub fn type_name(&self, v: V) -> u32 {
        self.type_ids[match v.k() {
            K::Undef | K::Null => 0,
            K::Bool(_) => 1,
            K::Num(..) | K::Slash(_) => 2,
            K::Str(..) => 3,
            K::Color(_) => 4,
            K::List(l) if self.list_at(l).is_args() => 5,
            K::List(_) => 6,
            K::Map(_) => 7,
            K::Calc(_) | K::CalcOp(_) => 8,
            K::Func(_) => 9,
            K::Mixin(_) => 10,
            K::Module(..) => 11,
        }]
    }
}

/// Where the keys of a map that is being made are. A short map has no table:
/// looking at every entry is faster.
pub(super) struct Places {
    /// Per place its index plus one, or 0. The length is a power of two.
    table: Vec<u32>,
}

impl Places {
    /// For a map that gets at most `len` entries.
    pub(super) fn for_len(len: usize) -> Self {
        Places { table: if len <= 16 { Vec::new() } else { vec![0; (len * 2).next_power_of_two()] } }
    }

    pub(super) fn find(&self, v: &Values, entries: &[MapEntry], key: V, hash: u64) -> Option<usize> {
        let same = |e: &MapEntry| e.hash == hash && v.eq(e.key, key);
        if self.table.is_empty() {
            return entries.iter().position(same);
        }
        let mut at = self.start(hash);
        while self.table[at] != 0 {
            let index = self.table[at] as usize - 1;
            if same(&entries[index]) {
                return Some(index);
            }
            at = (at + 1) & (self.table.len() - 1);
        }
        None
    }

    /// Adds the last of these entries.
    pub(super) fn add(&mut self, entries: &[MapEntry]) {
        if !self.table.is_empty() {
            let mut at = self.start(entries[entries.len() - 1].hash);
            while self.table[at] != 0 {
                at = (at + 1) & (self.table.len() - 1);
            }
            self.table[at] = entries.len() as u32;
        }
    }

    fn add_all(&mut self, entries: &[MapEntry]) {
        if !self.table.is_empty() {
            (1..=entries.len()).for_each(|end| self.add(&entries[..end]));
        }
    }

    fn start(&self, hash: u64) -> usize {
        mix(hash, 0) as usize & (self.table.len() - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use color::{Space, MISSING};

    #[test]
    fn equal_colors_share_an_id() {
        let bump = Bump::new();
        let mut values = Values::new(&bump, std::iter::empty());
        let mut id = |missing| values.color(Color::new(Space::Oklab, [0.5, 0.0, 0.0], missing, 1.0));
        let (zero, again, none, other) = (id(0), id(0), id(MISSING[1]), id(MISSING[2]));
        assert!(zero == again && zero != none && none != other);
    }
}
