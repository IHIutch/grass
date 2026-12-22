// A small Sass compiler, written with one design in several languages.
// Values are 16 bytes and copied freely. Everything else lives in flat arrays
// and is named by its index. Anything unsupported is an error, never a guess.
use std::ops::{Index, IndexMut};
use std::time::Instant;

pub struct A<T>(Vec<T>);
impl<T> A<T> {
    fn new() -> Self { A(Vec::new()) }
    #[inline(always)] fn n(&self) -> u32 { self.0.len() as u32 }
    #[inline(always)] fn push(&mut self, t: T) { self.0.push(t) }
}
impl<T> Index<u32> for A<T> {
    type Output = T;
    #[inline(always)]
    fn index(&self, i: u32) -> &T {
        #[cfg(unchecked)] unsafe { self.0.get_unchecked(i as usize) }
        #[cfg(not(unchecked))] &self.0[i as usize]
    }
}
impl<T> IndexMut<u32> for A<T> {
    #[inline(always)]
    fn index_mut(&mut self, i: u32) -> &mut T {
        #[cfg(unchecked)] unsafe { self.0.get_unchecked_mut(i as usize) }
        #[cfg(not(unchecked))] &mut self.0[i as usize]
    }
}

const NONE: u32 = u32::MAX;
type R<T> = Result<T, Box<String>>;
#[cold] #[inline(never)]
fn err<T>(m: &str) -> R<T> { Err(Box::new(m.to_owned())) }

#[derive(Clone, Copy, PartialEq)] #[repr(u8)]
enum T { Undef, Null, Bool, Num, Str, List, Map }
/// The type, the quote flag and the text, list or map number, in one word; then a number's bits.
/// Two whole words, so a value stays in registers.
#[derive(Clone, Copy)]
struct V { head: u64, bits: u64 }
/// A V or an error, in the two registers a function can return.
struct Packed(u64, u64);
const FAILED: u64 = 7;
#[inline(always)] fn pack(r: R<V>) -> Packed { match r { Ok(v) => Packed(v.head, v.bits), Err(e) => Packed(FAILED, Box::into_raw(e) as u64) } }
#[inline(always)] fn unpack(r: Packed) -> R<V> { if r.0 == FAILED { Err(unsafe { Box::from_raw(r.1 as *mut String) }) } else { Ok(V { head: r.0, bits: r.1 }) } }
impl V {
    #[inline(always)] const fn new(t: T, flag: u8, aux: u32, bits: u64) -> V { V { head: t as u64 | (flag as u64) << 8 | (aux as u64) << 32, bits } }
    #[inline(always)] fn t(self) -> T { unsafe { std::mem::transmute(self.head as u8) } }
    #[inline(always)] fn flag(self) -> u8 { (self.head >> 8) as u8 }
    #[inline(always)] fn aux(self) -> u32 { (self.head >> 32) as u32 }
    #[inline(always)] fn num(n: f64, unit: u32) -> V { V::new(T::Num, 0, unit, n.to_bits()) }
    #[inline(always)] fn str(id: u32, quoted: bool) -> V { V::new(T::Str, quoted as u8, id, 0) }
    #[inline(always)] fn bool(b: bool) -> V { V::new(T::Bool, 0, 0, b as u64) }
    #[inline(always)] fn list(i: u32) -> V { V::new(T::List, 0, i, 0) }
    #[inline(always)] fn map(i: u32) -> V { V::new(T::Map, 0, i, 0) }
    #[inline(always)] fn f(self) -> f64 { f64::from_bits(self.bits) }
    #[inline(always)] fn truthy(self) -> bool { !(self.t() == T::Null || self.t() == T::Bool && self.bits == 0) }
}
const NULL: V = V::new(T::Null, 0, 0, 0);
const UNDEF: V = V::new(T::Undef, 0, 0, 0);

const UNDECIDED: u8 = 0; const SPACE: u8 = 1; const COMMA: u8 = 2;
#[derive(Clone, Copy)] struct List { start: u32, len: u32, sep: u8 }
#[derive(Clone, Copy)] struct Map { start: u32, len: u32 }
#[derive(Clone, Copy)] struct Ent { hash: u64, k: V, v: V }

#[derive(Clone, Copy, PartialEq)] #[repr(u8)]
enum E { Lit, Local, Global, And, Or, Not, Neg, Bin, If, Call, Builtin, List, Map, Interp }
#[derive(Clone, Copy)] struct Expr { k: E, f: u8, a: u32, b: u32, c: u32 }
#[derive(Clone, Copy, PartialEq)] #[repr(u8)]
enum K { SetLocal, SetGlobal, Rule, Decl, Custom, Each, If, For, Return, Include, Content, Media, Comment, Func, Mixin, Error }
#[derive(Clone, Copy)] struct Stmt { k: K, f: u8, a: u32, b: u32, c: u32, d: u32 }
#[derive(Clone, Copy)] struct Decl { params: u32, nparams: u32, nslots: u32, body: u32 }
#[derive(Clone, Copy)] struct Content { body: u32, base: u32, prev: u32 }

const ADD: u8 = 0; const SUB: u8 = 1; const MUL: u8 = 2; const EQ: u8 = 3; const NE: u8 = 4;
const LT: u8 = 5; const LE: u8 = 6; const GT: u8 = 7; const GE: u8 = 8;

const NAMES: [&str; 24] = ["map-get", "map-has-key", "map-keys", "map-values", "map-merge", "type-of", "nth", "length",
    "index", "zip", "append", "str-slice", "unquote", "if", "true", "false", "null", "number", "string", "list", "map",
    "bool", "!important", "-"];
const B_LAST: u32 = 13; const S_IF: u32 = 14; const S_TRUE: u32 = 15; const S_FALSE: u32 = 16; const S_NULL: u32 = 17;
const S_NUMBER: u32 = 18; const S_STRING: u32 = 19; const S_LIST: u32 = 20; const S_MAP: u32 = 21; const S_BOOL: u32 = 22;
const S_IMPORTANT: u32 = 23;

#[inline(always)]
fn mix(a: u64, b: u64) -> u64 {
    let r = u128::from(a ^ 0x9e37_79b9_7f4a_7c15).wrapping_mul(u128::from(b ^ 0xe703_7ed1_a0b4_28db));
    r as u64 ^ (r >> 64) as u64
}
#[inline(always)] unsafe fn r8(p: *const u8) -> u64 { p.cast::<u64>().read_unaligned() }
#[inline(always)] unsafe fn r4(p: *const u8) -> u64 { p.cast::<u32>().read_unaligned() as u64 }
#[inline(always)]
fn hash_bytes(s: &[u8]) -> u32 {
    let n = s.len();
    let mut h = n as u64;
    // SAFETY: every read stays inside `s`.
    unsafe {
        let mut p = s.as_ptr();
        let mut rest = n;
        while rest > 16 { h = mix(h ^ r8(p), r8(p.add(8))); p = p.add(16); rest -= 16; }
        let (a, b) = if rest >= 8 { (r8(p), r8(p.add(rest - 8))) }
            else if rest >= 4 { (r4(p), r4(p.add(rest - 4))) }
            else if rest > 0 { (*p as u64 | (*p.add(rest / 2) as u64) << 8 | (*p.add(rest - 1) as u64) << 16, 0) }
            else { (0, 0) };
        mix(h ^ a, b) as u32
    }
}
/// Appends a short string without a call.
#[inline(always)]
fn put(out: &mut Vec<u8>, s: &[u8]) {
    let n = s.len();
    if n > 32 { out.extend_from_slice(s); return; }
    out.reserve(32);
    // SAFETY: 32 bytes are reserved and every copy stays inside the first `n`.
    unsafe {
        let (f, len) = (s.as_ptr(), out.len());
        let t = out.as_mut_ptr().add(len);
        if n >= 16 {
            t.cast::<u128>().write_unaligned(f.cast::<u128>().read_unaligned());
            t.add(n - 16).cast::<u128>().write_unaligned(f.add(n - 16).cast::<u128>().read_unaligned());
        } else if n >= 8 {
            t.cast::<u64>().write_unaligned(r8(f));
            t.add(n - 8).cast::<u64>().write_unaligned(r8(f.add(n - 8)));
        } else if n >= 4 {
            t.cast::<u32>().write_unaligned(r4(f) as u32);
            t.add(n - 4).cast::<u32>().write_unaligned(r4(f.add(n - 4)) as u32);
        } else if n > 0 { *t = *f; *t.add(n / 2) = *f.add(n / 2); *t.add(n - 1) = *f.add(n - 1); }
        out.set_len(len + n);
    }
}

