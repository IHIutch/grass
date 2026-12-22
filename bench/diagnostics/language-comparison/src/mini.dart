// The Dart version of mini.rs. Same design, function by function.
// Dart has no copyable structs, so a value is one 64-bit integer: the type in bits 0-2, the quote
// flag in bit 3, a text, list, map or number index in bits 8-39 and a number's unit above that.
// Numbers live in one array of doubles. Nothing in a compile allocates except growing arrays.
import 'dart:io';
import 'dart:typed_data';

const NONE = 0xffffffff;

class SassError {
  final String message;
  SassError(this.message);
}

@pragma('vm:never-inline')
Never fail(String m) => throw SassError(m);

const tUndef = 0, tNull = 1, tBool = 2, tNum = 3, tStr = 4, tList = 5, tMap = 6;
const vNull = tNull, vTrue = tBool | 1 << 8, vFalse = tBool;
@pragma('vm:prefer-inline')
int str(int id, bool quoted) => quoted ? tStr | 8 | id << 8 : tStr | id << 8;
@pragma('vm:prefer-inline')
int boolean(bool b) => b ? vTrue : vFalse;
@pragma('vm:prefer-inline')
int list(int i) => tList | i << 8;
@pragma('vm:prefer-inline')
int mapv(int i) => tMap | i << 8;
@pragma('vm:prefer-inline')
int type(int v) => v & 7;
@pragma('vm:prefer-inline')
int aux(int v) => (v >> 8) & 0xffffffff;
@pragma('vm:prefer-inline')
int unitOf(int v) => v >> 40;
@pragma('vm:prefer-inline')
bool quotedV(int v) => v & 8 != 0;
@pragma('vm:prefer-inline')
bool truthy(int v) => v != vNull && v != vFalse;

const UNDECIDED = 0, SPACE = 1, COMMA = 2;
const eLit = 0, eLocal = 1, eGlobal = 2, eAnd = 3, eOr = 4, eNot = 5, eNeg = 6, eBin = 7, eIf = 8, eCall = 9, eBuiltin = 10, eList = 11, eMap = 12, eInterp = 13;
const sSetLocal = 0, sSetGlobal = 1, sRule = 2, sDecl = 3, sCustom = 4, sEach = 5, sIf = 6, sFor = 7, sReturn = 8, sInclude = 9, sContent = 10, sMedia = 11, sComment = 12, sFunc = 13, sMixin = 14, sError = 15;
const ADD = 0, SUB = 1, MUL = 2, EQ = 3, NE = 4, LT = 5, LE = 6, GT = 7, GE = 8;

const names = ["map-get", "map-has-key", "map-keys", "map-values", "map-merge", "type-of", "nth", "length", "index", "zip", "append", "str-slice", "unquote", "if", "true", "false", "null", "number", "string", "list", "map", "bool", "!important", "-"];
const B_LAST = 13, S_IF = 14, S_TRUE = 15, S_FALSE = 16, S_NULL = 17, S_NUMBER = 18, S_STRING = 19, S_LIST = 20, S_MAP = 21, S_BOOL = 22, S_IMPORTANT = 23;

/// Growing arrays of whole numbers, values and bytes.
final class U32 {
  Uint32List a = Uint32List(64);
  int n = 0;
  @pragma('vm:prefer-inline')
  void push(int v) {
    if (n == a.length) grow(n + 1);
    a[n++] = v;
  }

  @pragma('vm:never-inline')
  void grow(int need) {
    var c = a.length * 2;
    while (c < need) c *= 2;
    final b = Uint32List(c);
    b.setRange(0, n, a);
    a = b;
  }
}

final class I64 {
  Int64List a = Int64List(64);
  int n = 0;
  @pragma('vm:prefer-inline')
  void push(int v) {
    if (n == a.length) grow();
    a[n++] = v;
  }

  @pragma('vm:never-inline')
  void grow() {
    final b = Int64List(a.length * 2);
    b.setRange(0, n, a);
    a = b;
  }
}

final class F64 {
  Float64List a = Float64List(64);
  int n = 0;
  @pragma('vm:prefer-inline')
  void push(double v) {
    if (n == a.length) grow();
    a[n++] = v;
  }

  @pragma('vm:never-inline')
  void grow() {
    final b = Float64List(a.length * 2);
    b.setRange(0, n, a);
    a = b;
  }
}

/// Bytes, always with eight spare at the end so short copies can work in whole words.
final class Buf {
  Uint8List a = Uint8List(256);
  late ByteData d = ByteData.sublistView(a);
  int n = 0;
  @pragma('vm:prefer-inline')
  void reserve(int extra) {
    if (n + extra + 8 > a.length) grow(n + extra + 8);
  }

  @pragma('vm:never-inline')
  void grow(int need) {
    var c = a.length * 2;
    while (c < need) c *= 2;
    final b = Uint8List(c);
    b.setRange(0, n, a);
    a = b;
    d = ByteData.sublistView(b);
  }

  @pragma('vm:prefer-inline')
  void byte(int c) {
    reserve(1);
    a[n++] = c;
  }

  void put(Buf from, int start, int len) {
    reserve(len);
    if (len > 64) {
      a.setRange(n, n + len, from.a, start);
    } else {
      final to = d, src = from.d, at = n;
      for (var i = 0; i < len; i += 8) {
        to.setUint64(at + i, src.getUint64(start + i, Endian.little), Endian.little);
      }
    }
    n += len;
  }

  void bytes(Uint8List s) {
    reserve(s.length);
    final to = a, at = n;
    for (var i = 0; i < s.length; i++) to[at + i] = s[i];
    n += s.length;
  }
}

Uint8List ascii(String s) => Uint8List.fromList(s.codeUnits);
final bOpen = ascii(" {\n"), bMedia = ascii("@media "), bTrue = ascii("true"), bFalse = ascii("false");

const M1 = 0x9e3779b97f4a7c15, M2 = 0xe7037ed1a0b428db;
@pragma('vm:prefer-inline')
int mix(int a, int b) {
  final r = (a ^ M1) * ((b ^ M2) | 1);
  return r ^ (r >>> 32);
}

int hashBytes(Buf b, int from, int len) {
  final d = b.d;
  var h = len;
  while (len >= 8) {
    h = mix(h, d.getUint64(from, Endian.little));
    from += 8;
    len -= 8;
  }
  if (len > 0) h = mix(h, d.getUint64(from, Endian.little) << (64 - len * 8));
  return mix(h, len) & 0xffffffff;
}

bool sameBytes(Buf a, int i, Buf b, int j, int len) {
  final x = a.d, y = b.d;
  while (len >= 8) {
    if (x.getUint64(i, Endian.little) != y.getUint64(j, Endian.little)) return false;
    i += 8;
    j += 8;
    len -= 8;
  }
  return len == 0 || (x.getUint64(i, Endian.little) ^ y.getUint64(j, Endian.little)) << (64 - len * 8) == 0;
}

