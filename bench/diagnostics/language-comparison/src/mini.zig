// The Zig version of mini.rs. Same design, function by function.
extern fn malloc(n: usize) ?*anyopaque;
extern fn realloc(p: ?*anyopaque, n: usize) ?*anyopaque;
extern fn free(p: ?*anyopaque) void;
extern fn write(fd: c_int, p: [*]const u8, n: usize) isize;
extern fn open(path: [*:0]const u8, flags: c_int, ...) c_int;
extern fn read(fd: c_int, p: [*]u8, n: usize) isize;
extern fn printf(f: [*:0]const u8, ...) c_int;
extern fn atoi(s: [*:0]const u8) c_int;
extern fn exit(c: c_int) noreturn;
extern fn clock_gettime_nsec_np(clock: c_int) u64;

fn A(comptime Item: type) type {
    return struct {
        items: []Item = &.{},
        cap: usize = 0,
        const Self = @This();
        inline fn n(self: *const Self) u32 { return @intCast(self.items.len); }
        noinline fn grow(self: *Self, need: usize) void {
            var c = @max(self.cap * 2, 64);
            while (c < need) c *= 2;
            const p = realloc(if (self.cap == 0) null else @ptrCast(self.items.ptr), c * @sizeOf(Item)) orelse exit(2);
            self.items.ptr = @ptrCast(@alignCast(p));
            self.cap = c;
        }
        inline fn reserve(self: *Self, extra: usize) void { if (self.items.len + extra > self.cap) self.grow(self.items.len + extra); }
        inline fn push(self: *Self, v: Item) void {
            self.reserve(1);
            const l = self.items.len;
            self.items.len = l + 1;
            self.items[l] = v;
        }
        inline fn append(self: *Self, s: []const Item) void {
            self.reserve(s.len);
            const l = self.items.len;
            self.items.len = l + s.len;
            @memcpy(self.items[l..], s);
        }
        /// Appends a part of itself.
        inline fn appendOwn(self: *Self, from: usize, to: usize) void {
            self.reserve(to - from);
            const l = self.items.len;
            self.items.len = l + to - from;
            @memcpy(self.items[l..], self.items[from..to]);
        }
        fn resize(self: *Self, len: usize, v: Item) void {
            const l = self.items.len;
            if (len > l) { self.reserve(len - l); self.items.len = len; @memset(self.items[l..], v); } else self.items.len = len;
        }
        inline fn cut(self: *Self, len: usize) void { self.items.len = len; }
        fn deinit(self: *Self) void { if (self.cap != 0) free(@ptrCast(self.items.ptr)); }
    };
}
const Bytes = A(u8);

const NONE: u32 = 0xffff_ffff;
const Err = error{Sass};
var message: [*:0]const u8 = "";
fn err(m: [*:0]const u8) Err { @branchHint(.cold); message = m; return error.Sass; }

const T = enum(u8) { undef, null, bool, num, str, list, map };
/// The type, the quote flag and the text, list or map number, in one word; then a number's bits.
const V = extern struct {
    head: u64, bits: u64,
    inline fn new(k: T, fl: u8, a: u32, b: u64) V { return .{ .head = @as(u64, @intFromEnum(k)) | @as(u64, fl) << 8 | @as(u64, a) << 32, .bits = b }; }
    inline fn t(v: V) T { return @enumFromInt(@as(u8, @truncate(v.head))); }
    inline fn flag(v: V) u8 { return @truncate(v.head >> 8); }
    inline fn aux(v: V) u32 { return @truncate(v.head >> 32); }
    inline fn num(n: f64, unit: u32) V { return new(.num, 0, unit, @bitCast(n)); }
    inline fn str(id: u32, quoted: bool) V { return new(.str, @intFromBool(quoted), id, 0); }
    inline fn boolean(b: bool) V { return new(.bool, 0, 0, @intFromBool(b)); }
    inline fn list(i: u32) V { return new(.list, 0, i, 0); }
    inline fn map(i: u32) V { return new(.map, 0, i, 0); }
    inline fn f(v: V) f64 { return @bitCast(v.bits); }
    inline fn truthy(v: V) bool { return !(v.t() == .null or v.t() == .bool and v.bits == 0); }
};
/// A V or an error: the C calling convention returns the two words in registers.
const FAILED: u64 = 7;
inline fn pack(r: Err!V) V { return r catch .{ .head = FAILED, .bits = 0 }; }
inline fn unpack(r: V) Err!V { return if (r.head == FAILED) error.Sass else r; }
const NULL = V.new(.null, 0, 0, 0);
const UNDEF = V.new(.undef, 0, 0, 0);
const UNDECIDED = 0; const SPACE = 1; const COMMA = 2;
const List = struct { start: u32, len: u32, sep: u8 };
const Map = struct { start: u32, len: u32 };
const Ent = struct { hash: u64, k: V, v: V };
const EK = enum(u8) { lit, local, global, and_, or_, not, neg, bin, if_, call, builtin, list, map, interp };
const Expr = extern struct { k: EK, f: u8, a: u32, b: u32, c: u32 };
const SK = enum(u8) { set_local, set_global, rule, decl, custom, each, if_, for_, return_, include, content, media, comment, func, mixin, error_ };
const Stmt = extern struct { k: SK, f: u8, a: u32, b: u32, c: u32, d: u32 };
const Decl = struct { params: u32, nparams: u32, nslots: u32, body: u32 };
const Content = struct { body: u32, base: u32, prev: u32 };
const Span = struct { at: u32, n: u32 };
const Local = struct { name: u32, slot: u32 };
const ADD = 0; const SUB = 1; const MUL = 2; const EQ = 3; const NE = 4; const LT = 5; const LE = 6; const GT = 7; const GE = 8;

const NAMES = [_][]const u8{ "map-get", "map-has-key", "map-keys", "map-values", "map-merge", "type-of", "nth", "length", "index", "zip", "append", "str-slice", "unquote", "if", "true", "false", "null", "number", "string", "list", "map", "bool", "!important", "-" };
const B_LAST = 13; const S_IF = 14; const S_TRUE = 15; const S_FALSE = 16; const S_NULL = 17; const S_NUMBER = 18;
const S_STRING = 19; const S_LIST = 20; const S_MAP = 21; const S_BOOL = 22; const S_IMPORTANT = 23;

inline fn mix(a: u64, b: u64) u64 {
    const r = @as(u128, a ^ 0x9e37_79b9_7f4a_7c15) *% @as(u128, b ^ 0xe703_7ed1_a0b4_28db);
    return @as(u64, @truncate(r)) ^ @as(u64, @truncate(r >> 64));
}
inline fn r8(p: [*]const u8) u64 { return @as(*align(1) const u64, @ptrCast(p)).*; }
inline fn r4(p: [*]const u8) u64 { return @as(*align(1) const u32, @ptrCast(p)).*; }
inline fn hashBytes(s: []const u8) u32 {
    var h: u64 = s.len;
    var p = s.ptr;
    var rest = s.len;
    while (rest > 16) { h = mix(h ^ r8(p), r8(p + 8)); p += 16; rest -= 16; }
    var a: u64 = 0;
    var b: u64 = 0;
    if (rest >= 8) { a = r8(p); b = r8(p + rest - 8); }
    else if (rest >= 4) { a = r4(p); b = r4(p + rest - 4); }
    else if (rest > 0) a = @as(u64, p[0]) | @as(u64, p[rest / 2]) << 8 | @as(u64, p[rest - 1]) << 16;
    return @truncate(mix(h ^ a, b));
}
inline fn put(out: *Bytes, s: []const u8) void {
    const n = s.len;
    if (n > 32) { out.append(s); return; }
    out.reserve(32);
    const f = s.ptr;
    const t = out.items.ptr + out.items.len;
    if (n >= 16) {
        @as(*align(1) u128, @ptrCast(t)).* = @as(*align(1) const u128, @ptrCast(f)).*;
        @as(*align(1) u128, @ptrCast(t + n - 16)).* = @as(*align(1) const u128, @ptrCast(f + n - 16)).*;
    } else if (n >= 8) {
        @as(*align(1) u64, @ptrCast(t)).* = r8(f);
        @as(*align(1) u64, @ptrCast(t + n - 8)).* = r8(f + n - 8);
    } else if (n >= 4) {
        @as(*align(1) u32, @ptrCast(t)).* = @truncate(r4(f));
        @as(*align(1) u32, @ptrCast(t + n - 4)).* = @truncate(r4(f + n - 4));
    } else if (n > 0) { t[0] = f[0]; t[n / 2] = f[n / 2]; t[n - 1] = f[n - 1]; }
    out.items.len += n;
}
inline fn same(a: []const u8, b: []const u8) bool {
    if (a.len != b.len) return false;
    return memcmp(a.ptr, b.ptr, a.len) == 0;
}
extern fn memcmp(a: [*]const u8, b: [*]const u8, n: usize) c_int;
inline fn feq(a: f64, b: f64) bool { return a == b or @abs(a - b) <= 1e-11 and @round(a * 1e11) == @round(b * 1e11); }
inline fn isDigit(c: u8) bool { return c >= '0' and c <= '9'; }
inline fn isAlpha(c: u8) bool { return (c | 32) >= 'a' and (c | 32) <= 'z'; }
inline fn isIdent(c: u8) bool { return isAlpha(c) or isDigit(c) or c == '-' or c == '_' or c >= 0x80; }
inline fn isWs(c: u8) bool { return c == ' ' or c == '\n' or c == '\t' or c == '\r'; }