#[inline(always)] fn feq(a: f64, b: f64) -> bool { a == b || (a - b).abs() <= 1e-11 && (a * 1e11).round() == (b * 1e11).round() }
fn is_ident(c: u8) -> bool { c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || c >= 0x80 }
fn is_ws(c: u8) -> bool { c == b' ' || c == b'\n' || c == b'\t' || c == b'\r' }

/// At most ten decimals. Numbers whose eleventh decides a tie are refused.
fn put_num(out: &mut Vec<u8>, n: f64) -> R<()> {
    let a = n.abs();
    if !(a < 1e5) { return err("large number"); }
    let s = a * 1e10;
    let r = s.round();
    if ((s - r).abs() - 0.5).abs() < 1e-5 && a.fract() != 0.0 { return err("a tie in the eleventh decimal"); }
    let r = r as u64;
    if r == 0 { out.push(b'0'); return Ok(()); }
    if n < 0.0 { out.push(b'-'); }
    let (mut int, mut frac) = (r / 10_000_000_000, r % 10_000_000_000);
    if int < 10 { out.push(b'0' + int as u8); } else {
        let mut buf = [0u8; 8];
        let mut at = 8;
        while int > 0 { at -= 1; buf[at] = b'0' + (int % 10) as u8; int /= 10; }
        out.extend_from_slice(&buf[at..]);
    }
    if frac != 0 {
        let mut digits = 10;
        while frac % 100 == 0 { frac /= 100; digits -= 2; }
        if frac % 10 == 0 { frac /= 10; digits -= 1; }
        let at = out.len();
        out.resize(at + 1 + digits, b'.');
        for i in (1..=digits).rev() { out[at + i] = b'0' + (frac % 10) as u8; frac /= 10; }
    }
    Ok(())
}

struct Engine {
    src: Vec<u8>, pos: usize,
    text: Vec<u8>, spans: A<(u32, u32)>, hashes: A<u32>, table: A<u32>,
    exprs: A<Expr>, stmts: A<Stmt>, extra: A<u32>, consts: A<V>, decls: A<Decl>,
    // Parsing: what a name stands for, and open lists.
    globals_of: A<u32>, funcs_of: A<u32>, mixins_of: A<u32>, declared: A<bool>,
    locals: Vec<(u32, u32)>, next_slot: u32, max_slot: u32, in_callable: bool, depth: u32, open_items: Vec<u32>,
    // Running.
    globals: A<V>, funcs: A<u32>, mixins: A<u32>, stack: A<V>, base: u32, sp: u32, ret: V,
    vals: A<V>, lists: A<List>, ents: A<Ent>, maps: A<Map>, open_vals: Vec<V>,
    contents: A<Content>, content: u32,
    scratch: Vec<u8>, out: Vec<u8>, sels: A<u32>, sel_start: u32, sel_len: u32,
    rule_open: bool, in_media: bool, count: u32, group_end: bool,
}

impl Engine {
    fn new() -> Self {
        Engine {
            src: Vec::new(), pos: 0, text: Vec::new(), spans: A::new(), hashes: A::new(), table: A(vec![0; 4096]),
            exprs: A::new(), stmts: A::new(), extra: A::new(), consts: A::new(), decls: A::new(),
            globals_of: A::new(), funcs_of: A::new(), mixins_of: A::new(), declared: A::new(),
            locals: Vec::new(), next_slot: 0, max_slot: 0, in_callable: false, depth: 0, open_items: Vec::new(),
            globals: A::new(), funcs: A::new(), mixins: A::new(), stack: A(vec![UNDEF; 16384]), base: 0, sp: 0, ret: NULL,
            vals: A::new(), lists: A::new(), ents: A::new(), maps: A::new(), open_vals: Vec::new(),
            contents: A::new(), content: NONE, scratch: Vec::new(), out: Vec::new(), sels: A::new(),
            sel_start: 0, sel_len: 0, rule_open: false, in_media: false, count: 0, group_end: false,
        }
    }
    fn reset(&mut self) {
        self.pos = 0; self.src.clear(); self.text.clear(); self.spans.0.clear(); self.hashes.0.clear(); self.table.0.fill(0);
        self.exprs.0.clear(); self.stmts.0.clear(); self.extra.0.clear(); self.consts.0.clear(); self.decls.0.clear();
        self.globals_of.0.clear(); self.funcs_of.0.clear(); self.mixins_of.0.clear(); self.declared.0.clear();
        self.locals.clear(); self.next_slot = 0; self.max_slot = 0; self.in_callable = false; self.depth = 0; self.open_items.clear();
        self.globals.0.clear(); self.funcs.0.clear(); self.mixins.0.clear(); self.base = 0; self.sp = 0;
        self.vals.0.clear(); self.lists.0.clear(); self.ents.0.clear(); self.maps.0.clear(); self.open_vals.clear();
        self.contents.0.clear(); self.content = NONE; self.scratch.clear(); self.out.clear(); self.sels.0.clear();
        self.sel_start = 0; self.sel_len = 0; self.rule_open = false; self.in_media = false; self.count = 0; self.group_end = false;
    }

    // ---- text ----
    #[inline(always)]
    fn str(&self, id: u32) -> &[u8] {
        let (at, n) = self.spans[id];
        #[cfg(unchecked)] unsafe { self.text.get_unchecked(at as usize..(at + n) as usize) }
        #[cfg(not(unchecked))] &self.text[at as usize..(at + n) as usize]
    }
    /// `s` must not point into `self.text`, which may move.
    fn intern_raw(&mut self, s: *const [u8]) -> u32 {
        // SAFETY: callers pass a slice of `src`, `scratch` or a constant, none of which changes here.
        let s = unsafe { &*s };
        let h = hash_bytes(s);
        let mut mask = self.table.n() - 1;
        let mut i = h & mask;
        loop {
            let e = self.table[i];
            if e == 0 { break; }
            if self.hashes[e - 1] == h && self.str(e - 1) == s { return e - 1; }
            i = (i + 1) & mask;
        }
        let id = self.spans.n();
        self.spans.push((self.text.len() as u32, s.len() as u32));
        self.hashes.push(h);
        put(&mut self.text, s);
        if (id + 1) * 2 > self.table.n() {
            let size = self.table.0.len() * 2;
            self.table.0.clear(); self.table.0.resize(size, 0);
            mask = size as u32 - 1;
            for j in 0..id {
                let mut i = self.hashes[j] & mask;
                while self.table[i] != 0 { i = (i + 1) & mask; }
                self.table[i] = j + 1;
            }
            i = h & mask;
            while self.table[i] != 0 { i = (i + 1) & mask; }
        }
        self.table[i] = id + 1;
        id
    }
    fn intern_src(&mut self, from: usize, to: usize) -> u32 { let s: *const [u8] = &self.src[from..to]; self.intern_raw(s) }
    fn intern_scratch(&mut self, from: usize) -> u32 {
        let s: *const [u8] = &self.scratch[from..];
        let id = self.intern_raw(s);
        self.scratch.truncate(from);
        id
    }
    fn index_of(of: &mut A<u32>, id: u32, next: u32) -> (u32, bool) {
        if id >= of.n() { of.0.resize(id as usize + 1, 0); }
        if of[id] != 0 { return (of[id] - 1, false); }
        of[id] = next + 1;
        (next, true)
    }
    fn global(&mut self, name: u32) -> u32 {
        let (i, new) = Self::index_of(&mut self.globals_of, name, self.globals.n());
        if new { self.globals.push(UNDEF); self.declared.push(false); }
        i
    }
    fn func(&mut self, name: u32) -> u32 {
        let (i, new) = Self::index_of(&mut self.funcs_of, name, self.funcs.n());
        if new { self.funcs.push(NONE); }
        i
    }
    fn mixin(&mut self, name: u32) -> u32 {
        let (i, new) = Self::index_of(&mut self.mixins_of, name, self.mixins.n());
        if new { self.mixins.push(NONE); }
        i
    }