@pragma('vm:prefer-inline')
bool feq(double a, double b) => a == b || (a - b).abs() <= 1e-11 && (a * 1e11).roundToDouble() == (b * 1e11).roundToDouble();
@pragma('vm:prefer-inline')
bool isDigit(int c) => c >= 48 && c <= 57;
@pragma('vm:prefer-inline')
bool isAlpha(int c) => (c | 32) >= 97 && (c | 32) <= 122;
@pragma('vm:prefer-inline')
bool isIdent(int c) => isAlpha(c) || isDigit(c) || c == 45 || c == 95 || c >= 0x80;
@pragma('vm:prefer-inline')
bool isWs(int c) => c == 32 || c == 10 || c == 9 || c == 13;

void putNum(Buf out, double n) {
  final a = n.abs();
  if (!(a < 1e5)) fail("large number");
  final s = a * 1e10;
  final rounded = s.roundToDouble();
  if (((s - rounded).abs() - 0.5).abs() < 1e-5 && a.truncateToDouble() != a) fail("a tie in the eleventh decimal");
  final r = rounded.toInt();
  if (r == 0) return out.byte(48);
  if (n < 0) out.byte(45);
  var whole = r ~/ 10000000000;
  var frac = r - whole * 10000000000;
  if (whole < 10) {
    out.byte(48 + whole);
  } else {
    var digits = whole < 100 ? 2 : whole < 1000 ? 3 : whole < 10000 ? 4 : whole < 100000 ? 5 : 6;
    out.reserve(digits);
    final to = out.a, at = out.n;
    for (var i = digits - 1; i >= 0; i--) {
      final q = whole ~/ 10;
      to[at + i] = 48 + whole - q * 10;
      whole = q;
    }
    out.n = at + digits;
  }
  if (frac != 0) {
    var digits = 10;
    while (frac % 100 == 0) {
      frac ~/= 100;
      digits -= 2;
    }
    if (frac % 10 == 0) {
      frac ~/= 10;
      digits--;
    }
    out.reserve(digits + 1);
    final to = out.a, at = out.n;
    to[at] = 46;
    for (var i = digits; i >= 1; i--) {
      final q = frac ~/ 10;
      to[at + i] = 48 + frac - q * 10;
      frac = q;
    }
    out.n = at + digits + 1;
  }
}

const pow10 = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18];
const need = [0, 2, 2, 1, 1, 2, 1, 2, 1, 2, 2, 2, 2, 1];

final class Engine {
  final src = Buf(), text = Buf(), scratch = Buf(), out = Buf();
  int pos = 0;
  final Uint8List identTable = Uint8List.fromList([for (var c = 0; c < 256; c++) isIdent(c) ? 1 : 0]);
  final spans = U32(), hashes = U32(); // spans: at, length
  Uint32List table = Uint32List(4096);
  final exprs = U32(); // kind | f << 8, a, b, c
  final stmts = U32(); // kind | f << 8, a, b, c, d
  final extra = U32(), consts = I64();
  final decls = U32(); // params, nparams, nslots, body
  final globalsOf = U32(), funcsOf = U32(), mixinsOf = U32(), declared = U32();
  final locals = U32(); // name, slot
  int nextSlot = 0, maxSlot = 0, depth = 0;
  bool inCallable = false;
  final openItems = U32();
  final globals = I64(), funcs = U32(), mixins = U32();
  final Int64List stack = Int64List(16384);
  int base = 0, sp = 0, ret = vNull;
  final nums = F64(), vals = I64();
  final lists = U32(); // start, length, separator
  final ents = I64(); // hash, key, value
  final maps = U32(); // start, length
  final openVals = I64();
  final contents = U32(); // body, base, prev
  int content = NONE;
  final sels = U32();
  int selStart = 0, selLen = 0, count = 0;
  bool ruleOpen = false, inMedia = false, groupEnd = false;

  void reset() {
    table.fillRange(0, table.length, 0);
    for (final b in [src, text, scratch, out]) b.n = 0;
    for (final b in [spans, hashes, exprs, stmts, extra, decls, globalsOf, funcsOf, mixinsOf, declared, locals, openItems, funcs, mixins, lists, maps, contents, sels]) b.n = 0;
    for (final b in [consts, globals, vals, ents, openVals]) b.n = 0;
    nums.n = 0;
    pos = nextSlot = maxSlot = depth = base = sp = selStart = selLen = count = 0;
    inCallable = ruleOpen = inMedia = groupEnd = false;
    content = NONE;
  }

  // ---- text ----
  @pragma('vm:prefer-inline')
  void putStr(Buf to, int id) {
    final s = spans.a;
    to.put(text, s[id * 2], s[id * 2 + 1]);
  }

  int intern(Buf b, int from, int len) {
    final h = hashBytes(b, from, len);
    var t = table;
    var mask = t.length - 1;
    var i = h & mask;
    for (var x = t[i]; x != 0; x = t[i]) {
      if (hashes.a[x - 1] == h) {
        final s = spans.a, k = (x - 1) * 2;
        if (s[k + 1] == len && sameBytes(text, s[k], b, from, len)) return x - 1;
      }
      i = (i + 1) & mask;
    }
    final id = hashes.n;
    spans.push(text.n);
    spans.push(len);
    hashes.push(h);
    text.put(b, from, len);
    if ((id + 1) * 2 > t.length) {
      t = table = Uint32List(t.length * 2);
      mask = t.length - 1;
      for (var j = 0; j <= id; j++) {
        var k = hashes.a[j] & mask;
        while (t[k] != 0) k = (k + 1) & mask;
        t[k] = j + 1;
      }
      return id;
    }
    t[i] = id + 1;
    return id;
  }

  int internSrc(int from, int to) => intern(src, from, to - from);
  int internScratch(int from) {
    final id = intern(scratch, from, scratch.n - from);
    scratch.n = from;
    return id;
  }

  int indexOf(U32 of, int id) {
    while (of.n <= id) of.push(0);
    return of.a[id];
  }

  int global(int name) {
    final x = indexOf(globalsOf, name);
    if (x != 0) return x - 1;
    globals.push(tUndef);
    declared.push(0);
    globalsOf.a[name] = globals.n;
    return globals.n - 1;
  }

  int func(int name) {
    final x = indexOf(funcsOf, name);
    if (x != 0) return x - 1;
    funcs.push(NONE);
    funcsOf.a[name] = funcs.n;
    return funcs.n - 1;
  }

  int mixin_(int name) {
    final x = indexOf(mixinsOf, name);
    if (x != 0) return x - 1;
    mixins.push(NONE);
    mixinsOf.a[name] = mixins.n;
    return mixins.n - 1;
  }