fn putNum(out: *Bytes, n: f64) Err!void {
    const a = @abs(n);
    if (!(a < 1e5)) return err("large number");
    const s = a * 1e10;
    const rounded = @round(s);
    if (@abs(@abs(s - rounded) - 0.5) < 1e-5 and @trunc(a) != a) return err("a tie in the eleventh decimal");
    const r: u64 = @intFromFloat(rounded);
    if (r == 0) { out.push('0'); return; }
    if (n < 0) out.push('-');
    var int = r / 10_000_000_000;
    var frac = r % 10_000_000_000;
    if (int < 10) out.push('0' + @as(u8, @intCast(int))) else {
        var buf: [8]u8 = undefined;
        var at: usize = 8;
        while (int > 0) { at -= 1; buf[at] = '0' + @as(u8, @intCast(int % 10)); int /= 10; }
        out.append(buf[at..]);
    }
    if (frac != 0) {
        var digits: usize = 10;
        while (frac % 100 == 0) { frac /= 100; digits -= 2; }
        if (frac % 10 == 0) { frac /= 10; digits -= 1; }
        const at = out.items.len;
        out.resize(at + 1 + digits, '.');
        var i = digits;
        while (i >= 1) : (i -= 1) { out.items[at + i] = '0' + @as(u8, @intCast(frac % 10)); frac /= 10; }
    }
}