    // ---- parser ----
    #[inline(always)]
    fn at(&self, i: usize) -> u8 {
        #[cfg(unchecked)] unsafe { *self.src.get_unchecked(i) }
        #[cfg(not(unchecked))] self.src[i]
    }
    #[inline(always)] fn cur(&self) -> u8 { self.at(self.pos) }
    /// Skips spaces and comments.
    fn ws(&mut self) {
        loop {
            let c = self.cur();
            if is_ws(c) { self.pos += 1; }
            else if c == b'/' && self.at(self.pos + 1) == b'/' { while self.cur() != b'\n' && self.cur() != 0 { self.pos += 1; } }
            else { return; }
        }
    }
    fn expect(&mut self, c: u8) -> R<()> {
        self.ws();
        if self.cur() != c { return Err(Box::new(format!("expected {} at {}", c as char, self.pos))); }
        self.pos += 1;
        Ok(())
    }
    fn end(&mut self) -> R<()> { self.ws(); if self.cur() == b'}' { Ok(()) } else { self.expect(b';') } }
    fn expr(&mut self, k: E, f: u8, a: u32, b: u32, c: u32) -> u32 { self.exprs.push(Expr { k, f, a, b, c }); self.exprs.n() - 1 }
    fn stmt(&mut self, k: K, f: u8, a: u32, b: u32, c: u32, d: u32) -> u32 { self.stmts.push(Stmt { k, f, a, b, c, d }); self.stmts.n() - 1 }
    fn lit(&mut self, v: V) -> u32 { self.consts.push(v); let i = self.consts.n() - 1; self.expr(E::Lit, 0, i, 0, 0) }
    /// Moves the items opened since `mark` to `extra`, after their number.
    fn close(&mut self, mark: usize) -> u32 {
        let at = self.extra.n();
        self.extra.push((self.open_items.len() - mark) as u32);
        self.extra.0.extend_from_slice(&self.open_items[mark..]);
        self.open_items.truncate(mark);
        at
    }
    fn word(&mut self) -> R<u32> {
        let from = self.pos;
        while is_ident(self.cur()) { self.pos += 1; }
        if from == self.pos { return Err(Box::new(format!("expected a name at {from}"))); }
        Ok(self.intern_src(from, self.pos))
    }
    fn local(&self, name: u32) -> Option<u32> { self.locals.iter().rev().find(|l| l.0 == name).map(|l| l.1) }
    fn declare(&mut self, name: u32) -> u32 {
        let slot = self.next_slot;
        self.next_slot += 1;
        self.max_slot = self.max_slot.max(self.next_slot);
        self.locals.push((name, slot));
        slot
    }
    fn var_name(&mut self) -> R<u32> { self.expect(b'$')?; self.word() }
    fn kw(&self, k: &[u8]) -> bool {
        self.src[self.pos..].starts_with(k) && !is_ident(self.at(self.pos + k.len()))
    }