  // ---- parser ----
  @pragma('vm:prefer-inline')
  int at(int i) => src.a[i];
  int get cur => src.a[pos];
  @pragma('vm:prefer-inline')
  void ws() {
    if (src.a[pos] <= 47) skipSpace();
  }

  void skipSpace() {
    final s = src.a;
    var i = pos;
    while (true) {
      final c = s[i];
      if (isWs(c)) {
        i++;
      } else if (c == 47 && s[i + 1] == 47) {
        while (s[i] != 10 && s[i] != 0) i++;
      } else {
        break;
      }
    }
    pos = i;
  }

  void expect(int c) {
    ws();
    if (cur != c) fail("unexpected character");
    pos++;
  }

  void end() {
    ws();
    if (cur != 125) expect(59);
  }

  int expr(int k, int f, int a, int b, int c) {
    final e = exprs, n = e.n;
    if (n + 4 > e.a.length) e.grow(n + 4);
    final x = e.a;
    x[n] = k | f << 8;
    x[n + 1] = a;
    x[n + 2] = b;
    x[n + 3] = c;
    e.n = n + 4;
    return n;
  }

  int stmt(int k, int f, int a, int b, int c, int d) {
    final n = stmts.n;
    stmts.push(k | f << 8);
    stmts.push(a);
    stmts.push(b);
    stmts.push(c);
    stmts.push(d);
    return n;
  }

  int number(double n, int unit) {
    nums.push(n);
    return tNum | (nums.n - 1) << 8 | unit << 40;
  }

  @pragma('vm:prefer-inline')
  double f(int v) => nums.a[aux(v)];

  int lit(int v) {
    consts.push(v);
    return expr(eLit, 0, consts.n - 1, 0, 0);
  }

  int close(int mark) {
    final p = extra.n;
    extra.push(openItems.n - mark);
    for (var i = mark; i < openItems.n; i++) extra.push(openItems.a[i]);
    openItems.n = mark;
    return p;
  }

  void scanIdent() {
    final s = src.a, table = identTable;
    var i = pos;
    while (table[s[i]] != 0) i++;
    pos = i;
  }

  int word() {
    final from = pos;
    scanIdent();
    if (from == pos) fail("expected a name");
    return internSrc(from, pos);
  }

  int local(int name) {
    final a = locals.a;
    for (var i = locals.n - 2; i >= 0; i -= 2) {
      if (a[i] == name) return a[i + 1];
    }
    return NONE;
  }

  int declare(int name) {
    final slot = nextSlot++;
    if (nextSlot > maxSlot) maxSlot = nextSlot;
    locals.push(name);
    locals.push(slot);
    return slot;
  }

  int varName() {
    expect(36);
    return word();
  }

  bool startsWith(String k) {
    for (var i = 0; i < k.length; i++) {
      if (at(pos + i) != k.codeUnitAt(i)) return false;
    }
    return true;
  }

  bool kw(String k) => startsWith(k) && !isIdent(at(pos + k.length));

  int pComma() {
    final first = pSpace();
    ws();
    return cur != 44 ? first : pCommas(first);
  }

  int pCommas(int first) {
    final mark = openItems.n;
    openItems.push(first);
    while (cur == 44) {
      pos++;
      ws();
      final c = cur;
      if (c == 41 || c == 59 || c == 123 || c == 125) break;
      openItems.push(pSpace());
      ws();
    }
    return expr(eList, COMMA, close(mark), 0, 0);
  }

  bool starts() {
    final c = cur;
    if (isIdent(c)) return true;
    return switch (c) { 46 || 35 || 36 || 34 || 39 || 40 || 43 => true, 33 => at(pos + 1) != 61, _ => false };
  }

  int pSpace() {
    final first = pOr();
    ws();
    if (!starts()) return first;
    final mark = openItems.n;
    openItems.push(first);
    while (starts()) {
      openItems.push(pOr());
      ws();
    }
    return expr(eList, SPACE, close(mark), 0, 0);
  }

  int pOr() {
    var a = pAnd();
    while (true) {
      ws();
      if (cur != 111 || !kw("or")) return a;
      pos += 2;
      ws();
      a = expr(eOr, 0, a, pAnd(), 0);
    }
  }

  int pAnd() {
    var a = pEq();
    while (true) {
      ws();
      if (cur != 97 || !kw("and")) return a;
      pos += 3;
      ws();
      a = expr(eAnd, 0, a, pEq(), 0);
    }
  }

  int pEq() {
    var a = pRel();
    while (true) {
      ws();
      final c = cur;
      if (c != 61 && c != 33 || at(pos + 1) != 61) return a;
      pos += 2;
      ws();
      a = expr(eBin, c == 61 ? EQ : NE, a, pRel(), 0);
    }
  }

  int pRel() {
    var a = pAdd();
    while (true) {
      ws();
      final c = cur;
      if (c != 60 && c != 62) return a;
      pos++;
      var op = c == 60 ? LT : GT;
      if (cur == 61) {
        op++;
        pos++;
      }
      ws();
      a = expr(eBin, op, a, pAdd(), 0);
    }
  }

  int pAdd() {
    var a = pMul();
    while (true) {
      ws();
      final c = cur;
      if (c != 43 && c != 45) return a;
      if (isWs(at(pos - 1)) && !isWs(at(pos + 1))) return a;
      pos++;
      ws();
      a = expr(eBin, c == 43 ? ADD : SUB, a, pMul(), 0);
    }
  }

  int pMul() {
    var a = pUnary();
    while (true) {
      ws();
      final c = cur;
      if (c == 47) fail("division");
      if (c != 42) return a;
      pos++;
      ws();
      a = expr(eBin, MUL, a, pUnary(), 0);
    }
  }

  int pUnary() {
    final c = at(pos), d = at(pos + 1);
    if (c == 110 && kw("not")) {
      pos += 3;
      ws();
      return expr(eNot, 0, pUnary(), 0, 0);
    }
    if (c == 45 && (d == 36 || d == 40)) {
      pos++;
      return expr(eNeg, 0, pUnary(), 0, 0);
    }
    if (isDigit(c) || c == 46 || (c == 45 || c == 43) && (isDigit(d) || d == 46)) return pNumber();
    switch (c) {
      case 36:
        pos++;
        final name = word();
        final slot = local(name);
        return slot != NONE ? expr(eLocal, 0, slot, 0, 0) : expr(eGlobal, 0, global(name), name, 0);
      case 40:
        return pParen();
      case 34 || 39:
        return pString();
      case 33:
        pos++;
        ws();
        if (!kw("important")) fail("unknown flag");
        pos += 9;
        return lit(str(S_IMPORTANT, false));
    }
    if (c == 35 && d != 123) {
      final from = pos++;
      scanIdent();
      return lit(str(internSrc(from, pos), false));
    }
    if (!isIdent(c) && c != 35) fail("expected an expression");
    return pIdent();
  }