const Engine = struct {
    src: Bytes = .{}, pos: usize = 0,
    text: Bytes = .{}, spans: A(Span) = .{}, hashes: A(u32) = .{}, table: A(u32) = .{},
    exprs: A(Expr) = .{}, stmts: A(Stmt) = .{}, extra: A(u32) = .{}, consts: A(V) = .{}, decls: A(Decl) = .{},
    globals_of: A(u32) = .{}, funcs_of: A(u32) = .{}, mixins_of: A(u32) = .{}, declared: A(bool) = .{},
    locals: A(Local) = .{}, next_slot: u32 = 0, max_slot: u32 = 0, in_callable: bool = false, depth: u32 = 0, open_items: A(u32) = .{},
    globals: A(V) = .{}, funcs: A(u32) = .{}, mixins: A(u32) = .{}, stack: A(V) = .{}, base: u32 = 0, sp: u32 = 0, ret: V = NULL,
    vals: A(V) = .{}, lists: A(List) = .{}, ents: A(Ent) = .{}, maps: A(Map) = .{}, open_vals: A(V) = .{},
    contents: A(Content) = .{}, content: u32 = NONE,
    scratch: Bytes = .{}, out: Bytes = .{}, sels: A(u32) = .{}, sel_start: u32 = 0, sel_len: u32 = 0,
    rule_open: bool = false, in_media: bool = false, count: u32 = 0, group_end: bool = false,

    fn init(e: *Engine) void { e.* = .{}; e.table.resize(4096, 0); e.stack.resize(16384, UNDEF); }
    fn deinit(e: *Engine) void {
        inline for (.{ "table", "stack", "src", "text", "spans", "hashes", "exprs", "stmts", "extra", "consts", "decls", "globals_of", "funcs_of", "mixins_of", "declared", "locals", "open_items", "globals", "funcs", "mixins", "vals", "lists", "ents", "maps", "open_vals", "contents", "scratch", "out", "sels" }) |f| @field(e, f).deinit();
    }
    fn reset(e: *Engine) void {
        @memset(e.table.items, 0);
        inline for (.{ "src", "text", "spans", "hashes", "exprs", "stmts", "extra", "consts", "decls", "globals_of", "funcs_of", "mixins_of", "declared", "locals", "open_items", "globals", "funcs", "mixins", "vals", "lists", "ents", "maps", "open_vals", "contents", "scratch", "out", "sels" }) |f| @field(e, f).cut(0);
        e.pos = 0; e.next_slot = 0; e.max_slot = 0; e.in_callable = false; e.depth = 0; e.base = 0; e.sp = 0; e.content = NONE;
        e.sel_start = 0; e.sel_len = 0; e.rule_open = false; e.in_media = false; e.count = 0; e.group_end = false;
    }

    // ---- text ----
    inline fn str(e: *const Engine, id: u32) []const u8 { const s = e.spans.items[id]; return e.text.items[s.at..][0..s.n]; }
    fn intern(e: *Engine, s: []const u8) u32 {
        const h = hashBytes(s);
        var mask = e.table.n() - 1;
        var i = h & mask;
        while (true) {
            const x = e.table.items[i];
            if (x == 0) break;
            if (e.hashes.items[x - 1] == h and same(e.str(x - 1), s)) return x - 1;
            i = (i + 1) & mask;
        }
        const id = e.spans.n();
        e.spans.push(.{ .at = e.text.n(), .n = @intCast(s.len) });
        e.hashes.push(h);
        put(&e.text, s);
        if ((id + 1) * 2 > e.table.n()) {
            const size = e.table.items.len * 2;
            e.table.cut(0);
            e.table.resize(size, 0);
            mask = @intCast(size - 1);
            for (0..id) |j| {
                var k = e.hashes.items[j] & mask;
                while (e.table.items[k] != 0) k = (k + 1) & mask;
                e.table.items[k] = @intCast(j + 1);
            }
            i = h & mask;
            while (e.table.items[i] != 0) i = (i + 1) & mask;
        }
        e.table.items[i] = id + 1;
        return id;
    }
    fn internSrc(e: *Engine, from: usize, to: usize) u32 { return e.intern(e.src.items[from..to]); }
    fn internScratch(e: *Engine, from: usize) u32 {
        const id = e.intern(e.scratch.items[from..]);
        e.scratch.cut(from);
        return id;
    }
    fn indexOf(of: *A(u32), id: u32, next: u32) struct { u32, bool } {
        if (id >= of.n()) of.resize(id + 1, 0);
        if (of.items[id] != 0) return .{ of.items[id] - 1, false };
        of.items[id] = next + 1;
        return .{ next, true };
    }
    fn global(e: *Engine, name: u32) u32 {
        const i, const new = indexOf(&e.globals_of, name, e.globals.n());
        if (new) { e.globals.push(UNDEF); e.declared.push(false); }
        return i;
    }
    fn func(e: *Engine, name: u32) u32 {
        const i, const new = indexOf(&e.funcs_of, name, e.funcs.n());
        if (new) e.funcs.push(NONE);
        return i;
    }
    fn mixin(e: *Engine, name: u32) u32 {
        const i, const new = indexOf(&e.mixins_of, name, e.mixins.n());
        if (new) e.mixins.push(NONE);
        return i;
    }

    // ---- parser ----
    inline fn at(e: *const Engine, i: usize) u8 { return e.src.items[i]; }
    inline fn cur(e: *const Engine) u8 { return e.src.items[e.pos]; }
    fn ws(e: *Engine) void {
        while (true) {
            const c = e.cur();
            if (isWs(c)) e.pos += 1
            else if (c == '/' and e.at(e.pos + 1) == '/') { while (e.cur() != '\n' and e.cur() != 0) e.pos += 1; }
            else return;
        }
    }
    fn expect(e: *Engine, c: u8) Err!void { e.ws(); if (e.cur() != c) return err("unexpected character"); e.pos += 1; }
    fn end(e: *Engine) Err!void { e.ws(); if (e.cur() != '}') try e.expect(';'); }
    fn expr(e: *Engine, k: EK, f: u8, a: u32, b: u32, c: u32) u32 { e.exprs.push(.{ .k = k, .f = f, .a = a, .b = b, .c = c }); return e.exprs.n() - 1; }
    fn stmt(e: *Engine, k: SK, f: u8, a: u32, b: u32, c: u32, d: u32) u32 { e.stmts.push(.{ .k = k, .f = f, .a = a, .b = b, .c = c, .d = d }); return e.stmts.n() - 1; }
    fn lit(e: *Engine, v: V) u32 { e.consts.push(v); return e.expr(.lit, 0, e.consts.n() - 1, 0, 0); }
    fn close(e: *Engine, mark: usize) u32 {
        const p = e.extra.n();
        e.extra.push(@intCast(e.open_items.items.len - mark));
        e.extra.append(e.open_items.items[mark..]);
        e.open_items.cut(mark);
        return p;
    }
    fn word(e: *Engine) Err!u32 {
        const from = e.pos;
        while (isIdent(e.cur())) e.pos += 1;
        if (from == e.pos) return err("expected a name");
        return e.internSrc(from, e.pos);
    }
    fn local(e: *const Engine, name: u32) ?u32 {
        var i = e.locals.items.len;
        while (i > 0) { i -= 1; if (e.locals.items[i].name == name) return e.locals.items[i].slot; }
        return null;
    }
    fn declare(e: *Engine, name: u32) u32 {
        const slot = e.next_slot;
        e.next_slot += 1;
        e.max_slot = @max(e.max_slot, e.next_slot);
        e.locals.push(.{ .name = name, .slot = slot });
        return slot;
    }
    fn varName(e: *Engine) Err!u32 { try e.expect('$'); return e.word(); }
    fn starts_with(e: *const Engine, k: []const u8) bool {
        const rest = e.src.items[e.pos..];
        return rest.len > k.len and memcmp(rest.ptr, k.ptr, k.len) == 0;
    }
    fn kw(e: *const Engine, k: []const u8) bool { return e.starts_with(k) and !isIdent(e.at(e.pos + k.len)); }

    fn pComma(e: *Engine) Err!u32 {
        const first = try e.pSpace();
        e.ws();
        if (e.cur() != ',') return first;
        return e.pCommas(first);
    }
    fn pCommas(e: *Engine, first: u32) Err!u32 {
        const mark = e.open_items.items.len;
        e.open_items.push(first);
        while (e.cur() == ',') {
            e.pos += 1;
            e.ws();
            switch (e.cur()) { ')', ';', '{', '}' => break, else => {} }
            e.open_items.push(try e.pSpace());
            e.ws();
        }
        return e.expr(.list, COMMA, e.close(mark), 0, 0);
    }
    fn starts(e: *const Engine) bool {
        const c = e.cur();
        if (isIdent(c)) return true;
        return switch (c) { '.', '#', '$', '"', '\'', '(', '+' => true, '!' => e.at(e.pos + 1) != '=', else => false };
    }
    fn pSpace(e: *Engine) Err!u32 {
        const first = try e.pOr();
        e.ws();
        if (!e.starts()) return first;
        const mark = e.open_items.items.len;
        e.open_items.push(first);
        while (e.starts()) { e.open_items.push(try e.pOr()); e.ws(); }
        return e.expr(.list, SPACE, e.close(mark), 0, 0);
    }
    fn pOr(e: *Engine) Err!u32 {
        var a = try e.pAnd();
        while (true) {
            e.ws();
            if (e.cur() != 'o' or !e.kw("or")) return a;
            e.pos += 2; e.ws();
            a = e.expr(.or_, 0, a, try e.pAnd(), 0);
        }
    }
    fn pAnd(e: *Engine) Err!u32 {
        var a = try e.pEq();
        while (true) {
            e.ws();
            if (e.cur() != 'a' or !e.kw("and")) return a;
            e.pos += 3; e.ws();
            a = e.expr(.and_, 0, a, try e.pEq(), 0);
        }
    }
    fn pEq(e: *Engine) Err!u32 {
        var a = try e.pRel();
        while (true) {
            e.ws();
            const c = e.cur();
            if ((c != '=' and c != '!') or e.at(e.pos + 1) != '=') return a;
            e.pos += 2; e.ws();
            a = e.expr(.bin, if (c == '=') EQ else NE, a, try e.pRel(), 0);
        }
    }
    fn pRel(e: *Engine) Err!u32 {
        var a = try e.pAdd();
        while (true) {
            e.ws();
            const c = e.cur();
            if (c != '<' and c != '>') return a;
            e.pos += 1;
            var op: u8 = if (c == '<') LT else GT;
            if (e.cur() == '=') { op += 1; e.pos += 1; }
            e.ws();
            a = e.expr(.bin, op, a, try e.pAdd(), 0);
        }
    }
    fn pAdd(e: *Engine) Err!u32 {
        var a = try e.pMul();
        while (true) {
            e.ws();
            const c = e.cur();
            if (c != '+' and c != '-') return a;
            if (isWs(e.at(e.pos - 1)) and !isWs(e.at(e.pos + 1))) return a;
            e.pos += 1; e.ws();
            a = e.expr(.bin, if (c == '+') ADD else SUB, a, try e.pMul(), 0);
        }
    }
    fn pMul(e: *Engine) Err!u32 {
        var a = try e.pUnary();
        while (true) {
            e.ws();
            if (e.cur() == '/') return err("division");
            if (e.cur() != '*') return a;
            e.pos += 1; e.ws();
            a = e.expr(.bin, MUL, a, try e.pUnary(), 0);
        }
    }
    fn pUnary(e: *Engine) Err!u32 {
        const c = e.cur();
        const d = e.at(e.pos + 1);
        if (c == 'n' and e.kw("not")) { e.pos += 3; e.ws(); return e.expr(.not, 0, try e.pUnary(), 0, 0); }
        if (c == '-' and (d == '$' or d == '(')) { e.pos += 1; return e.expr(.neg, 0, try e.pUnary(), 0, 0); }
        if (isDigit(c) or c == '.' or (c == '-' or c == '+') and (isDigit(d) or d == '.')) return e.pNumber();
        switch (c) {
            '$' => {
                e.pos += 1;
                const name = try e.word();
                if (e.local(name)) |slot| return e.expr(.local, 0, slot, 0, 0);
                return e.expr(.global, 0, e.global(name), name, 0);
            },
            '(' => return e.pParen(),
            '"', '\'' => return e.pString(),
            '!' => {
                e.pos += 1; e.ws();
                if (!e.kw("important")) return err("unknown flag");
                e.pos += 9;
                return e.lit(V.str(S_IMPORTANT, false));
            },
            else => {},
        }
        if (c == '#' and d != '{') {
            const from = e.pos;
            e.pos += 1;
            while (isIdent(e.cur())) e.pos += 1;
            return e.lit(V.str(e.internSrc(from, e.pos), false));
        }
        if (isIdent(c) or c == '#') return e.pIdent();
        return err("expected an expression");
    }
    fn pNumber(e: *Engine) Err!u32 {
        const neg = e.cur() == '-';
        if (neg or e.cur() == '+') e.pos += 1;
        var m: u64 = 0;
        var digits: u32 = 0;
        var decimals: usize = 0;
        while (isDigit(e.cur())) { m = m *% 10 +% (e.cur() - '0'); digits += 1; e.pos += 1; }
        if (e.cur() == '.') {
            e.pos += 1;
            while (isDigit(e.cur())) { m = m *% 10 +% (e.cur() - '0'); digits += 1; decimals += 1; e.pos += 1; }
        }
        if (digits > 18 or m >= 1 << 53) return err("long number");
        const P = [_]f64{ 1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18 };
        var n = @as(f64, @floatFromInt(m)) / P[decimals];
        if (neg) n = -n;
        const from = e.pos;
        if (e.cur() == '%') { e.pos += 1; } else while (isAlpha(e.cur())) { e.pos += 1; }
        return e.lit(V.num(n, if (from == e.pos) 0 else e.internSrc(from, e.pos)));
    }
    fn pParen(e: *Engine) Err!u32 {
        e.pos += 1; e.ws();
        if (e.cur() == ')') { e.pos += 1; return e.expr(.list, UNDECIDED, e.close(e.open_items.items.len), 0, 0); }
        const first = try e.pSpace();
        e.ws();
        var x = first;
        if (e.cur() == ':') {
            const mark = e.open_items.items.len;
            e.pos += 1; e.ws();
            const v0 = try e.pSpace();
            e.open_items.push(first); e.open_items.push(v0);
            e.ws();
            while (e.cur() == ',') {
                e.pos += 1; e.ws();
                if (e.cur() == ')') break;
                const k = try e.pSpace();
                try e.expect(':'); e.ws();
                const v = try e.pSpace();
                e.open_items.push(k); e.open_items.push(v);
                e.ws();
            }
            x = e.expr(.map, 0, e.close(mark), 0, 0);
        } else if (e.cur() == ',') x = try e.pCommas(first);
        try e.expect(')');
        return x;
    }
    fn flush(e: *Engine, from: usize, to: usize) void { if (from < to) e.open_items.push(e.lit(V.str(e.internSrc(from, to), false))); }
    fn pHole(e: *Engine) Err!void {
        e.pos += 2; e.ws();
        e.open_items.push(try e.pComma());
        try e.expect('}');
    }
    fn interp(e: *Engine, mark: usize, quoted: bool) u32 {
        const n = e.open_items.items.len - mark;
        if (n == 0) return e.lit(V.str(0, quoted));
        if (n == 1) {
            const x = e.exprs.items[e.open_items.items[mark]];
            if (x.k == .lit and e.consts.items[x.a].t() == .str) {
                e.open_items.cut(mark);
                return e.lit(V.str(e.consts.items[x.a].aux(), quoted));
            }
        }
        return e.expr(.interp, @intFromBool(quoted), e.close(mark), 0, 0);
    }
    fn pString(e: *Engine) Err!u32 {
        const q = e.cur();
        e.pos += 1;
        const mark = e.open_items.items.len;
        var from = e.pos;
        while (true) {
            const c = e.cur();
            if (c == q) break;
            if (c == '\\' or c == '\n' or c == 0) return err("string");
            if (c == '#' and e.at(e.pos + 1) == '{') { e.flush(from, e.pos); try e.pHole(); from = e.pos; continue; }
            e.pos += 1;
        }
        e.flush(from, e.pos);
        e.pos += 1;
        return e.interp(mark, true);
    }
    fn pIdent(e: *Engine) Err!u32 {
        var from = e.pos;
        while (isIdent(e.cur())) e.pos += 1;
        if (e.cur() == '(') return e.pCall(e.internSrc(from, e.pos));
        if (e.cur() != '#' or e.at(e.pos + 1) != '{') {
            const id = e.internSrc(from, e.pos);
            return e.lit(switch (id) { S_TRUE => V.boolean(true), S_FALSE => V.boolean(false), S_NULL => NULL, else => V.str(id, false) });
        }
        const mark = e.open_items.items.len;
        while (true) {
            if (isIdent(e.cur())) e.pos += 1
            else if (e.cur() == '#' and e.at(e.pos + 1) == '{') { e.flush(from, e.pos); try e.pHole(); from = e.pos; }
            else break;
        }
        e.flush(from, e.pos);
        return e.interp(mark, false);
    }
    fn pArgs(e: *Engine) Err!u32 {
        try e.expect('(');
        const mark = e.open_items.items.len;
        e.ws();
        while (e.cur() != ')') {
            e.open_items.push(try e.pSpace());
            e.ws();
            if (e.cur() == ',') { e.pos += 1; e.ws(); } else if (e.cur() != ')') return err("argument");
        }
        e.pos += 1;
        return e.close(mark);
    }
    fn pCall(e: *Engine, name: u32) Err!u32 {
        const args = try e.pArgs();
        const x = e.extra.items;
        const n = x[args];
        if (name == S_IF) {
            if (n != 3) return err("if() needs three arguments");
            return e.expr(.if_, 0, x[args + 1], x[args + 2], x[args + 3]);
        }
        if (name >= 1 and name <= B_LAST) {
            if (n > 4) return err("too many arguments");
            return e.expr(.builtin, @intCast(name), args, 0, 0);
        }
        return e.expr(.call, 0, e.func(name), args, name);
    }
    fn pText(e: *Engine, stop: u8, stop2: u8) Err!u32 {
        e.ws();
        const mark = e.open_items.items.len;
        var from = e.pos;
        while (true) {
            const c = e.cur();
            if (c == stop or c == stop2) break;
            if (c == 0) return err("unexpected end");
            if (c == '#' and e.at(e.pos + 1) == '{') { e.flush(from, e.pos); try e.pHole(); from = e.pos; continue; }
            e.pos += 1;
        }
        var to = e.pos;
        while (to > from and isWs(e.at(to - 1))) to -= 1;
        e.flush(from, to);
        return e.interp(mark, false);
    }
    fn pMedia(e: *Engine) Err!u32 {
        const mark = e.open_items.items.len;
        e.ws();
        var from = e.pos;
        while (e.cur() != '{') {
            if (e.cur() == '(') {
                while (e.cur() != ':') { if (e.cur() == ')' or e.cur() == 0) return err("media query"); e.pos += 1; }
                e.pos += 1;
                if (e.cur() != ' ') return err("media query");
                e.pos += 1;
                e.flush(from, e.pos);
                e.open_items.push(try e.pSpace());
                e.ws();
                from = e.pos;
                try e.expect(')');
            } else if (e.cur() == 0) { return err("media query"); } else e.pos += 1;
        }
        var to = e.pos;
        while (to > from and isWs(e.at(to - 1))) to -= 1;
        e.flush(from, to);
        return e.interp(mark, false);
    }
    fn pBody(e: *Engine, stop: u8) Err!u32 {
        const mark = e.open_items.items.len;
        while (true) {
            e.ws();
            if (e.cur() == stop) break;
            if (e.cur() == ';') { e.pos += 1; continue; }
            if (e.cur() == 0) return err("unexpected end");
            e.open_items.push(try e.pStmt());
        }
        return e.close(mark);
    }
    fn pBlock(e: *Engine) Err!u32 {
        try e.expect('{');
        const n = e.locals.items.len;
        const slot = e.next_slot;
        e.depth += 1;
        const b = try e.pBody('}');
        e.pos += 1;
        e.depth -= 1;
        e.locals.cut(n);
        e.next_slot = slot;
        return b;
    }
    fn pStmt(e: *Engine) Err!u32 {
        switch (e.cur()) {
            '$' => {
                const name = try e.varName();
                try e.expect(':'); e.ws();
                const x = try e.pComma();
                try e.end();
                if (e.local(name)) |slot| return e.stmt(.set_local, 0, slot, x, 0, 0);
                if (!e.in_callable) {
                    const g = e.global(name);
                    if (e.depth == 0 or e.declared.items[g]) { e.declared.items[g] = true; return e.stmt(.set_global, 0, g, x, 0, 0); }
                }
                return e.stmt(.set_local, 0, e.declare(name), x, 0, 0);
            },
            '@' => { e.pos += 1; return e.pAt(); },
            '/' => {
                const from = e.pos;
                e.pos += 2;
                while (!(e.cur() == '*' and e.at(e.pos + 1) == '/')) { if (e.cur() == 0) return err("comment"); e.pos += 1; }
                e.pos += 2;
                return e.stmt(.comment, 0, e.internSrc(from, e.pos), 0, 0, 0);
            },
            else => {},
        }
        if (e.cur() == '-' and e.at(e.pos + 1) == '-') {
            const p = try e.pText(':', ';');
            try e.expect(':');
            const v = try e.pText(';', '}');
            try e.end();
            return e.stmt(.custom, 0, p, v, 0, 0);
        }
        var i = e.pos;
        var holes: u32 = 0;
        const rule_next = while (true) : (i += 1) {
            switch (e.at(i)) {
                '#' => if (e.at(i + 1) == '{') { holes += 1; i += 1; },
                '}' => if (holes > 0) { holes -= 1; } else break false,
                '{' => if (holes == 0) break true,
                ';' => if (holes == 0) break false,
                0 => return err("unexpected end"),
                else => {},
            }
        };
        if (rule_next) {
            const s = try e.pText('{', '{');
            const b = try e.pBlock();
            return e.stmt(.rule, 0, s, b, 0, 0);
        }
        const p = try e.pText(':', ';');
        try e.expect(':'); e.ws();
        const v = try e.pComma();
        try e.end();
        return e.stmt(.decl, 0, p, v, 0, 0);
    }
    fn pIf(e: *Engine) Err!u32 {
        e.ws();
        const c = try e.pSpace();
        const then = try e.pBlock();
        e.ws();
        var other = NONE;
        if (e.cur() == '@' and e.starts_with("@else")) {
            e.pos += 5; e.ws();
            if (e.kw("if")) {
                e.pos += 2;
                const mark = e.open_items.items.len;
                e.open_items.push(try e.pIf());
                other = e.close(mark);
            } else other = try e.pBlock();
        }
        return e.stmt(.if_, 0, c, then, other, 0);
    }
    fn pAt(e: *Engine) Err!u32 {
        const from = e.pos;
        while (isIdent(e.cur())) e.pos += 1;
        const name = e.src.items[from..e.pos];
        if (same(name, "if")) return e.pIf();
        if (same(name, "each")) {
            const mark = e.open_items.items.len;
            while (true) {
                e.open_items.push(try e.varName());
                e.ws();
                if (e.cur() != ',') break;
                e.pos += 1;
            }
            if (!e.kw("in")) return err("expected in");
            e.pos += 2; e.ws();
            const list = try e.pComma();
            const n = e.locals.items.len;
            const slot = e.next_slot;
            for (e.open_items.items[mark..]) |*x| x.* = e.declare(x.*);
            const vars = e.close(mark);
            const b = try e.pBlock();
            e.locals.cut(n); e.next_slot = slot;
            return e.stmt(.each, 0, vars, list, b, 0);
        }
        if (same(name, "for")) {
            const v = try e.varName();
            e.ws();
            if (!e.kw("from")) return err("expected from");
            e.pos += 4; e.ws();
            const a = try e.pOr();
            e.ws();
            const through = e.kw("through");
            if (!through and !e.kw("to")) return err("expected through");
            e.pos += if (through) 7 else 2;
            e.ws();
            const b = try e.pOr();
            const n = e.locals.items.len;
            const slot = e.next_slot;
            const s = e.declare(v);
            const body = try e.pBlock();
            e.locals.cut(n); e.next_slot = slot;
            return e.stmt(.for_, @intFromBool(through), s, a, b, body);
        }
        if (same(name, "return")) { e.ws(); const x = try e.pComma(); try e.end(); return e.stmt(.return_, 0, x, 0, 0, 0); }
        if (same(name, "error")) { e.ws(); const x = try e.pComma(); try e.end(); return e.stmt(.error_, 0, x, 0, 0, 0); }
        if (same(name, "content")) { try e.end(); return e.stmt(.content, 0, 0, 0, 0, 0); }
        if (same(name, "include")) {
            e.ws();
            const m = e.mixin(try e.word());
            const args = if (e.cur() == '(') try e.pArgs() else e.close(e.open_items.items.len);
            e.ws();
            var body = NONE;
            if (e.cur() == '{') { body = try e.pBlock(); } else try e.end();
            return e.stmt(.include, 0, m, args, body, 0);
        }
        if (same(name, "media")) { const q = try e.pMedia(); const b = try e.pBlock(); return e.stmt(.media, 0, q, b, 0, 0); }
        const is_fn = same(name, "function");
        if (!is_fn and !same(name, "mixin")) return err("unknown at-rule");
        if (e.depth != 0) return err("nested declaration");
        e.ws();
        const id = try e.word();
        const index = if (is_fn) e.func(id) else e.mixin(id);
        const mark = e.open_items.items.len;
        e.in_callable = true; e.max_slot = 0;
        e.ws();
        if (e.cur() == '(') {
            e.pos += 1; e.ws();
            while (e.cur() != ')') {
                const p = try e.varName();
                e.ws();
                var default = NONE;
                if (e.cur() == ':') { e.pos += 1; e.ws(); default = try e.pSpace(); e.ws(); }
                _ = e.declare(p);
                e.open_items.push(default);
                if (e.cur() == ',') { e.pos += 1; e.ws(); } else if (e.cur() != ')') return err("parameter");
            }
            e.pos += 1;
        }
        const nparams: u32 = @intCast(e.open_items.items.len - mark);
        const params = e.close(mark) + 1;
        const body = try e.pBlock();
        e.decls.push(.{ .params = params, .nparams = nparams, .nslots = e.max_slot, .body = body });
        e.locals.cut(0); e.next_slot = 0; e.in_callable = false;
        return e.stmt(if (is_fn) .func else .mixin, 0, index, e.decls.n() - 1, 0, 0);
    }

    // ---- values ----
    fn newList(e: *Engine, mark: usize, sep: u8) V {
        const start = e.vals.n();
        e.vals.append(e.open_vals.items[mark..]);
        e.lists.push(.{ .start = start, .len = @intCast(e.open_vals.items.len - mark), .sep = sep });
        e.open_vals.cut(mark);
        return V.list(e.lists.n() - 1);
    }
    fn pair(e: *Engine, a: V, b: V) V {
        const start = e.vals.n();
        e.vals.push(a); e.vals.push(b);
        e.lists.push(.{ .start = start, .len = 2, .sep = SPACE });
        return V.list(e.lists.n() - 1);
    }
    inline fn len(e: *const Engine, v: V) u32 { return switch (v.t()) { .list => e.lists.items[v.aux()].len, .map => e.maps.items[v.aux()].len, else => 1 }; }
    inline fn item(e: *Engine, v: V, i: u32) V {
        return switch (v.t()) {
            .list => e.vals.items[e.lists.items[v.aux()].start + i],
            .map => { const x = e.ents.items[e.maps.items[v.aux()].start + i]; return e.pair(x.k, x.v); },
            else => v,
        };
    }
    fn eq(e: *const Engine, a: V, b: V) bool {
        if (a.t() != b.t()) return false;
        switch (a.t()) {
            .num => return a.aux() == b.aux() and feq(a.f(), b.f()),
            .str, .map => return a.aux() == b.aux(),
            .bool => return a.bits == b.bits,
            .list => {
                const x = e.lists.items[a.aux()];
                const y = e.lists.items[b.aux()];
                if (x.len != y.len or x.sep != y.sep) return false;
                for (0..x.len) |i| if (!e.eq(e.vals.items[x.start + i], e.vals.items[y.start + i])) return false;
                return true;
            },
            else => return true,
        }
    }
    fn hash(e: *const Engine, v: V) u64 {
        return switch (v.t()) {
            .num => mix(@bitCast(@round(v.f() * 1e11)), v.aux()),
            .str => mix(v.aux(), 4),
            .list => mix(e.lists.items[v.aux()].len, 5),
            else => mix(v.bits, @intFromEnum(v.t())),
        };
    }
    fn find(e: *const Engine, map: V, key: V, h: u64) Err!u32 {
        if (map.t() != .map) return if (e.isEmpty(map)) NONE else err("not a map");
        const m = e.maps.items[map.aux()];
        for (e.ents.items[m.start..][0..m.len], m.start..) |*x, i| if (x.hash == h and e.eq(x.k, key)) return @intCast(i);
        return NONE;
    }
    fn isEmpty(e: *const Engine, v: V) bool { return v.t() == .list and e.lists.items[v.aux()].len == 0; }
    fn blank(e: *const Engine, v: V) bool {
        switch (v.t()) {
            .null => return true,
            .str => return v.aux() == 0 and v.flag() == 0,
            .list => { const l = e.lists.items[v.aux()]; for (e.vals.items[l.start..][0..l.len]) |x| if (!e.blank(x)) return false; return true; },
            else => return false,
        }
    }
    fn putVal(e: *const Engine, out: *Bytes, v: V, plain: bool) Err!void {
        switch (v.t()) {
            .str => if (v.flag() != 0 and !plain) { out.push('"'); put(out, e.str(v.aux())); out.push('"'); } else put(out, e.str(v.aux())),
            .num => { try putNum(out, v.f()); if (v.aux() != 0) put(out, e.str(v.aux())); },
            .bool => put(out, if (v.bits != 0) "true" else "false"),
            .list => {
                const l = e.lists.items[v.aux()];
                var first = true;
                for (e.vals.items[l.start..][0..l.len]) |x| {
                    if (e.blank(x)) continue;
                    if (!first) put(out, if (l.sep == COMMA) ", " else " ");
                    first = false;
                    try e.putVal(out, x, plain);
                }
            },
            .map => return err("a map isn't a valid CSS value"),
            else => {},
        }
    }

    // ---- expressions ----
    inline fn eval(e: *Engine, id: u32) Err!V { return unpack(e.evalPacked(id)); }
    noinline fn evalPacked(e: *Engine, id: u32) callconv(.c) V { return pack(e.evalBody(id)); }
    inline fn evalBody(e: *Engine, id: u32) Err!V {
        const x = e.exprs.items[id];
        switch (x.k) {
            .lit => return e.consts.items[x.a],
            .local => return e.stack.items[e.base + x.a],
            .global => { const v = e.globals.items[x.a]; return if (v.t() == .undef) err("undefined variable") else v; },
            .and_ => { const a = try e.eval(x.a); return if (a.truthy()) e.eval(x.b) else a; },
            .or_ => { const a = try e.eval(x.a); return if (a.truthy()) a else e.eval(x.b); },
            .not => { const a = try e.eval(x.a); return V.boolean(!a.truthy()); },
            .neg => { const a = try e.eval(x.a); return if (a.t() != .num) err("minus") else V.num(-a.f(), a.aux()); },
            .bin => { const a = try e.eval(x.a); const b = try e.eval(x.b); return e.bin(x.f, a, b); },
            .if_ => { const c = try e.eval(x.a); return e.eval(if (c.truthy()) x.b else x.c); },
            .call => return e.call(x.a, x.b, x.c),
            else => return e.evalBig(id),
        }
    }
    inline fn evalBig(e: *Engine, id: u32) Err!V { return unpack(e.evalBigPacked(id)); }
    noinline fn evalBigPacked(e: *Engine, id: u32) callconv(.c) V { return pack(e.evalBigBody(id)); }
    inline fn evalBigBody(e: *Engine, id: u32) Err!V {
        const x = e.exprs.items[id];
        switch (x.k) {
            .builtin => {
                const n = e.extra.items[x.a];
                var args: [4]V = @splat(NULL);
                for (0..n) |i| args[i] = try e.eval(e.extra.items[x.a + 1 + i]);
                return e.builtin(x.f, &args, n);
            },
            .list => {
                const mark = e.open_vals.items.len;
                for (0..e.extra.items[x.a]) |i| e.open_vals.push(try e.eval(e.extra.items[x.a + 1 + i]));
                return e.newList(mark, x.f);
            },
            .map => {
                const mark = e.open_vals.items.len;
                const n = e.extra.items[x.a];
                for (0..n) |i| e.open_vals.push(try e.eval(e.extra.items[x.a + 1 + i]));
                const start = e.ents.n();
                var i = mark;
                while (i < mark + n) : (i += 2) {
                    const k = e.open_vals.items[i];
                    e.ents.push(.{ .hash = e.hash(k), .k = k, .v = e.open_vals.items[i + 1] });
                }
                e.open_vals.cut(mark);
                e.maps.push(.{ .start = start, .len = n / 2 });
                return V.map(e.maps.n() - 1);
            },
            .interp => {
                const from = e.scratch.items.len;
                try e.interpToScratch(id);
                return V.str(e.internScratch(from), x.f != 0);
            },
            else => unreachable,
        }
    }
    fn interpToScratch(e: *Engine, id: u32) Err!void {
        const x = e.exprs.items[id];
        if (x.k != .interp) return e.putVal(&e.scratch, try e.eval(id), true);
        for (0..e.extra.items[x.a]) |i| try e.putVal(&e.scratch, try e.eval(e.extra.items[x.a + 1 + i]), true);
    }
    inline fn bin(e: *Engine, op: u8, a: V, b: V) Err!V { return unpack(e.binPacked(op, a, b)); }
    noinline fn binPacked(e: *Engine, op: u8, a: V, b: V) callconv(.c) V { return pack(e.binBody(op, a, b)); }
    inline fn binBody(e: *Engine, op: u8, a: V, b: V) Err!V {
        if (op == EQ) return V.boolean(e.eq(a, b));
        if (op == NE) return V.boolean(!e.eq(a, b));
        if (a.t() == .num and b.t() == .num) {
            const x = a.f();
            const y = b.f();
            if (op == MUL) {
                if (a.aux() != 0 and b.aux() != 0) return err("units");
                return V.num(x * y, a.aux() | b.aux());
            }
            if (a.aux() != b.aux() and a.aux() != 0 and b.aux() != 0) return err("units");
            const unit = a.aux() | b.aux();
            return switch (op) {
                ADD => V.num(x + y, unit),
                SUB => V.num(x - y, unit),
                LT => V.boolean(x < y and !feq(x, y)),
                LE => V.boolean(x < y or feq(x, y)),
                GT => V.boolean(x > y and !feq(x, y)),
                else => V.boolean(x > y or feq(x, y)),
            };
        }
        if (op != ADD) return err("operands");
        const quoted = if (a.t() == .str) a.flag() != 0 else b.t() == .str and b.flag() != 0;
        const from = e.scratch.items.len;
        try e.putVal(&e.scratch, a, true);
        try e.putVal(&e.scratch, b, true);
        return V.str(e.internScratch(from), quoted);
    }
    fn bind(e: *Engine, d: Decl, args: u32) Err!u32 {
        const base = e.sp;
        const n = e.extra.items[args];
        e.sp += d.nslots;
        if (e.sp + 64 > e.stack.n()) return err("too deep");
        if (n > d.nparams) return err("too many arguments");
        for (0..n) |i| { const v = try e.eval(e.extra.items[args + 1 + i]); e.stack.items[base + i] = v; }
        return base;
    }
    fn defaults(e: *Engine, d: Decl, args: u32) Err!void {
        for (e.extra.items[args]..d.nparams) |i| {
            const x = e.extra.items[d.params + i];
            if (x == NONE) return err("missing argument");
            const v = try e.eval(x);
            e.stack.items[e.base + i] = v;
        }
    }
    inline fn call(e: *Engine, f: u32, args: u32, name: u32) Err!V { return unpack(e.callPacked(f, args, name)); }
    noinline fn callPacked(e: *Engine, f: u32, args: u32, name: u32) callconv(.c) V { return pack(e.callBody(f, args, name)); }
    inline fn callBody(e: *Engine, f: u32, args: u32, name: u32) Err!V {
        if (e.funcs.items[f] == NONE) return e.plainCall(name, args);
        const d = e.decls.items[e.funcs.items[f]];
        const base = try e.bind(d, args);
        const old = e.base;
        e.base = base;
        try e.defaults(d, args);
        if (!try e.run(d.body)) return err("function without @return");
        e.base = old;
        e.sp = base;
        return e.ret;
    }
    fn plainCall(e: *Engine, name: u32, args: u32) Err!V {
        const n = e.extra.items[args];
        const mark = e.open_vals.items.len;
        for (0..n) |i| e.open_vals.push(try e.eval(e.extra.items[args + 1 + i]));
        const from = e.scratch.items.len;
        put(&e.scratch, e.str(name));
        e.scratch.push('(');
        for (0..n) |i| {
            if (i > 0) put(&e.scratch, ", ");
            try e.putVal(&e.scratch, e.open_vals.items[mark + i], false);
        }
        e.scratch.push(')');
        e.open_vals.cut(mark);
        return V.str(e.internScratch(from), false);
    }
    inline fn builtin(e: *Engine, f: u8, a: *const [4]V, n: u32) Err!V { return unpack(e.builtinPacked(f, a, n)); }
    noinline fn builtinPacked(e: *Engine, f: u8, a: *const [4]V, n: u32) callconv(.c) V { return pack(e.builtinBody(f, a, n)); }
    inline fn builtinBody(e: *Engine, f: u8, a: *const [4]V, n: u32) Err!V {
        const need = [_]u8{ 0, 2, 2, 1, 1, 2, 1, 2, 1, 2, 2, 2, 2, 1 };
        if (n < need[f]) return err("missing argument");
        switch (f) {
            1 => { const i = try e.find(a[0], a[1], e.hash(a[1])); return if (i == NONE) NULL else e.ents.items[i].v; },
            2 => return V.boolean(try e.find(a[0], a[1], e.hash(a[1])) != NONE),
            3, 4 => {
                if (a[0].t() != .map) return err("not a map");
                const m = e.maps.items[a[0].aux()];
                const mark = e.open_vals.items.len;
                for (e.ents.items[m.start..][0..m.len]) |x| e.open_vals.push(if (f == 3) x.k else x.v);
                return e.newList(mark, COMMA);
            },
            5 => return e.merge(a[0], a[1]),
            6 => return V.str(switch (a[0].t()) { .num => S_NUMBER, .str => S_STRING, .list => S_LIST, .map => S_MAP, .bool => S_BOOL, else => S_NULL }, false),
            7 => {
                const l: f64 = @floatFromInt(e.len(a[0]));
                if (a[1].t() != .num) return err("nth");
                var i = a[1].f();
                i = if (i < 0) l + i else i - 1;
                if (@trunc(i) != i or i < 0 or i >= l) return err("nth");
                return e.item(a[0], @intFromFloat(i));
            },
            8 => return V.num(@floatFromInt(e.len(a[0])), 0),
            9 => {
                for (0..e.len(a[0])) |i| if (e.eq(e.item(a[0], @intCast(i)), a[1])) return V.num(@floatFromInt(i + 1), 0);
                return NULL;
            },
            10 => {
                var l = NONE;
                for (a[0..n]) |x| l = @min(l, e.len(x));
                const outer = e.open_vals.items.len;
                for (0..l) |i| {
                    const mark = e.open_vals.items.len;
                    for (a[0..n]) |x| e.open_vals.push(e.item(x, @intCast(i)));
                    e.open_vals.push(e.newList(mark, SPACE));
                }
                return e.newList(outer, COMMA);
            },
            11 => {
                const mark = e.open_vals.items.len;
                for (0..e.len(a[0])) |i| e.open_vals.push(e.item(a[0], @intCast(i)));
                e.open_vals.push(a[1]);
                const sep: u8 = switch (a[0].t()) { .list => e.lists.items[a[0].aux()].sep, .map => COMMA, else => UNDECIDED };
                return e.newList(mark, if (sep == UNDECIDED) SPACE else sep);
            },
            12 => {
                if (a[0].t() != .str or a[1].t() != .num or n > 2 and a[2].t() != .num) return err("str-slice");
                const l: f64 = @floatFromInt(e.str(a[0].aux()).len);
                var from = a[1].f();
                from = if (from > 0) from - 1 else if (from == 0) 0 else @max(l + from, 0);
                var to = if (n > 2) a[2].f() else -1;
                to = if (to < 0) l + to + 1 else @min(to, l);
                if (from >= to) return V.str(0, a[0].flag() != 0);
                const mark = e.scratch.items.len;
                put(&e.scratch, e.str(a[0].aux())[@intFromFloat(from)..@intFromFloat(to)]);
                return V.str(e.internScratch(mark), a[0].flag() != 0);
            },
            else => return if (a[0].t() == .str) V.str(a[0].aux(), false) else a[0],
        }
    }
    fn merge(e: *Engine, a: V, b: V) Err!V {
        if (a.t() != .map) return if (e.isEmpty(a)) b else err("not a map");
        if (b.t() != .map) return if (e.isEmpty(b)) a else err("not a map");
        const x = e.maps.items[a.aux()];
        const y = e.maps.items[b.aux()];
        const start = e.ents.n();
        for (0..x.len) |i| e.ents.push(e.ents.items[x.start + i]);
        next: for (0..y.len) |i| {
            const z = e.ents.items[y.start + i];
            for (e.ents.items[start..][0..x.len]) |*o| if (o.hash == z.hash and e.eq(o.k, z.k)) { o.v = z.v; continue :next; };
            e.ents.push(z);
        }
        e.maps.push(.{ .start = start, .len = e.ents.n() - start });
        return V.map(e.maps.n() - 1);
    }

    // ---- statements ----
    fn run(e: *Engine, body: u32) Err!bool {
        for (1..e.extra.items[body] + 1) |i| if (try e.exec(e.extra.items[body + i])) return true;
        return false;
    }
    fn exec(e: *Engine, id: u32) Err!bool {
        const x = e.stmts.items[id];
        switch (x.k) {
            .set_local => { const v = try e.eval(x.b); e.stack.items[e.base + x.a] = v; },
            .set_global => { const v = try e.eval(x.b); e.globals.items[x.a] = v; },
            .return_ => { e.ret = try e.eval(x.a); return true; },
            .if_ => {
                const c = try e.eval(x.a);
                if (c.truthy()) return e.run(x.b);
                if (x.c != NONE) return e.run(x.c);
            },
            .each => {
                const list = try e.eval(x.b);
                const nvars = e.extra.items[x.a];
                for (0..e.len(list)) |ix| {
                    const i: u32 = @intCast(ix);
                    if (nvars == 1) {
                        e.stack.items[e.base + e.extra.items[x.a + 1]] = e.item(list, i);
                    } else if (list.t() == .map and nvars == 2) {
                        const p = e.ents.items[e.maps.items[list.aux()].start + i];
                        e.stack.items[e.base + e.extra.items[x.a + 1]] = p.k;
                        e.stack.items[e.base + e.extra.items[x.a + 2]] = p.v;
                    } else {
                        const row = e.item(list, i);
                        const n = e.len(row);
                        for (0..nvars) |j| e.stack.items[e.base + e.extra.items[x.a + 1 + j]] = if (j < n) e.item(row, @intCast(j)) else NULL;
                    }
                    if (try e.run(x.c)) return true;
                }
            },
            .for_ => {
                const a = try e.eval(x.b);
                const b = try e.eval(x.c);
                if (a.t() != .num or b.t() != .num or @trunc(a.f()) != a.f() or @trunc(b.f()) != b.f()) return err("@for");
                var i: i64 = @intFromFloat(a.f());
                const last: i64 = @intFromFloat(b.f());
                const step: i64 = if (i <= last) 1 else -1;
                const stop = if (x.f != 0) last + step else last;
                while (i != stop) : (i += step) {
                    e.stack.items[e.base + x.a] = V.num(@floatFromInt(i), a.aux());
                    if (try e.run(x.d)) return true;
                }
            },
            .include => {
                if (e.mixins.items[x.a] == NONE) return err("undefined mixin");
                const d = e.decls.items[e.mixins.items[x.a]];
                const base = try e.bind(d, x.b);
                const old_base = e.base;
                const old_content = e.content;
                const n = e.contents.n();
                if (x.c != NONE) { e.contents.push(.{ .body = x.c, .base = old_base, .prev = old_content }); e.content = n; } else e.content = NONE;
                e.base = base;
                try e.defaults(d, x.b);
                _ = try e.run(d.body);
                e.contents.cut(n);
                e.content = old_content;
                e.base = old_base;
                e.sp = base;
            },
            .content => if (e.content != NONE) {
                const c = e.contents.items[e.content];
                const base = e.base;
                const content = e.content;
                e.base = c.base; e.content = c.prev;
                _ = try e.run(c.body);
                e.base = base; e.content = content;
            },
            .rule => try e.rule(x.a, x.b),
            .decl => {
                const from = e.scratch.items.len;
                try e.interpToScratch(x.a);
                const v = try e.eval(x.b);
                if (e.blank(v)) { e.scratch.cut(from); return false; }
                try e.startDecl(from);
                try e.putVal(&e.out, v, false);
                put(&e.out, ";\n");
            },
            .custom => {
                const from = e.scratch.items.len;
                try e.interpToScratch(x.a);
                try e.startDecl(from);
                try e.interpToScratch(x.b);
                put(&e.out, e.scratch.items[from..]);
                put(&e.out, ";\n");
                e.scratch.cut(from);
            },
            .media => try e.media(x.a, x.b),
            .comment => {
                if (e.sel_len > 0) return err("comment in a rule");
                e.node();
                if (e.in_media) put(&e.out, "  ");
                put(&e.out, e.str(x.a));
                e.out.push('\n');
            },
            .func => e.funcs.items[x.a] = x.b,
            .mixin => e.mixins.items[x.a] = x.b,
            .error_ => return err("@error"),
        }
        return false;
    }
    fn node(e: *Engine) void {
        if (e.count > 0 and e.group_end) e.out.push('\n');
        e.count += 1;
        e.group_end = false;
    }
    fn startDecl(e: *Engine, from: usize) Err!void {
        if (e.sel_len == 0) return err("declaration outside a rule");
        if (!e.rule_open) {
            e.node();
            if (e.in_media) put(&e.out, "  ");
            for (0..e.sel_len) |i| {
                if (i > 0) put(&e.out, ", ");
                put(&e.out, e.str(e.sels.items[e.sel_start + i]));
            }
            put(&e.out, " {\n");
            e.rule_open = true;
        }
        put(&e.out, if (e.in_media) "    " else "  ");
        put(&e.out, e.scratch.items[from..]);
        put(&e.out, ": ");
        e.scratch.cut(from);
    }
    fn closeRule(e: *Engine) void { if (e.rule_open) { put(&e.out, if (e.in_media) "  }\n" else "}\n"); e.rule_open = false; } }
    fn rule(e: *Engine, sel: u32, body: u32) Err!void {
        e.closeRule();
        const from = e.scratch.items.len;
        try e.interpToScratch(sel);
        const old_start = e.sel_start;
        const old_len = e.sel_len;
        const start = e.sels.n();
        const comma = for (e.scratch.items[from..]) |c| { if (c == ',') break true; } else false;
        if (old_len == 0 and !comma) { e.sels.push(e.internScratch(from)); } else {
            const stop = e.scratch.items.len;
            var i = from;
            while (i < stop) {
                var to = i;
                while (to < stop and e.scratch.items[to] != ',') to += 1;
                var p = i;
                var q = to;
                while (p < q and isWs(e.scratch.items[p])) p += 1;
                while (q > p and isWs(e.scratch.items[q - 1])) q -= 1;
                for (0..@max(old_len, 1)) |k| {
                    const mark = e.scratch.items.len;
                    if (old_len > 0) {
                        const parent = e.str(e.sels.items[old_start + k]);
                        var has_parent = false;
                        for (p..q) |j| {
                            const c = e.scratch.items[j];
                            if (c == '&') { has_parent = true; put(&e.scratch, parent); } else e.scratch.push(c);
                        }
                        if (!has_parent) { e.scratch.cut(mark); put(&e.scratch, parent); e.scratch.push(' '); e.scratch.appendOwn(p, q); }
                    } else e.scratch.appendOwn(p, q);
                    e.sels.push(e.internScratch(mark));
                }
                i = to + 1;
            }
            e.scratch.cut(from);
        }
        e.sel_start = start;
        e.sel_len = e.sels.n() - start;
        _ = try e.run(body);
        e.closeRule();
        e.sels.cut(start);
        e.sel_start = old_start; e.sel_len = old_len;
        if (old_len == 0 and !e.in_media and e.count > 0) e.group_end = true;
    }
    fn media(e: *Engine, query: u32, body: u32) Err!void {
        if (e.in_media or e.sel_len > 0) return err("nested @media");
        const from = e.scratch.items.len;
        try e.interpToScratch(query);
        const start = e.out.items.len;
        const count = e.count;
        const group_end = e.group_end;
        e.node();
        put(&e.out, "@media ");
        put(&e.out, e.scratch.items[from..]);
        put(&e.out, " {\n");
        e.scratch.cut(from);
        e.count = 0; e.group_end = false; e.in_media = true;
        _ = try e.run(body);
        e.in_media = false;
        if (e.count == 0) { e.out.cut(start); e.count = count; e.group_end = group_end; } else { put(&e.out, "}\n"); e.count = count + 1; e.group_end = false; }
    }
    fn compile(e: *Engine, src: []const u8) Err!void {
        e.src.append(src);
        e.src.append(&.{ 0, 0 });
        _ = e.intern("");
        for (NAMES) |n| _ = e.intern(n);
        const body = try e.pBody(0);
        e.sp = e.max_slot;
        _ = try e.run(body);
    }
};