    fn p_comma(&mut self) -> R<u32> {
        let first = self.p_space()?;
        self.ws();
        if self.cur() != b',' { return Ok(first); }
        self.p_commas(first)
    }
    fn p_commas(&mut self, first: u32) -> R<u32> {
        let mark = self.open_items.len();
        self.open_items.push(first);
        while self.cur() == b',' {
            self.pos += 1;
            self.ws();
            if matches!(self.cur(), b')' | b';' | b'{' | b'}') { break; }
            let e = self.p_space()?;
            self.open_items.push(e);
            self.ws();
        }
        let at = self.close(mark);
        Ok(self.expr(E::List, COMMA, at, 0, 0))
    }
    fn starts(&self) -> bool {
        let c = self.cur();
        is_ident(c) || matches!(c, b'.' | b'#' | b'$' | b'"' | b'\'' | b'(' | b'+') || c == b'!' && self.at(self.pos + 1) != b'='
    }
    fn p_space(&mut self) -> R<u32> {
        let first = self.p_or()?;
        self.ws();
        if !self.starts() { return Ok(first); }
        let mark = self.open_items.len();
        self.open_items.push(first);
        while self.starts() { let e = self.p_or()?; self.open_items.push(e); self.ws(); }
        let at = self.close(mark);
        Ok(self.expr(E::List, SPACE, at, 0, 0))
    }
    fn p_or(&mut self) -> R<u32> {
        let mut a = self.p_and()?;
        loop {
            self.ws();
            if self.cur() != b'o' || !self.kw(b"or") { return Ok(a); }
            self.pos += 2; self.ws();
            let b = self.p_and()?;
            a = self.expr(E::Or, 0, a, b, 0);
        }
    }
    fn p_and(&mut self) -> R<u32> {
        let mut a = self.p_eq()?;
        loop {
            self.ws();
            if self.cur() != b'a' || !self.kw(b"and") { return Ok(a); }
            self.pos += 3; self.ws();
            let b = self.p_eq()?;
            a = self.expr(E::And, 0, a, b, 0);
        }
    }
    fn p_eq(&mut self) -> R<u32> {
        let mut a = self.p_rel()?;
        loop {
            self.ws();
            let c = self.cur();
            if (c != b'=' && c != b'!') || self.at(self.pos + 1) != b'=' { return Ok(a); }
            self.pos += 2; self.ws();
            let b = self.p_rel()?;
            a = self.expr(E::Bin, if c == b'=' { EQ } else { NE }, a, b, 0);
        }
    }
    fn p_rel(&mut self) -> R<u32> {
        let mut a = self.p_add()?;
        loop {
            self.ws();
            let c = self.cur();
            if c != b'<' && c != b'>' { return Ok(a); }
            self.pos += 1;
            let mut op = if c == b'<' { LT } else { GT };
            if self.cur() == b'=' { op += 1; self.pos += 1; }
            self.ws();
            let b = self.p_add()?;
            a = self.expr(E::Bin, op, a, b, 0);
        }
    }
    fn p_add(&mut self) -> R<u32> {
        let mut a = self.p_mul()?;
        loop {
            self.ws();
            let c = self.cur();
            if c != b'+' && c != b'-' { return Ok(a); }
            if is_ws(self.at(self.pos - 1)) && !is_ws(self.at(self.pos + 1)) { return Ok(a); }
            self.pos += 1; self.ws();
            let b = self.p_mul()?;
            a = self.expr(E::Bin, if c == b'+' { ADD } else { SUB }, a, b, 0);
        }
    }
    fn p_mul(&mut self) -> R<u32> {
        let mut a = self.p_unary()?;
        loop {
            self.ws();
            if self.cur() == b'/' { return err("division"); }
            if self.cur() != b'*' { return Ok(a); }
            self.pos += 1; self.ws();
            let b = self.p_unary()?;
            a = self.expr(E::Bin, MUL, a, b, 0);
        }
    }
    fn p_unary(&mut self) -> R<u32> {
        let (c, d) = (self.cur(), self.at(self.pos + 1));
        if c == b'n' && self.kw(b"not") {
            self.pos += 3; self.ws();
            let a = self.p_unary()?;
            return Ok(self.expr(E::Not, 0, a, 0, 0));
        }
        if c == b'-' && (d == b'$' || d == b'(') {
            self.pos += 1;
            let a = self.p_unary()?;
            return Ok(self.expr(E::Neg, 0, a, 0, 0));
        }
        if c.is_ascii_digit() || c == b'.' || (c == b'-' || c == b'+') && (d.is_ascii_digit() || d == b'.') { return self.p_number(); }
        match c {
            b'$' => {
                self.pos += 1;
                let name = self.word()?;
                if let Some(slot) = self.local(name) { return Ok(self.expr(E::Local, 0, slot, 0, 0)); }
                let g = self.global(name);
                Ok(self.expr(E::Global, 0, g, name, 0))
            }
            b'(' => self.p_paren(),
            b'"' | b'\'' => self.p_string(),
            b'!' => {
                self.pos += 1; self.ws();
                if !self.kw(b"important") { return err("unknown flag"); }
                self.pos += 9;
                Ok(self.lit(V::str(S_IMPORTANT, false)))
            }
            b'#' if d != b'{' => {
                let from = self.pos;
                self.pos += 1;
                while is_ident(self.cur()) { self.pos += 1; }
                let id = self.intern_src(from, self.pos);
                Ok(self.lit(V::str(id, false)))
            }
            _ if is_ident(c) || c == b'#' => self.p_ident(),
            _ => Err(Box::new(format!("expected an expression at {}", self.pos))),
        }
    }
    fn p_number(&mut self) -> R<u32> {
        let neg = self.cur() == b'-';
        if neg || self.cur() == b'+' { self.pos += 1; }
        let (mut m, mut digits, mut decimals) = (0u64, 0, 0usize);
        while self.cur().is_ascii_digit() { m = m.wrapping_mul(10).wrapping_add((self.cur() - b'0') as u64); digits += 1; self.pos += 1; }
        if self.cur() == b'.' {
            self.pos += 1;
            while self.cur().is_ascii_digit() { m = m.wrapping_mul(10).wrapping_add((self.cur() - b'0') as u64); digits += 1; decimals += 1; self.pos += 1; }
        }
        if digits > 18 || m >= 1 << 53 { return err("long number"); }
        const P: [f64; 19] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18];
        let mut n = m as f64 / P[decimals];
        if neg { n = -n; }
        let from = self.pos;
        if self.cur() == b'%' { self.pos += 1; } else { while self.cur().is_ascii_alphabetic() { self.pos += 1; } }
        let unit = if from == self.pos { 0 } else { self.intern_src(from, self.pos) };
        Ok(self.lit(V::num(n, unit)))
    }
    fn p_paren(&mut self) -> R<u32> {
        self.pos += 1; self.ws();
        if self.cur() == b')' {
            self.pos += 1;
            let mark = self.open_items.len();
            let at = self.close(mark);
            return Ok(self.expr(E::List, UNDECIDED, at, 0, 0));
        }
        let first = self.p_space()?;
        self.ws();
        let e = match self.cur() {
            b':' => {
                let mark = self.open_items.len();
                self.pos += 1; self.ws();
                let v = self.p_space()?;
                self.open_items.push(first); self.open_items.push(v);
                self.ws();
                while self.cur() == b',' {
                    self.pos += 1; self.ws();
                    if self.cur() == b')' { break; }
                    let k = self.p_space()?;
                    self.expect(b':')?; self.ws();
                    let v = self.p_space()?;
                    self.open_items.push(k); self.open_items.push(v);
                    self.ws();
                }
                let at = self.close(mark);
                self.expr(E::Map, 0, at, 0, 0)
            }
            b',' => self.p_commas(first)?,
            _ => first,
        };
        self.expect(b')')?;
        Ok(e)
    }
    fn flush(&mut self, from: usize, to: usize) {
        if from < to { let id = self.intern_src(from, to); let e = self.lit(V::str(id, false)); self.open_items.push(e); }
    }
    fn p_hole(&mut self) -> R<()> {
        self.pos += 2; self.ws();
        let e = self.p_comma()?;
        self.open_items.push(e);
        self.expect(b'}')
    }
    /// A literal if there is nothing to insert.
    fn interp(&mut self, mark: usize, quoted: bool) -> u32 {
        let n = self.open_items.len() - mark;
        if n == 0 { return self.lit(V::str(0, quoted)); }
        if n == 1 {
            let x = self.exprs[self.open_items[mark]];
            if x.k == E::Lit && self.consts[x.a].t() == T::Str {
                self.open_items.truncate(mark);
                return self.lit(V::str(self.consts[x.a].aux(), quoted));
            }
        }
        let at = self.close(mark);
        self.expr(E::Interp, quoted as u8, at, 0, 0)
    }
    fn p_string(&mut self) -> R<u32> {
        let q = self.cur();
        self.pos += 1;
        let mark = self.open_items.len();
        let mut from = self.pos;
        loop {
            let c = self.cur();
            if c == q { break; }
            if c == b'\\' || c == b'\n' || c == 0 { return err("string"); }
            if c == b'#' && self.at(self.pos + 1) == b'{' { self.flush(from, self.pos); self.p_hole()?; from = self.pos; continue; }
            self.pos += 1;
        }
        self.flush(from, self.pos);
        self.pos += 1;
        Ok(self.interp(mark, true))
    }
    fn p_ident(&mut self) -> R<u32> {
        let mut from = self.pos;
        while is_ident(self.cur()) { self.pos += 1; }
        if self.cur() == b'(' {
            let name = self.intern_src(from, self.pos);
            return self.p_call(name);
        }
        if self.cur() != b'#' || self.at(self.pos + 1) != b'{' {
            let id = self.intern_src(from, self.pos);
            return Ok(match id {
                S_TRUE => self.lit(V::bool(true)), S_FALSE => self.lit(V::bool(false)), S_NULL => self.lit(NULL),
                _ => self.lit(V::str(id, false)),
            });
        }
        let mark = self.open_items.len();
        loop {
            if is_ident(self.cur()) { self.pos += 1; }
            else if self.cur() == b'#' && self.at(self.pos + 1) == b'{' { self.flush(from, self.pos); self.p_hole()?; from = self.pos; }
            else { break; }
        }
        self.flush(from, self.pos);
        Ok(self.interp(mark, false))
    }
    fn p_args(&mut self) -> R<u32> {
        self.expect(b'(')?;
        let mark = self.open_items.len();
        self.ws();
        while self.cur() != b')' {
            let e = self.p_space()?;
            self.open_items.push(e);
            self.ws();
            if self.cur() == b',' { self.pos += 1; self.ws(); } else if self.cur() != b')' { return Err(Box::new(format!("argument at {}", self.pos))); }
        }
        self.pos += 1;
        Ok(self.close(mark))
    }
    fn p_call(&mut self, name: u32) -> R<u32> {
        let args = self.p_args()?;
        let n = self.extra[args];
        if name == S_IF {
            if n != 3 { return err("if() needs three arguments"); }
            let (a, b, c) = (self.extra[args + 1], self.extra[args + 2], self.extra[args + 3]);
            return Ok(self.expr(E::If, 0, a, b, c));
        }
        if name >= 1 && name <= B_LAST {
            if n > 4 { return err("too many arguments"); }
            return Ok(self.expr(E::Builtin, name as u8, args, 0, 0));
        }
        let f = self.func(name);
        Ok(self.expr(E::Call, 0, f, args, name))
    }
    /// Text with `#{}`, up to one of two characters.
    fn p_text(&mut self, stop: u8, stop2: u8) -> R<u32> {
        self.ws();
        let mark = self.open_items.len();
        let mut from = self.pos;
        loop {
            let c = self.cur();
            if c == stop || c == stop2 { break; }
            if c == 0 { return err("unexpected end"); }
            if c == b'#' && self.at(self.pos + 1) == b'{' { self.flush(from, self.pos); self.p_hole()?; from = self.pos; continue; }
            self.pos += 1;
        }
        let mut to = self.pos;
        while to > from && is_ws(self.at(to - 1)) { to -= 1; }
        self.flush(from, to);
        Ok(self.interp(mark, false))
    }
    fn p_media(&mut self) -> R<u32> {
        let mark = self.open_items.len();
        self.ws();
        let mut from = self.pos;
        while self.cur() != b'{' {
            if self.cur() == b'(' {
                while self.cur() != b':' { if self.cur() == b')' || self.cur() == 0 { return err("media query"); } self.pos += 1; }
                self.pos += 1;
                if self.cur() != b' ' { return err("media query"); }
                self.pos += 1;
                self.flush(from, self.pos);
                let e = self.p_space()?;
                self.open_items.push(e);
                self.ws();
                from = self.pos;
                self.expect(b')')?;
            } else if self.cur() == 0 { return err("media query"); } else { self.pos += 1; }
        }
        let mut to = self.pos;
        while to > from && is_ws(self.at(to - 1)) { to -= 1; }
        self.flush(from, to);
        Ok(self.interp(mark, false))
    }
    fn p_body(&mut self, stop: u8) -> R<u32> {
        let mark = self.open_items.len();
        loop {
            self.ws();
            if self.cur() == stop { break; }
            if self.cur() == b';' { self.pos += 1; continue; }
            if self.cur() == 0 { return err("unexpected end"); }
            let s = self.p_stmt()?;
            self.open_items.push(s);
        }
        Ok(self.close(mark))
    }
    fn p_block(&mut self) -> R<u32> {
        self.expect(b'{')?;
        let (n, slot) = (self.locals.len(), self.next_slot);
        self.depth += 1;
        let b = self.p_body(b'}')?;
        self.pos += 1;
        self.depth -= 1;
        self.locals.truncate(n);
        self.next_slot = slot;
        Ok(b)
    }
    fn p_stmt(&mut self) -> R<u32> {
        match self.cur() {
            b'$' => {
                let name = self.var_name()?;
                self.expect(b':')?; self.ws();
                let e = self.p_comma()?;
                self.end()?;
                if let Some(slot) = self.local(name) { return Ok(self.stmt(K::SetLocal, 0, slot, e, 0, 0)); }
                let g = if self.in_callable { NONE } else { self.global(name) };
                if g != NONE && (self.depth == 0 || self.declared[g]) {
                    self.declared[g] = true;
                    return Ok(self.stmt(K::SetGlobal, 0, g, e, 0, 0));
                }
                let slot = self.declare(name);
                Ok(self.stmt(K::SetLocal, 0, slot, e, 0, 0))
            }
            b'@' => { self.pos += 1; self.p_at() }
            b'/' => {
                let from = self.pos;
                self.pos += 2;
                while !(self.cur() == b'*' && self.at(self.pos + 1) == b'/') { if self.cur() == 0 { return err("comment"); } self.pos += 1; }
                self.pos += 2;
                let id = self.intern_src(from, self.pos);
                Ok(self.stmt(K::Comment, 0, id, 0, 0, 0))
            }
            b'-' if self.at(self.pos + 1) == b'-' => {
                let p = self.p_text(b':', b';')?;
                self.expect(b':')?;
                let v = self.p_text(b';', b'}')?;
                self.end()?;
                Ok(self.stmt(K::Custom, 0, p, v, 0, 0))
            }
            _ => {
                let (mut i, mut holes) = (self.pos, 0);
                let rule = loop {
                    match self.at(i) {
                        b'#' if self.at(i + 1) == b'{' => { holes += 1; i += 1; }
                        b'}' if holes > 0 => holes -= 1,
                        b'{' if holes == 0 => break true,
                        b';' | b'}' if holes == 0 => break false,
                        0 => return err("unexpected end"),
                        _ => {}
                    }
                    i += 1;
                };
                if rule {
                    let s = self.p_text(b'{', b'{')?;
                    let b = self.p_block()?;
                    return Ok(self.stmt(K::Rule, 0, s, b, 0, 0));
                }
                let p = self.p_text(b':', b';')?;
                self.expect(b':')?; self.ws();
                let v = self.p_comma()?;
                self.end()?;
                Ok(self.stmt(K::Decl, 0, p, v, 0, 0))
            }
        }
    }
    fn p_if(&mut self) -> R<u32> {
        self.ws();
        let c = self.p_space()?;
        let then = self.p_block()?;
        self.ws();
        let mut other = NONE;
        if self.cur() == b'@' && self.src[self.pos..].starts_with(b"@else") {
            self.pos += 5; self.ws();
            if self.kw(b"if") {
                self.pos += 2;
                let mark = self.open_items.len();
                let s = self.p_if()?;
                self.open_items.push(s);
                other = self.close(mark);
            } else { other = self.p_block()?; }
        }
        Ok(self.stmt(K::If, 0, c, then, other, 0))
    }
    fn p_at(&mut self) -> R<u32> {
        let from = self.pos;
        while is_ident(self.cur()) { self.pos += 1; }
        // SAFETY: `src` never changes while parsing.
        let name: &[u8] = unsafe { &*(&self.src[from..self.pos] as *const [u8]) };
        match name {
            b"if" => self.p_if(),
            b"each" => {
                let mark = self.open_items.len();
                loop {
                    let v = self.var_name()?;
                    self.open_items.push(v);
                    self.ws();
                    if self.cur() != b',' { break; }
                    self.pos += 1;
                }
                if !self.kw(b"in") { return err("expected in"); }
                self.pos += 2; self.ws();
                let list = self.p_comma()?;
                let (n, slot) = (self.locals.len(), self.next_slot);
                for i in mark..self.open_items.len() { let s = self.declare(self.open_items[i]); self.open_items[i] = s; }
                let vars = self.close(mark);
                let b = self.p_block()?;
                self.locals.truncate(n); self.next_slot = slot;
                Ok(self.stmt(K::Each, 0, vars, list, b, 0))
            }
            b"for" => {
                let v = self.var_name()?;
                self.ws();
                if !self.kw(b"from") { return err("expected from"); }
                self.pos += 4; self.ws();
                let a = self.p_or()?;
                self.ws();
                let through = self.kw(b"through");
                if !through && !self.kw(b"to") { return err("expected through"); }
                self.pos += if through { 7 } else { 2 };
                self.ws();
                let b = self.p_or()?;
                let (n, slot) = (self.locals.len(), self.next_slot);
                let s = self.declare(v);
                let body = self.p_block()?;
                self.locals.truncate(n); self.next_slot = slot;
                Ok(self.stmt(K::For, through as u8, s, a, b, body))
            }
            b"return" => { self.ws(); let e = self.p_comma()?; self.end()?; Ok(self.stmt(K::Return, 0, e, 0, 0, 0)) }
            b"error" => { self.ws(); let e = self.p_comma()?; self.end()?; Ok(self.stmt(K::Error, 0, e, 0, 0, 0)) }
            b"content" => { self.end()?; Ok(self.stmt(K::Content, 0, 0, 0, 0, 0)) }
            b"include" => {
                self.ws();
                let name = self.word()?;
                let m = self.mixin(name);
                let args = if self.cur() == b'(' { self.p_args()? } else { let k = self.open_items.len(); self.close(k) };
                self.ws();
                let body = if self.cur() == b'{' { self.p_block()? } else { self.end()?; NONE };
                Ok(self.stmt(K::Include, 0, m, args, body, 0))
            }
            b"media" => { let q = self.p_media()?; let b = self.p_block()?; Ok(self.stmt(K::Media, 0, q, b, 0, 0)) }
            b"function" | b"mixin" => {
                if self.depth != 0 { return err("nested declaration"); }
                let is_fn = name[0] == b'f';
                self.ws();
                let id = self.word()?;
                let index = if is_fn { self.func(id) } else { self.mixin(id) };
                let mark = self.open_items.len();
                self.in_callable = true; self.max_slot = 0;
                self.ws();
                if self.cur() == b'(' {
                    self.pos += 1; self.ws();
                    while self.cur() != b')' {
                        let p = self.var_name()?;
                        self.ws();
                        let mut default = NONE;
                        if self.cur() == b':' { self.pos += 1; self.ws(); default = self.p_space()?; self.ws(); }
                        self.declare(p);
                        self.open_items.push(default);
                        if self.cur() == b',' { self.pos += 1; self.ws(); } else if self.cur() != b')' { return err("parameter"); }
                    }
                    self.pos += 1;
                }
                let nparams = (self.open_items.len() - mark) as u32;
                let params = self.close(mark) + 1;
                let body = self.p_block()?;
                self.decls.push(Decl { params, nparams, nslots: self.max_slot, body });
                self.locals.clear(); self.next_slot = 0; self.in_callable = false;
                let d = self.decls.n() - 1;
                Ok(self.stmt(if is_fn { K::Func } else { K::Mixin }, 0, index, d, 0, 0))
            }
            _ => err("unknown at-rule"),
        }
    }

    // ---- values ----
    fn new_list(&mut self, mark: usize, sep: u8) -> V {
        let start = self.vals.n();
        self.vals.0.extend_from_slice(&self.open_vals[mark..]);
        let len = (self.open_vals.len() - mark) as u32;
        self.open_vals.truncate(mark);
        self.lists.push(List { start, len, sep });
        V::list(self.lists.n() - 1)
    }
    fn pair(&mut self, a: V, b: V) -> V {
        let start = self.vals.n();
        self.vals.push(a); self.vals.push(b);
        self.lists.push(List { start, len: 2, sep: SPACE });
        V::list(self.lists.n() - 1)
    }
    #[inline(always)]
    fn len(&self, v: V) -> u32 { match v.t() { T::List => self.lists[v.aux()].len, T::Map => self.maps[v.aux()].len, _ => 1 } }
    #[inline(always)]
    fn item(&mut self, v: V, i: u32) -> V {
        match v.t() {
            T::List => { let l = self.lists[v.aux()]; self.vals[l.start + i] }
            T::Map => { let e = self.ents[self.maps[v.aux()].start + i]; self.pair(e.k, e.v) }
            _ => v,
        }
    }
    fn eq(&self, a: V, b: V) -> bool {
        if a.t() != b.t() { return false; }
        match a.t() {
            T::Num => a.aux() == b.aux() && feq(a.f(), b.f()),
            T::Str => a.aux() == b.aux(),
            T::Bool => a.bits == b.bits,
            T::List => {
                let (x, y) = (self.lists[a.aux()], self.lists[b.aux()]);
                x.len == y.len && x.sep == y.sep && (0..x.len).all(|i| self.eq(self.vals[x.start + i], self.vals[y.start + i]))
            }
            T::Map => a.aux() == b.aux(),
            _ => true,
        }
    }
    fn hash(&self, v: V) -> u64 {
        match v.t() {
            T::Num => mix((v.f() * 1e11).round().to_bits(), v.aux() as u64),
            T::Str => mix(v.aux() as u64, 4),
            T::List => mix(self.lists[v.aux()].len as u64, 5),
            _ => mix(v.bits, v.t() as u64),
        }
    }
    /// The entry with this key, or NONE.
    fn find(&self, map: V, key: V, hash: u64) -> R<u32> {
        if map.t() != T::Map { return if self.is_empty(map) { Ok(NONE) } else { err("not a map") }; }
        let m = self.maps[map.aux()];
        for i in m.start..m.start + m.len {
            let e = &self.ents[i];
            if e.hash == hash && self.eq(e.k, key) { return Ok(i); }
        }
        Ok(NONE)
    }
    fn is_empty(&self, v: V) -> bool { v.t() == T::List && self.lists[v.aux()].len == 0 }
    fn blank(&self, v: V) -> bool {
        match v.t() {
            T::Null => true,
            T::Str => v.aux() == 0 && v.flag() == 0,
            T::List => { let l = self.lists[v.aux()]; (0..l.len).all(|i| self.blank(self.vals[l.start + i])) }
            _ => false,
        }
    }
    fn put_val(&self, out: &mut Vec<u8>, v: V, plain: bool) -> R<()> {
        match v.t() {
            T::Str => if v.flag() != 0 && !plain { out.push(b'"'); put(out, self.str(v.aux())); out.push(b'"'); } else { put(out, self.str(v.aux())); },
            T::Num => { put_num(out, v.f())?; if v.aux() != 0 { put(out, self.str(v.aux())); } }
            T::Bool => put(out, if v.bits != 0 { b"true" } else { b"false" }),
            T::List => {
                let l = self.lists[v.aux()];
                let mut first = true;
                for i in l.start..l.start + l.len {
                    let x = self.vals[i];
                    if self.blank(x) { continue; }
                    if !first { put(out, if l.sep == COMMA { b", " } else { b" " }); }
                    first = false;
                    self.put_val(out, x, plain)?;
                }
            }
            T::Map => return err("a map isn't a valid CSS value"),
            _ => {}
        }
        Ok(())
    }
    #[inline(always)]
    fn scratch_val(&mut self, v: V, plain: bool) -> R<()> {
        let mut s = std::mem::take(&mut self.scratch);
        let r = self.put_val(&mut s, v, plain);
        self.scratch = s;
        r
    }

    // ---- expressions ----
    #[inline(always)] fn eval(&mut self, e: u32) -> R<V> { unpack(self.eval_packed(e)) }
    #[inline(never)] fn eval_packed(&mut self, e: u32) -> Packed { pack(self.eval_body(e)) }
    #[inline(always)] fn eval_body(&mut self, e: u32) -> R<V> {
        let x = self.exprs[e];
        match x.k {
            E::Lit => Ok(self.consts[x.a]),
            E::Local => Ok(self.stack[self.base + x.a]),
            E::Global => { let v = self.globals[x.a]; if v.t() == T::Undef { err("undefined variable") } else { Ok(v) } }
            E::And => { let a = self.eval(x.a)?; if a.truthy() { self.eval(x.b) } else { Ok(a) } }
            E::Or => { let a = self.eval(x.a)?; if a.truthy() { Ok(a) } else { self.eval(x.b) } }
            E::Not => { let a = self.eval(x.a)?; Ok(V::bool(!a.truthy())) }
            E::Neg => { let a = self.eval(x.a)?; if a.t() != T::Num { return err("minus"); } Ok(V::num(-a.f(), a.aux())) }
            E::Bin => { let a = self.eval(x.a)?; let b = self.eval(x.b)?; self.bin(x.f, a, b) }
            E::If => { let c = self.eval(x.a)?; self.eval(if c.truthy() { x.b } else { x.c }) }
            E::Call => self.call(x.a, x.b, x.c),
            _ => self.eval_big(e),
        }
    }
    #[inline(always)] fn eval_big(&mut self, e: u32) -> R<V> { unpack(self.eval_big_packed(e)) }
    #[inline(never)] fn eval_big_packed(&mut self, e: u32) -> Packed { pack(self.eval_big_body(e)) }
    #[inline(always)] fn eval_big_body(&mut self, e: u32) -> R<V> {
        let x = self.exprs[e];
        match x.k {
            E::Builtin => {
                let n = self.extra[x.a];
                let mut args = [NULL; 4];
                for i in 0..n { args[i as usize] = self.eval(self.extra[x.a + 1 + i])?; }
                self.builtin(x.f, args, n)
            }
            E::List => {
                let (mark, n) = (self.open_vals.len(), self.extra[x.a]);
                for i in 0..n { let v = self.eval(self.extra[x.a + 1 + i])?; self.open_vals.push(v); }
                Ok(self.new_list(mark, x.f))
            }
            E::Map => {
                let (mark, n) = (self.open_vals.len(), self.extra[x.a]);
                for i in 0..n { let v = self.eval(self.extra[x.a + 1 + i])?; self.open_vals.push(v); }
                let start = self.ents.n();
                for i in (mark..mark + n as usize).step_by(2) {
                    let (k, v) = (self.open_vals[i], self.open_vals[i + 1]);
                    let hash = self.hash(k);
                    self.ents.push(Ent { hash, k, v });
                }
                self.open_vals.truncate(mark);
                self.maps.push(Map { start, len: n / 2 });
                Ok(V::map(self.maps.n() - 1))
            }
            E::Interp => {
                let from = self.scratch.len();
                self.interp_to_scratch(e)?;
                let id = self.intern_scratch(from);
                Ok(V::str(id, x.f != 0))
            }
            _ => unreachable!(),
        }
    }
    fn interp_to_scratch(&mut self, e: u32) -> R<()> {
        let x = self.exprs[e];
        if x.k != E::Interp { let v = self.eval(e)?; return self.scratch_val(v, true); }
        let n = self.extra[x.a];
        for i in 0..n { let v = self.eval(self.extra[x.a + 1 + i])?; self.scratch_val(v, true)?; }
        Ok(())
    }
    #[inline(always)] fn bin(&mut self, op: u8, a: V, b: V) -> R<V> { unpack(self.bin_packed(op, a, b)) }
    #[inline(never)] fn bin_packed(&mut self, op: u8, a: V, b: V) -> Packed { pack(self.bin_body(op, a, b)) }
    #[inline(always)] fn bin_body(&mut self, op: u8, a: V, b: V) -> R<V> {
        if op == EQ { return Ok(V::bool(self.eq(a, b))); }
        if op == NE { return Ok(V::bool(!self.eq(a, b))); }
        if a.t() == T::Num && b.t() == T::Num {
            let (x, y) = (a.f(), b.f());
            if op == MUL {
                if a.aux() != 0 && b.aux() != 0 { return err("units"); }
                return Ok(V::num(x * y, a.aux() | b.aux()));
            }
            if a.aux() != b.aux() && a.aux() != 0 && b.aux() != 0 { return err("units"); }
            let unit = a.aux() | b.aux();
            return Ok(match op {
                ADD => V::num(x + y, unit), SUB => V::num(x - y, unit),
                LT => V::bool(x < y && !feq(x, y)), LE => V::bool(x < y || feq(x, y)),
                GT => V::bool(x > y && !feq(x, y)), _ => V::bool(x > y || feq(x, y)),
            });
        }
        if op != ADD { return err("operands"); }
        let quoted = if a.t() == T::Str { a.flag() != 0 } else { b.t() == T::Str && b.flag() != 0 };
        let from = self.scratch.len();
        self.scratch_val(a, true)?;
        self.scratch_val(b, true)?;
        let id = self.intern_scratch(from);
        Ok(V::str(id, quoted))
    }
    /// Binds arguments in a new frame and returns its base.
    fn bind(&mut self, d: Decl, args: u32) -> R<u32> {
        let (base, n) = (self.sp, self.extra[args]);
        self.sp += d.nslots;
        if self.sp + 64 > self.stack.n() { return err("too deep"); }
        if n > d.nparams { return err("too many arguments"); }
        for i in 0..n { let v = self.eval(self.extra[args + 1 + i])?; self.stack[base + i] = v; }
        Ok(base)
    }
    fn defaults(&mut self, d: Decl, args: u32) -> R<()> {
        for i in self.extra[args]..d.nparams {
            let e = self.extra[d.params + i];
            if e == NONE { return err("missing argument"); }
            let v = self.eval(e)?;
            let at = self.base + i;
            self.stack[at] = v;
        }
        Ok(())
    }
    #[inline(always)] fn call(&mut self, f: u32, args: u32, name: u32) -> R<V> { unpack(self.call_packed(f, args, name)) }
    #[inline(never)] fn call_packed(&mut self, f: u32, args: u32, name: u32) -> Packed { pack(self.call_body(f, args, name)) }
    #[inline(always)] fn call_body(&mut self, f: u32, args: u32, name: u32) -> R<V> {
        if self.funcs[f] == NONE { return self.plain_call(name, args); }
        let d = self.decls[self.funcs[f]];
        let base = self.bind(d, args)?;
        let old = std::mem::replace(&mut self.base, base);
        self.defaults(d, args)?;
        if !self.run(d.body)? { return err("function without @return"); }
        self.base = old;
        self.sp = base;
        Ok(self.ret)
    }
    fn plain_call(&mut self, name: u32, args: u32) -> R<V> {
        let n = self.extra[args];
        let mark = self.open_vals.len();
        for i in 0..n { let v = self.eval(self.extra[args + 1 + i])?; self.open_vals.push(v); }
        let from = self.scratch.len();
        self.scratch_val(V::str(name, false), true)?;
        self.scratch.push(b'(');
        for i in 0..n as usize {
            if i > 0 { put(&mut self.scratch, b", "); }
            self.scratch_val(self.open_vals[mark + i], false)?;
        }
        self.scratch.push(b')');
        self.open_vals.truncate(mark);
        let id = self.intern_scratch(from);
        Ok(V::str(id, false))
    }
    #[inline(always)] fn builtin(&mut self, f: u8, a: [V; 4], n: u32) -> R<V> { unpack(self.builtin_packed(f, a, n)) }
    #[inline(never)] fn builtin_packed(&mut self, f: u8, a: [V; 4], n: u32) -> Packed { pack(self.builtin_body(f, a, n)) }
    #[inline(always)] fn builtin_body(&mut self, f: u8, a: [V; 4], n: u32) -> R<V> {
        let need = [0, 2, 2, 1, 1, 2, 1, 2, 1, 2, 2, 2, 2, 1][f as usize];
        if n < need { return err("missing argument"); }
        Ok(match f {
            1 => { let h = self.hash(a[1]); let i = self.find(a[0], a[1], h)?; if i == NONE { NULL } else { self.ents[i].v } }
            2 => { let h = self.hash(a[1]); V::bool(self.find(a[0], a[1], h)? != NONE) }
            3 | 4 => {
                if a[0].t() != T::Map { return err("not a map"); }
                let (m, mark) = (self.maps[a[0].aux()], self.open_vals.len());
                for i in m.start..m.start + m.len { let e = self.ents[i]; self.open_vals.push(if f == 3 { e.k } else { e.v }); }
                self.new_list(mark, COMMA)
            }
            5 => self.merge(a[0], a[1])?,
            6 => V::str(match a[0].t() { T::Num => S_NUMBER, T::Str => S_STRING, T::List => S_LIST, T::Map => S_MAP, T::Bool => S_BOOL, _ => S_NULL }, false),
            7 => {
                let len = self.len(a[0]) as f64;
                if a[1].t() != T::Num { return err("nth"); }
                let i = a[1].f();
                let i = if i < 0.0 { len + i } else { i - 1.0 };
                if i.fract() != 0.0 || i < 0.0 || i >= len { return err("nth"); }
                self.item(a[0], i as u32)
            }
            8 => V::num(self.len(a[0]) as f64, 0),
            9 => {
                for i in 0..self.len(a[0]) { let x = self.item(a[0], i); if self.eq(x, a[1]) { return Ok(V::num((i + 1) as f64, 0)); } }
                NULL
            }
            10 => {
                let len = (0..n).map(|i| self.len(a[i as usize])).min().unwrap();
                let outer = self.open_vals.len();
                for i in 0..len {
                    let mark = self.open_vals.len();
                    for j in 0..n { let v = self.item(a[j as usize], i); self.open_vals.push(v); }
                    let row = self.new_list(mark, SPACE);
                    self.open_vals.push(row);
                }
                self.new_list(outer, COMMA)
            }
            11 => {
                let mark = self.open_vals.len();
                for i in 0..self.len(a[0]) { let v = self.item(a[0], i); self.open_vals.push(v); }
                self.open_vals.push(a[1]);
                let sep = if a[0].t() == T::List { self.lists[a[0].aux()].sep } else if a[0].t() == T::Map { COMMA } else { UNDECIDED };
                self.new_list(mark, if sep == UNDECIDED { SPACE } else { sep })
            }
            12 => {
                if a[0].t() != T::Str || a[1].t() != T::Num || n > 2 && a[2].t() != T::Num { return err("str-slice"); }
                let len = self.str(a[0].aux()).len() as f64;
                let from = a[1].f();
                let from = if from > 0.0 { from - 1.0 } else if from == 0.0 { 0.0 } else { (len + from).max(0.0) };
                let to = if n > 2 { a[2].f() } else { -1.0 };
                let to = if to < 0.0 { len + to + 1.0 } else { to.min(len) };
                if from >= to { return Ok(V::str(0, a[0].flag() != 0)); }
                let mark = self.scratch.len();
                let (at, _) = self.spans[a[0].aux()];
                put(&mut self.scratch, &self.text[at as usize + from as usize..at as usize + to as usize]);
                let id = self.intern_scratch(mark);
                V::str(id, a[0].flag() != 0)
            }
            _ => if a[0].t() == T::Str { V::str(a[0].aux(), false) } else { a[0] },
        })
    }
    fn merge(&mut self, a: V, b: V) -> R<V> {
        if a.t() != T::Map { return if self.is_empty(a) { Ok(b) } else { err("not a map") }; }
        if b.t() != T::Map { return if self.is_empty(b) { Ok(a) } else { err("not a map") }; }
        let (x, y) = (self.maps[a.aux()], self.maps[b.aux()]);
        let start = self.ents.n();
        for i in 0..x.len { let e = self.ents[x.start + i]; self.ents.push(e); }
        'next: for i in 0..y.len {
            let e = self.ents[y.start + i];
            for j in start..start + x.len {
                if self.ents[j].hash == e.hash && self.eq(self.ents[j].k, e.k) { self.ents[j].v = e.v; continue 'next; }
            }
            self.ents.push(e);
        }
        let len = self.ents.n() - start;
        self.maps.push(Map { start, len });
        Ok(V::map(self.maps.n() - 1))
    }

    // ---- statements ----
    /// Returns whether a `@return` ran.
    fn run(&mut self, body: u32) -> R<bool> {
        for i in 1..=self.extra[body] { if self.exec(self.extra[body + i])? { return Ok(true); } }
        Ok(false)
    }
    fn exec(&mut self, s: u32) -> R<bool> {
        let x = self.stmts[s];
        match x.k {
            K::SetLocal => { let v = self.eval(x.b)?; let at = self.base + x.a; self.stack[at] = v; }
            K::SetGlobal => { let v = self.eval(x.b)?; self.globals[x.a] = v; }
            K::Return => { self.ret = self.eval(x.a)?; return Ok(true); }
            K::If => {
                let c = self.eval(x.a)?;
                if c.truthy() { return self.run(x.b); }
                if x.c != NONE { return self.run(x.c); }
            }
            K::Each => {
                let list = self.eval(x.b)?;
                let nvars = self.extra[x.a];
                for i in 0..self.len(list) {
                    if nvars == 1 {
                        let v = self.item(list, i);
                        let at = self.base + self.extra[x.a + 1];
                        self.stack[at] = v;
                    } else if list.t() == T::Map && nvars == 2 {
                        let e = self.ents[self.maps[list.aux()].start + i];
                        let (p, q) = (self.base + self.extra[x.a + 1], self.base + self.extra[x.a + 2]);
                        self.stack[p] = e.k; self.stack[q] = e.v;
                    } else {
                        let row = self.item(list, i);
                        let n = self.len(row);
                        for j in 0..nvars {
                            let v = if j < n { self.item(row, j) } else { NULL };
                            let at = self.base + self.extra[x.a + 1 + j];
                            self.stack[at] = v;
                        }
                    }
                    if self.run(x.c)? { return Ok(true); }
                }
            }
            K::For => {
                let (a, b) = (self.eval(x.b)?, self.eval(x.c)?);
                if a.t() != T::Num || b.t() != T::Num || a.f().fract() != 0.0 || b.f().fract() != 0.0 { return err("@for"); }
                let (mut i, last) = (a.f() as i64, b.f() as i64);
                let step = if i <= last { 1 } else { -1 };
                let end = if x.f != 0 { last + step } else { last };
                while i != end {
                    let at = self.base + x.a;
                    self.stack[at] = V::num(i as f64, a.aux());
                    if self.run(x.d)? { return Ok(true); }
                    i += step;
                }
            }
            K::Include => {
                if self.mixins[x.a] == NONE { return err("undefined mixin"); }
                let d = self.decls[self.mixins[x.a]];
                let base = self.bind(d, x.b)?;
                let (old_base, old_content, n) = (self.base, self.content, self.contents.0.len());
                if x.c != NONE {
                    self.contents.push(Content { body: x.c, base: old_base, prev: old_content });
                    self.content = n as u32;
                } else { self.content = NONE; }
                self.base = base;
                self.defaults(d, x.b)?;
                self.run(d.body)?;
                self.contents.0.truncate(n);
                self.content = old_content;
                self.base = old_base;
                self.sp = base;
            }
            K::Content => {
                if self.content != NONE {
                    let c = self.contents[self.content];
                    let (base, content) = (self.base, self.content);
                    self.base = c.base; self.content = c.prev;
                    self.run(c.body)?;
                    self.base = base; self.content = content;
                }
            }
            K::Rule => self.rule(x.a, x.b)?,
            K::Decl => {
                let from = self.scratch.len();
                self.interp_to_scratch(x.a)?;
                let v = self.eval(x.b)?;
                if self.blank(v) { self.scratch.truncate(from); return Ok(false); }
                self.start_decl(from)?;
                let mut out = std::mem::take(&mut self.out);
                self.put_val(&mut out, v, false)?;
                put(&mut out, b";\n");
                self.out = out;
            }
            K::Custom => {
                let from = self.scratch.len();
                self.interp_to_scratch(x.a)?;
                self.start_decl(from)?;
                self.interp_to_scratch(x.b)?;
                put(&mut self.out, &self.scratch[from..]);
                put(&mut self.out, b";\n");
                self.scratch.truncate(from);
            }
            K::Media => self.media(x.a, x.b)?,
            K::Comment => {
                if self.sel_len > 0 { return err("comment in a rule"); }
                self.node();
                self.group_end = false;
                if self.in_media { put(&mut self.out, b"  "); }
                let (at, n) = self.spans[x.a];
                put(&mut self.out, &self.text[at as usize..(at + n) as usize]);
                self.out.push(b'\n');
            }
            K::Func => self.funcs[x.a] = x.b,
            K::Mixin => self.mixins[x.a] = x.b,
            K::Error => return err("@error"),
        }
        Ok(false)
    }
    /// Starts a rule, comment or media query beside the previous one.
    fn node(&mut self) {
        if self.count > 0 && self.group_end { self.out.push(b'\n'); }
        self.count += 1;
        self.group_end = false;
    }
    /// Writes the property that `scratch` holds from `from` on.
    fn start_decl(&mut self, from: usize) -> R<()> {
        if self.sel_len == 0 { return err("declaration outside a rule"); }
        if !self.rule_open {
            self.node();
            if self.in_media { put(&mut self.out, b"  "); }
            for i in 0..self.sel_len {
                if i > 0 { put(&mut self.out, b", "); }
                let (at, n) = self.spans[self.sels[self.sel_start + i]];
                put(&mut self.out, &self.text[at as usize..(at + n) as usize]);
            }
            put(&mut self.out, b" {\n");
            self.rule_open = true;
        }
        put(&mut self.out, if self.in_media { b"    " } else { b"  " });
        put(&mut self.out, &self.scratch[from..]);
        put(&mut self.out, b": ");
        self.scratch.truncate(from);
        Ok(())
    }
    fn close_rule(&mut self) {
        if self.rule_open { put(&mut self.out, if self.in_media { b"  }\n" } else { b"}\n" }); self.rule_open = false; }
    }
    fn rule(&mut self, sel: u32, body: u32) -> R<()> {
        self.close_rule();
        let from = self.scratch.len();
        self.interp_to_scratch(sel)?;
        let (old_start, old_len) = (self.sel_start, self.sel_len);
        let start = self.sels.n();
        if old_len == 0 && !self.scratch[from..].contains(&b',') {
            let id = self.intern_scratch(from);
            self.sels.push(id);
        } else {
            let end = self.scratch.len();
            let mut at = from;
            while at < end {
                let mut to = at;
                while to < end && self.scratch[to] != b',' { to += 1; }
                let (mut p, mut q) = (at, to);
                while p < q && is_ws(self.scratch[p]) { p += 1; }
                while q > p && is_ws(self.scratch[q - 1]) { q -= 1; }
                for i in 0..old_len.max(1) {
                    let mark = self.scratch.len();
                    let mut has_parent = false;
                    if old_len > 0 {
                        let (o, n) = self.spans[self.sels[old_start + i]];
                        let parent = o as usize..(o + n) as usize;
                        for j in p..q {
                            let c = self.scratch[j];
                            if c == b'&' { has_parent = true; put(&mut self.scratch, &self.text[parent.clone()]); } else { self.scratch.push(c); }
                        }
                        if !has_parent {
                            self.scratch.truncate(mark);
                            put(&mut self.scratch, &self.text[parent]);
                            self.scratch.push(b' ');
                            self.scratch.extend_from_within(p..q);
                        }
                    } else { self.scratch.extend_from_within(p..q); }
                    let id = self.intern_scratch(mark);
                    self.sels.push(id);
                }
                at = to + 1;
            }
            self.scratch.truncate(from);
        }
        self.sel_start = start;
        self.sel_len = self.sels.n() - start;
        self.run(body)?;
        self.close_rule();
        self.sels.0.truncate(start as usize);
        self.sel_start = old_start; self.sel_len = old_len;
        if old_len == 0 && !self.in_media && self.count > 0 { self.group_end = true; }
        Ok(())
    }
    fn media(&mut self, query: u32, body: u32) -> R<()> {
        if self.in_media || self.sel_len > 0 { return err("nested @media"); }
        let from = self.scratch.len();
        self.interp_to_scratch(query)?;
        let (at, count, group_end) = (self.out.len(), self.count, self.group_end);
        self.node();
        put(&mut self.out, b"@media ");
        put(&mut self.out, &self.scratch[from..]);
        put(&mut self.out, b" {\n");
        self.scratch.truncate(from);
        self.count = 0; self.group_end = false; self.in_media = true;
        self.run(body)?;
        self.in_media = false;
        if self.count == 0 { self.out.truncate(at); self.count = count; self.group_end = group_end; }
        else { put(&mut self.out, b"}\n"); self.count = count + 1; self.group_end = false; }
        Ok(())
    }

    fn compile(&mut self, src: &[u8]) -> R<()> {
        self.src.extend_from_slice(src);
        self.src.extend_from_slice(&[0, 0]);
        self.intern_raw(b"");
        for n in NAMES { self.intern_raw(n.as_bytes()); }
        let body = self.p_body(0)?;
        self.sp = self.max_slot;
        self.run(body)?;
        Ok(())
    }
}