  int pNumber() {
    final s = src.a;
    var i = pos, m = 0, digits = 0, decimals = 0;
    final neg = s[i] == 45;
    if (neg || s[i] == 43) i++;
    while (isDigit(s[i])) {
      m = m * 10 + s[i++] - 48;
      digits++;
    }
    if (s[i] == 46) {
      i++;
      while (isDigit(s[i])) {
        m = m * 10 + s[i++] - 48;
        digits++;
        decimals++;
      }
    }
    if (digits > 18 || m >= 1 << 53) fail("long number");
    var n = m.toDouble() / pow10[decimals];
    if (neg) n = -n;
    final from = i;
    if (s[i] == 37) {
      i++;
    } else {
      while (isAlpha(s[i])) i++;
    }
    pos = i;
    return lit(number(n, from == i ? 0 : internSrc(from, i)));
  }

  int pParen() {
    pos++;
    ws();
    if (cur == 41) {
      pos++;
      return expr(eList, UNDECIDED, close(openItems.n), 0, 0);
    }
    final first = pSpace();
    ws();
    var x = first;
    if (cur == 58) {
      final mark = openItems.n;
      pos++;
      ws();
      final v = pSpace();
      openItems.push(first);
      openItems.push(v);
      ws();
      while (cur == 44) {
        pos++;
        ws();
        if (cur == 41) break;
        final k = pSpace();
        expect(58);
        ws();
        final v = pSpace();
        openItems.push(k);
        openItems.push(v);
        ws();
      }
      x = expr(eMap, 0, close(mark), 0, 0);
    } else if (cur == 44) {
      x = pCommas(first);
    }
    expect(41);
    return x;
  }

  void flush(int from, int to) {
    if (from < to) openItems.push(lit(str(internSrc(from, to), false)));
  }

  void pHole() {
    pos += 2;
    ws();
    openItems.push(pComma());
    expect(125);
  }

  int interp(int mark, bool quoted) {
    final n = openItems.n - mark;
    if (n == 0) return lit(str(0, quoted));
    if (n == 1) {
      final x = openItems.a[mark];
      if (exprs.a[x] & 255 == eLit) {
        final v = consts.a[exprs.a[x + 1]];
        if (type(v) == tStr) {
          openItems.n = mark;
          return lit(str(aux(v), quoted));
        }
      }
    }
    return expr(eInterp, quoted ? 1 : 0, close(mark), 0, 0);
  }

  bool hole() => at(pos) == 35 && at(pos + 1) == 123;

  int pString() {
    final q = cur;
    pos++;
    final mark = openItems.n;
    var from = pos;
    while (true) {
      final c = cur;
      if (c == q) break;
      if (c == 92 || c == 10 || c == 0) fail("string");
      if (hole()) {
        flush(from, pos);
        pHole();
        from = pos;
        continue;
      }
      pos++;
    }
    flush(from, pos);
    pos++;
    return interp(mark, true);
  }

  int pIdent() {
    var from = pos;
    scanIdent();
    if (cur == 40) return pCall(internSrc(from, pos));
    if (!hole()) {
      final id = internSrc(from, pos);
      return lit(switch (id) { S_TRUE => vTrue, S_FALSE => vFalse, S_NULL => vNull, _ => str(id, false) });
    }
    final mark = openItems.n;
    while (true) {
      if (isIdent(cur)) {
        pos++;
      } else if (hole()) {
        flush(from, pos);
        pHole();
        from = pos;
      } else {
        break;
      }
    }
    flush(from, pos);
    return interp(mark, false);
  }

  int pArgs() {
    expect(40);
    final mark = openItems.n;
    ws();
    while (cur != 41) {
      openItems.push(pSpace());
      ws();
      if (cur == 44) {
        pos++;
        ws();
      } else if (cur != 41) {
        fail("argument");
      }
    }
    pos++;
    return close(mark);
  }

  int pCall(int name) {
    final args = pArgs();
    final x = extra.a, n = x[args];
    if (name == S_IF) {
      if (n != 3) fail("if() needs three arguments");
      return expr(eIf, 0, x[args + 1], x[args + 2], x[args + 3]);
    }
    if (name >= 1 && name <= B_LAST) {
      if (n > 4) fail("too many arguments");
      return expr(eBuiltin, name, args, 0, 0);
    }
    return expr(eCall, 0, func(name), args, name);
  }

  int pText(int stop, int stop2) {
    ws();
    final mark = openItems.n;
    var from = pos;
    while (true) {
      final c = cur;
      if (c == stop || c == stop2) break;
      if (c == 0) fail("unexpected end");
      if (hole()) {
        flush(from, pos);
        pHole();
        from = pos;
        continue;
      }
      pos++;
    }
    var to = pos;
    while (to > from && isWs(at(to - 1))) to--;
    flush(from, to);
    return interp(mark, false);
  }

  int pMedia() {
    final mark = openItems.n;
    ws();
    var from = pos;
    while (cur != 123) {
      if (cur == 40) {
        while (cur != 58) {
          if (cur == 41 || cur == 0) fail("media query");
          pos++;
        }
        pos++;
        if (cur != 32) fail("media query");
        pos++;
        flush(from, pos);
        openItems.push(pSpace());
        ws();
        from = pos;
        expect(41);
      } else if (cur == 0) {
        fail("media query");
      } else {
        pos++;
      }
    }
    var to = pos;
    while (to > from && isWs(at(to - 1))) to--;
    flush(from, to);
    return interp(mark, false);
  }

  int pBody(int stop) {
    final mark = openItems.n;
    while (true) {
      ws();
      final c = cur;
      if (c == stop) break;
      if (c == 59) {
        pos++;
        continue;
      }
      if (c == 0) fail("unexpected end");
      openItems.push(pStmt());
    }
    return close(mark);
  }

  int pBlock() {
    expect(123);
    final n = locals.n, slot = nextSlot;
    depth++;
    final b = pBody(125);
    pos++;
    depth--;
    locals.n = n;
    nextSlot = slot;
    return b;
  }