var engine: Engine = undefined;
fn compileOrDie(src: []const u8) void {
    engine.compile(src) catch { _ = printf("Error: %s at %zu\n", message, engine.pos); exit(1); };
}
pub export fn main(argc: c_int, argv: [*][*:0]const u8) c_int {
    var src: Bytes = .{};
    const fd = open(argv[1], 0);
    while (true) {
        src.reserve(1 << 20);
        const n = read(fd, src.items.ptr + src.items.len, 1 << 20);
        if (n <= 0) break;
        src.items.len += @intCast(n);
    }
    engine.init();
    if (argc < 3) {
        compileOrDie(src.items);
        var done: usize = 0;
        while (done < engine.out.items.len) done += @intCast(write(1, engine.out.items.ptr + done, engine.out.items.len - done));
        return 0;
    }
    const n: usize = @intCast(atoi(argv[2]));
    const fresh = argv[3][0] == 'f';
    var times: A(u64) = .{};
    var total: usize = 0;
    for (0..n) |_| {
        const t = clock_gettime_nsec_np(8); // CLOCK_UPTIME_RAW, as Rust's Instant uses
        if (fresh) { engine.deinit(); engine.init(); } else engine.reset();
        compileOrDie(src.items);
        times.push(clock_gettime_nsec_np(8) - t);
        total += engine.out.items.len;
    }
    const half = times.items[n / 2 ..];
    for (1..half.len) |i| { var j = i; while (j > 0 and half[j - 1] > half[j]) : (j -= 1) { const s = half[j]; half[j] = half[j - 1]; half[j - 1] = s; } }
    _ = printf("%llu %llu %zu\n", half[half.len / 2], half[0], total / n);
    return 0;
}