#[cfg(mimalloc)]
mod alloc {
    extern "C" { fn mi_malloc(n: usize) -> *mut u8; fn mi_free(p: *mut u8); fn mi_realloc(p: *mut u8, n: usize) -> *mut u8; }
    pub struct Mi;
    unsafe impl std::alloc::GlobalAlloc for Mi {
        unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 { mi_malloc(l.size()) }
        unsafe fn dealloc(&self, p: *mut u8, _: std::alloc::Layout) { mi_free(p) }
        unsafe fn realloc(&self, p: *mut u8, _: std::alloc::Layout, n: usize) -> *mut u8 { mi_realloc(p, n) }
    }
    #[global_allocator] static G: Mi = Mi;
}

/// mini FILE            prints the CSS
/// mini FILE N keep     compiles N times, keeping the arrays, and prints nanoseconds
/// mini FILE N fresh    the same, starting from nothing each time
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let src = std::fs::read(&args[1]).unwrap();
    let mut e = Engine::new();
    let die = |e: Box<String>| -> ! { eprintln!("Error: {e}"); std::process::exit(1) };
    if args.len() < 3 {
        if let Err(m) = e.compile(&src) { die(m) }
        use std::io::Write;
        std::io::stdout().write_all(&e.out).unwrap();
        return;
    }
    let n: usize = args[2].parse().unwrap();
    let fresh = args[3] == "fresh";
    let mut times = Vec::with_capacity(n);
    let mut total = 0;
    for _ in 0..n {
        let t = Instant::now();
        if fresh { e = Engine::new(); } else { e.reset(); }
        if let Err(m) = e.compile(&src) { die(m) }
        times.push(t.elapsed().as_nanos() as u64);
        total += e.out.len();
    }
    let half = &mut times[n / 2..];
    half.sort_unstable();
    println!("{} {} {}", half[half.len() / 2], half[0], total / n);
}