  int pStmt() {
    switch (cur) {
      case 36:
        final name = varName();
        expect(58);
        ws();
        final x = pComma();
        end();
        final slot = local(name);
        if (slot != NONE) return stmt(sSetLocal, 0, slot, x, 0, 0);
        if (!inCallable) {
          final g = global(name);
          if (depth == 0 || declared.a[g] != 0) {
            declared.a[g] = 1;
            return stmt(sSetGlobal, 0, g, x, 0, 0);
          }
        }
        return stmt(sSetLocal, 0, declare(name), x, 0, 0);
      case 64:
        pos++;
        return pAt();
      case 47:
        final from = pos;
        pos += 2;
        while (!(cur == 42 && at(pos + 1) == 47)) {
          if (cur == 0) fail("comment");
          pos++;
        }
        pos += 2;
        return stmt(sComment, 0, internSrc(from, pos), 0, 0, 0);
    }
    if (cur == 45 && at(pos + 1) == 45) {
      final p = pText(58, 59);
      expect(58);
      final v = pText(59, 125);
      end();
      return stmt(sCustom, 0, p, v, 0, 0);
    }
    if (ruleNext()) {
      final s = pText(123, 123);
      final b = pBlock();
      return stmt(sRule, 0, s, b, 0, 0);
    }
    final p = pText(58, 59);
    expect(58);
    ws();
    final v = pComma();
    end();
    return stmt(sDecl, 0, p, v, 0, 0);
  }

  bool ruleNext() {
    final s = src.a;
    var holes = 0;
    for (var i = pos;; i++) {
      final c = s[i];
      if (c > 59 && c != 123 && c != 125) continue;
      if (c == 35) {
        if (s[i + 1] == 123) {
          holes++;
          i++;
        }
      } else if (c == 125) {
        if (holes == 0) return false;
        holes--;
      } else if (c == 123) {
        if (holes == 0) return true;
      } else if (c == 59) {
        if (holes == 0) return false;
      } else if (c == 0) {
        fail("unexpected end");
      }
    }
  }

  int pIf() {
    ws();
    final c = pSpace();
    final then = pBlock();
    ws();
    var other = NONE;
    if (cur == 64 && startsWith("@else")) {
      pos += 5;
      ws();
      if (kw("if")) {
        pos += 2;
        final mark = openItems.n;
        openItems.push(pIf());
        other = close(mark);
      } else {
        other = pBlock();
      }
    }
    return stmt(sIf, 0, c, then, other, 0);
  }

  int pAt() {
    if (kw("if")) {
      pos += 2;
      return pIf();
    }
    if (kw("each")) {
      pos += 4;
      final mark = openItems.n;
      while (true) {
        openItems.push(varName());
        ws();
        if (cur != 44) break;
        pos++;
      }
      if (!kw("in")) fail("expected in");
      pos += 2;
      ws();
      final l = pComma();
      final n = locals.n, slot = nextSlot;
      for (var i = mark; i < openItems.n; i++) openItems.a[i] = declare(openItems.a[i]);
      final vars = close(mark);
      final b = pBlock();
      locals.n = n;
      nextSlot = slot;
      return stmt(sEach, 0, vars, l, b, 0);
    }
    if (kw("for")) {
      pos += 3;
      final v = varName();
      ws();
      if (!kw("from")) fail("expected from");
      pos += 4;
      ws();
      final a = pOr();
      ws();
      final through = kw("through");
      if (!through && !kw("to")) fail("expected through");
      pos += through ? 7 : 2;
      ws();
      final b = pOr();
      final n = locals.n, slot = nextSlot;
      final s = declare(v);
      final body = pBlock();
      locals.n = n;
      nextSlot = slot;
      return stmt(sFor, through ? 1 : 0, s, a, b, body);
    }
    if (kw("return")) {
      pos += 6;
      ws();
      final x = pComma();
      end();
      return stmt(sReturn, 0, x, 0, 0, 0);
    }
    if (kw("error")) {
      pos += 5;
      ws();
      final x = pComma();
      end();
      return stmt(sError, 0, x, 0, 0, 0);
    }
    if (kw("content")) {
      pos += 7;
      end();
      return stmt(sContent, 0, 0, 0, 0, 0);
    }
    if (kw("include")) {
      pos += 7;
      ws();
      final m = mixin_(word());
      final args = cur == 40 ? pArgs() : close(openItems.n);
      ws();
      var body = NONE;
      if (cur == 123) {
        body = pBlock();
      } else {
        end();
      }
      return stmt(sInclude, 0, m, args, body, 0);
    }
    if (kw("media")) {
      pos += 5;
      final q = pMedia();
      final b = pBlock();
      return stmt(sMedia, 0, q, b, 0, 0);
    }
    final isFn = kw("function");
    if (!isFn && !kw("mixin")) fail("unknown at-rule");
    if (depth != 0) fail("nested declaration");
    pos += isFn ? 8 : 5;
    ws();
    final id = word();
    final index = isFn ? func(id) : mixin_(id);
    final mark = openItems.n;
    inCallable = true;
    maxSlot = 0;
    ws();
    if (cur == 40) {
      pos++;
      ws();
      while (cur != 41) {
        final p = varName();
        ws();
        var def = NONE;
        if (cur == 58) {
          pos++;
          ws();
          def = pSpace();
          ws();
        }
        declare(p);
        openItems.push(def);
        if (cur == 44) {
          pos++;
          ws();
        } else if (cur != 41) {
          fail("parameter");
        }
      }
      pos++;
    }
    final nparams = openItems.n - mark;
    final params = close(mark) + 1;
    final body = pBlock();
    final d = decls.n;
    decls.push(params);
    decls.push(nparams);
    decls.push(maxSlot);
    decls.push(body);
    locals.n = 0;
    nextSlot = 0;
    inCallable = false;
    return stmt(isFn ? sFunc : sMixin, 0, index, d, 0, 0);
  }

  // ---- values ----
  int addList(int start, int len, int sep) {
    final n = lists.n;
    lists.push(start);
    lists.push(len);
    lists.push(sep);
    return list(n);
  }

  int newList(int mark, int sep) {
    final start = vals.n, len = openVals.n - mark;
    for (var i = mark; i < openVals.n; i++) vals.push(openVals.a[i]);
    openVals.n = mark;
    return addList(start, len, sep);
  }

  int pair(int a, int b) {
    final start = vals.n;
    vals.push(a);
    vals.push(b);
    return addList(start, 2, SPACE);
  }

  int len(int v) => switch (type(v)) { tList => lists.a[aux(v) + 1], tMap => maps.a[aux(v) + 1], _ => 1 };
  int item(int v, int i) {
    switch (type(v)) {
      case tList:
        return vals.a[lists.a[aux(v)] + i];
      case tMap:
        final x = maps.a[aux(v)] + i * 3;
        return pair(ents.a[x + 1], ents.a[x + 2]);
    }
    return v;
  }

  bool eq(int a, int b) {
    final t = type(a);
    if (t != type(b)) return false;
    switch (t) {
      case tNum:
        return unitOf(a) == unitOf(b) && feq(f(a), f(b));
      case tStr || tMap:
        return aux(a) == aux(b);
      case tList:
        final l = lists.a, x = aux(a), y = aux(b), n = l[x + 1];
        if (n != l[y + 1] || l[x + 2] != l[y + 2]) return false;
        for (var i = 0; i < n; i++) {
          if (!eq(vals.a[l[x] + i], vals.a[l[y] + i])) return false;
        }
        return true;
    }
    return a == b;
  }

  /// A number's hash keeps only its whole part: rounding the rest would need the double's bits.
  int hash(int v) => switch (type(v)) {
        tNum => mix((f(v) * 1e11).roundToDouble() ~/ 1, unitOf(v)),
        tStr => mix(aux(v), 4),
        tList => mix(lists.a[aux(v) + 1], 5),
        _ => mix(v, 6),
      };
  int find(int map, int key, int h) {
    if (type(map) != tMap) {
      if (!isEmpty(map)) fail("not a map");
      return NONE;
    }
    final m = aux(map), start = maps.a[m], stop = start + maps.a[m + 1] * 3, e = ents.a;
    for (var i = start; i < stop; i += 3) {
      if (e[i] == h && eq(e[i + 1], key)) return i;
    }
    return NONE;
  }

  bool isEmpty(int v) => type(v) == tList && lists.a[aux(v) + 1] == 0;
  bool blank(int v) {
    switch (type(v)) {
      case tNull:
        return true;
      case tStr:
        return v == tStr;
      case tList:
        final l = aux(v), start = lists.a[l], n = lists.a[l + 1];
        for (var i = 0; i < n; i++) {
          if (!blank(vals.a[start + i])) return false;
        }
        return true;
    }
    return false;
  }

  void putVal(Buf to, int v, bool plain) {
    switch (type(v)) {
      case tStr:
        if (quotedV(v) && !plain) {
          to.byte(34);
          putStr(to, aux(v));
          to.byte(34);
        } else {
          putStr(to, aux(v));
        }
      case tNum:
        putNum(to, f(v));
        if (unitOf(v) != 0) putStr(to, unitOf(v));
      case tBool:
        to.bytes(v == vTrue ? bTrue : bFalse);
      case tList:
        final l = aux(v), start = lists.a[l], n = lists.a[l + 1], sep = lists.a[l + 2];
        var first = true;
        for (var i = 0; i < n; i++) {
          final x = vals.a[start + i];
          if (blank(x)) continue;
          if (!first) {
            if (sep == COMMA) to.byte(44);
            to.byte(32);
          }
          first = false;
          putVal(to, x, plain);
        }
      case tMap:
        fail("a map isn't a valid CSS value");
    }
  }

  // ---- expressions ----
  int eval(int e) {
    final x = exprs.a, a = x[e + 1];
    switch (x[e] & 255) {
      case eLit:
        return consts.a[a];
      case eLocal:
        return stack[base + a];
      case eGlobal:
        final v = globals.a[a];
        if (v == tUndef) fail("undefined variable");
        return v;
      case eAnd:
        final v = eval(a);
        return truthy(v) ? eval(x[e + 2]) : v;
      case eOr:
        final v = eval(a);
        return truthy(v) ? v : eval(x[e + 2]);
      case eNot:
        return boolean(!truthy(eval(a)));
      case eNeg:
        final v = eval(a);
        if (type(v) != tNum) fail("minus");
        return number(-f(v), unitOf(v));
      case eBin:
        final l = eval(a), r = eval(x[e + 2]);
        return bin(x[e] >> 8, l, r);
      case eIf:
        return eval(truthy(eval(a)) ? x[e + 2] : x[e + 3]);
      case eCall:
        return call(a, x[e + 2], x[e + 3]);
      case eBuiltin:
        final n = extra.a[a];
        final a0 = n > 0 ? eval(extra.a[a + 1]) : vNull;
        final a1 = n > 1 ? eval(extra.a[a + 2]) : vNull;
        final a2 = n > 2 ? eval(extra.a[a + 3]) : vNull;
        final a3 = n > 3 ? eval(extra.a[a + 4]) : vNull;
        return builtin(x[e] >> 8, a0, a1, a2, a3, n);
      case eList:
        final mark = openVals.n, n = extra.a[a];
        for (var i = 1; i <= n; i++) openVals.push(eval(extra.a[a + i]));
        return newList(mark, x[e] >> 8);
      case eMap:
        final mark = openVals.n, n = extra.a[a];
        for (var i = 1; i <= n; i++) openVals.push(eval(extra.a[a + i]));
        final start = ents.n;
        for (var i = mark; i < mark + n; i += 2) {
          final k = openVals.a[i];
          ents.push(hash(k));
          ents.push(k);
          ents.push(openVals.a[i + 1]);
        }
        openVals.n = mark;
        return addMap(start, n >> 1);
    }
    final from = scratch.n;
    interpToScratch(e);
    return str(internScratch(from), x[e] >> 8 != 0);
  }

  int addMap(int start, int len) {
    final m = maps.n;
    maps.push(start);
    maps.push(len);
    return mapv(m);
  }

  void interpToScratch(int e) {
    if (exprs.a[e] & 255 != eInterp) return putVal(scratch, eval(e), true);
    final a = exprs.a[e + 1], n = extra.a[a];
    for (var i = 1; i <= n; i++) putVal(scratch, eval(extra.a[a + i]), true);
  }

  int bin(int op, int a, int b) {
    if (op == EQ) return boolean(eq(a, b));
    if (op == NE) return boolean(!eq(a, b));
    if (type(a) == tNum && type(b) == tNum) {
      final x = f(a), y = f(b), u = unitOf(a), w = unitOf(b);
      if (op == MUL) {
        if (u != 0 && w != 0) fail("units");
        return number(x * y, u | w);
      }
      if (u != w && u != 0 && w != 0) fail("units");
      switch (op) {
        case ADD:
          return number(x + y, u | w);
        case SUB:
          return number(x - y, u | w);
        case LT:
          return boolean(x < y && !feq(x, y));
        case LE:
          return boolean(x < y || feq(x, y));
        case GT:
          return boolean(x > y && !feq(x, y));
      }
      return boolean(x > y || feq(x, y));
    }
    if (op != ADD) fail("operands");
    final quoted = type(a) == tStr ? quotedV(a) : type(b) == tStr && quotedV(b);
    final from = scratch.n;
    putVal(scratch, a, true);
    putVal(scratch, b, true);
    return str(internScratch(from), quoted);
  }

  int bind(int d, int args) {
    final to = sp, n = extra.a[args];
    sp += decls.a[d + 2];
    if (sp + 64 > stack.length) fail("too deep");
    if (n > decls.a[d + 1]) fail("too many arguments");
    for (var i = 0; i < n; i++) stack[to + i] = eval(extra.a[args + 1 + i]);
    return to;
  }

  void defaults(int d, int args) {
    final n = decls.a[d + 1], params = decls.a[d];
    for (var i = extra.a[args]; i < n; i++) {
      final x = extra.a[params + i];
      if (x == NONE) fail("missing argument");
      stack[base + i] = eval(x);
    }
  }

  int call(int fn, int args, int name) {
    final d = funcs.a[fn];
    if (d == NONE) return plainCall(name, args);
    final to = bind(d, args), old = base;
    base = to;
    defaults(d, args);
    if (!run(decls.a[d + 3])) fail("function without @return");
    base = old;
    sp = to;
    return ret;
  }

  int plainCall(int name, int args) {
    final mark = openVals.n, n = extra.a[args];
    for (var i = 1; i <= n; i++) openVals.push(eval(extra.a[args + i]));
    final from = scratch.n;
    putStr(scratch, name);
    scratch.byte(40);
    for (var i = 0; i < n; i++) {
      if (i > 0) {
        scratch.byte(44);
        scratch.byte(32);
      }
      putVal(scratch, openVals.a[mark + i], false);
    }
    scratch.byte(41);
    openVals.n = mark;
    return str(internScratch(from), false);
  }

  int builtin(int fn, int a, int b, int c, int d, int n) {
    if (n < need[fn]) fail("missing argument");
    switch (fn) {
      case 1:
        final i = find(a, b, hash(b));
        return i == NONE ? vNull : ents.a[i + 2];
      case 2:
        return boolean(find(a, b, hash(b)) != NONE);
      case 3 || 4:
        if (type(a) != tMap) fail("not a map");
        final m = aux(a), start = maps.a[m], len = maps.a[m + 1], first = vals.n;
        for (var i = 0; i < len; i++) vals.push(ents.a[start + i * 3 + fn - 2]);
        return addList(first, len, COMMA);
      case 5:
        return merge(a, b);
      case 6:
        return str(switch (type(a)) { tNum => S_NUMBER, tStr => S_STRING, tList => S_LIST, tMap => S_MAP, tBool => S_BOOL, _ => S_NULL }, false);
      case 7:
        if (type(b) != tNum) fail("nth");
        final l = len(a), x = f(b), i = x.toInt();
        if (i.toDouble() != x || i == 0 || i.abs() > l) fail("nth");
        return item(a, i < 0 ? l + i : i - 1);
      case 8:
        return number(len(a).toDouble(), 0);
      case 9:
        final l = len(a);
        for (var i = 0; i < l; i++) {
          if (eq(item(a, i), b)) return number((i + 1).toDouble(), 0);
        }
        return vNull;
      case 10:
        var l = len(a);
        if (len(b) < l) l = len(b);
        if (n > 2 && len(c) < l) l = len(c);
        if (n > 3 && len(d) < l) l = len(d);
        final outer = openVals.n;
        for (var i = 0; i < l; i++) {
          final mark = openVals.n;
          openVals.push(item(a, i));
          openVals.push(item(b, i));
          if (n > 2) openVals.push(item(c, i));
          if (n > 3) openVals.push(item(d, i));
          openVals.push(newList(mark, SPACE));
        }
        return newList(outer, COMMA);
      case 11:
        final mark = openVals.n, l = len(a);
        for (var i = 0; i < l; i++) openVals.push(item(a, i));
        openVals.push(b);
        final sep = switch (type(a)) { tList => lists.a[aux(a) + 2], tMap => COMMA, _ => UNDECIDED };
        return newList(mark, sep == UNDECIDED ? SPACE : sep);
      case 12:
        if (type(a) != tStr || type(b) != tNum || n > 2 && type(c) != tNum) fail("str-slice");
        final s = aux(a), l = spans.a[s * 2 + 1];
        var from = f(b).toInt(), to = n > 2 ? f(c).toInt() : -1;
        from = from > 0 ? from - 1 : from == 0 ? 0 : l + from;
        if (from < 0) from = 0;
        to = to < 0 ? l + to + 1 : to > l ? l : to;
        return from >= to ? str(0, quotedV(a)) : str(intern(text, spans.a[s * 2] + from, to - from), quotedV(a));
    }
    return type(a) == tStr ? str(aux(a), false) : a;
  }

  int merge(int a, int b) {
    if (type(a) != tMap) return isEmpty(a) ? b : fail("not a map");
    if (type(b) != tMap) return isEmpty(b) ? a : fail("not a map");
    final x = maps.a[aux(a)], xn = maps.a[aux(a) + 1] * 3, y = maps.a[aux(b)], yn = maps.a[aux(b) + 1] * 3;
    final start = ents.n;
    for (var i = 0; i < xn; i++) ents.push(ents.a[x + i]);
    next:
    for (var i = 0; i < yn; i += 3) {
      final h = ents.a[y + i], k = ents.a[y + i + 1], v = ents.a[y + i + 2];
      for (var j = start; j < start + xn; j += 3) {
        if (ents.a[j] == h && eq(ents.a[j + 1], k)) {
          ents.a[j + 2] = v;
          continue next;
        }
      }
      ents.push(h);
      ents.push(k);
      ents.push(v);
    }
    return addMap(start, (ents.n - start) ~/ 3);
  }

  // ---- statements ----
  bool run(int body) {
    final x = extra.a, n = x[body];
    for (var i = 1; i <= n; i++) {
      if (exec(x[body + i])) return true;
    }
    return false;
  }

  bool exec(int s) {
    final x = stmts.a, a = x[s + 1], b = x[s + 2], c = x[s + 3];
    switch (x[s] & 255) {
      case sSetLocal:
        stack[base + a] = eval(b);
      case sSetGlobal:
        globals.a[a] = eval(b);
      case sReturn:
        ret = eval(a);
        return true;
      case sIf:
        if (truthy(eval(a))) return run(b);
        if (c != NONE) return run(c);
      case sEach:
        return each(a, b, c);
      case sFor:
        final v = eval(b), w = eval(c);
        if (type(v) != tNum || type(w) != tNum) fail("@for");
        var i = f(v).toInt();
        final last = f(w).toInt();
        if (i.toDouble() != f(v) || last.toDouble() != f(w)) fail("@for");
        final step = i <= last ? 1 : -1, stop = x[s] >> 8 != 0 ? last + step : last;
        for (; i != stop; i += step) {
          stack[base + a] = number(i.toDouble(), unitOf(v));
          if (run(x[s + 4])) return true;
        }
      case sInclude:
        final d = mixins.a[a];
        if (d == NONE) fail("undefined mixin");
        final to = bind(d, b), oldBase = base, oldContent = content, n = contents.n;
        if (c != NONE) {
          contents.push(c);
          contents.push(oldBase);
          contents.push(oldContent);
          content = n;
        } else {
          content = NONE;
        }
        base = to;
        defaults(d, b);
        run(decls.a[d + 3]);
        contents.n = n;
        content = oldContent;
        base = oldBase;
        sp = to;
      case sContent:
        if (content != NONE) {
          final oldBase = base, old = content;
          base = contents.a[old + 1];
          content = contents.a[old + 2];
          run(contents.a[old]);
          base = oldBase;
          content = old;
        }
      case sRule:
        rule(a, b);
      case sDecl:
        final from = scratch.n;
        interpToScratch(a);
        final v = eval(b);
        if (blank(v)) {
          scratch.n = from;
          return false;
        }
        startDecl(from);
        putVal(out, v, false);
        out.byte(59);
        out.byte(10);
      case sCustom:
        final from = scratch.n;
        interpToScratch(a);
        startDecl(from);
        interpToScratch(b);
        out.put(scratch, from, scratch.n - from);
        out.byte(59);
        out.byte(10);
        scratch.n = from;
      case sMedia:
        media(a, b);
      case sComment:
        if (selLen > 0) fail("comment in a rule");
        node();
        if (inMedia) indent();
        putStr(out, a);
        out.byte(10);
      case sFunc:
        funcs.a[a] = b;
      case sMixin:
        mixins.a[a] = b;
      case sError:
        fail("@error");
    }
    return false;
  }

  bool each(int vars, int listExpr, int body) {
    final l = eval(listExpr), nvars = extra.a[vars], length = len(l), first = base + extra.a[vars + 1];
    for (var i = 0; i < length; i++) {
      if (nvars == 1) {
        stack[first] = item(l, i);
      } else if (nvars == 2 && type(l) == tMap) {
        final p = maps.a[aux(l)] + i * 3;
        stack[first] = ents.a[p + 1];
        stack[base + extra.a[vars + 2]] = ents.a[p + 2];
      } else {
        final row = item(l, i), n = len(row);
        for (var j = 0; j < nvars; j++) stack[base + extra.a[vars + 1 + j]] = j < n ? item(row, j) : vNull;
      }
      if (run(body)) return true;
    }
    return false;
  }

  void indent() {
    out.byte(32);
    out.byte(32);
  }

  void node() {
    if (count > 0 && groupEnd) out.byte(10);
    count++;
    groupEnd = false;
  }

  void startDecl(int from) {
    if (selLen == 0) fail("declaration outside a rule");
    if (!ruleOpen) {
      node();
      if (inMedia) indent();
      for (var i = 0; i < selLen; i++) {
        if (i > 0) {
          out.byte(44);
          out.byte(32);
        }
        putStr(out, sels.a[selStart + i]);
      }
      out.bytes(bOpen);
      ruleOpen = true;
    }
    indent();
    if (inMedia) indent();
    out.put(scratch, from, scratch.n - from);
    out.byte(58);
    out.byte(32);
    scratch.n = from;
  }

  void closeRule() {
    if (!ruleOpen) return;
    if (inMedia) indent();
    out.byte(125);
    out.byte(10);
    ruleOpen = false;
  }

  void rule(int sel, int body) {
    closeRule();
    final from = scratch.n;
    interpToScratch(sel);
    final oldStart = selStart, oldLen = selLen, start = sels.n, stop = scratch.n;
    var comma = false;
    for (var i = from; i < stop; i++) comma = comma || scratch.a[i] == 44;
    if (oldLen == 0 && !comma) {
      sels.push(internScratch(from));
    } else {
      for (var i = from; i < stop;) {
        var to = i;
        while (to < stop && scratch.a[to] != 44) to++;
        var p = i, q = to;
        while (p < q && isWs(scratch.a[p])) p++;
        while (q > p && isWs(scratch.a[q - 1])) q--;
        for (var k = 0; k < (oldLen == 0 ? 1 : oldLen); k++) {
          final mark = scratch.n;
          if (oldLen > 0) {
            final parent = sels.a[oldStart + k];
            var hasParent = false;
            for (var j = p; j < q; j++) {
              final c = scratch.a[j];
              if (c == 38) {
                hasParent = true;
                putStr(scratch, parent);
              } else {
                scratch.byte(c);
              }
            }
            if (!hasParent) {
              scratch.n = mark;
              putStr(scratch, parent);
              scratch.byte(32);
              scratch.put(scratch, p, q - p);
            }
          } else {
            scratch.put(scratch, p, q - p);
          }
          sels.push(internScratch(mark));
        }
        i = to + 1;
      }
      scratch.n = from;
    }
    selStart = start;
    selLen = sels.n - start;
    run(body);
    closeRule();
    sels.n = start;
    selStart = oldStart;
    selLen = oldLen;
    if (oldLen == 0 && !inMedia && count > 0) groupEnd = true;
  }

  void media(int query, int body) {
    if (inMedia || selLen > 0) fail("nested @media");
    final from = scratch.n;
    interpToScratch(query);
    final start = out.n, oldCount = count, oldEnd = groupEnd;
    node();
    out.bytes(bMedia);
    out.put(scratch, from, scratch.n - from);
    out.bytes(bOpen);
    scratch.n = from;
    count = 0;
    groupEnd = false;
    inMedia = true;
    run(body);
    inMedia = false;
    if (count == 0) {
      out.n = start;
      count = oldCount;
      groupEnd = oldEnd;
    } else {
      out.byte(125);
      out.byte(10);
      count = oldCount + 1;
      groupEnd = false;
    }
  }

  void compile(Uint8List source) {
    src.reserve(source.length + 2);
    src.a.setRange(0, source.length, source);
    src.a.fillRange(source.length, source.length + 10, 0);
    src.n = source.length + 2;
    intern(src, 0, 0);
    for (final n in names) {
      final from = scratch.n;
      scratch.reserve(n.length);
      for (var i = 0; i < n.length; i++) scratch.byte(n.codeUnitAt(i));
      internScratch(from);
    }
    final body = pBody(0);
    sp = maxSlot;
    run(body);
  }
}

void main(List<String> args) {
  final src = File(args[0]).readAsBytesSync();
  var e = Engine();
  try {
    if (args.length < 2) {
      e.compile(src);
      stdout.add(Uint8List.sublistView(e.out.a, 0, e.out.n));
      return;
    }
    final n = int.parse(args[1]), fresh = args[2] == "fresh";
    final times = <int>[];
    final watch = Stopwatch()..start();
    var total = 0;
    for (var i = 0; i < n; i++) {
      final t = watch.elapsedTicks;
      if (fresh) {
        e = Engine();
      } else {
        e.reset();
      }
      e.compile(src);
      times.add(watch.elapsedTicks - t);
      total += e.out.n;
    }
    final half = times.sublist(n ~/ 2)..sort();
    final scale = 1e9 / watch.frequency;
    print('${(half[half.length ~/ 2] * scale).round()} ${(half[0] * scale).round()} ${total ~/ n}');
  } on SassError catch (m) {
    print('Error: ${m.message} at ${e.pos}');
    exit(1);
  }
}
