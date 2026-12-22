// The Go version of mini.rs. Same design, function by function.
// Every array holds pointer-free structs, so the garbage collector never scans them.
package main

import (
	"encoding/binary"
	"fmt"
	"math"
	"math/bits"
	"os"
	"slices"
	"strconv"
	"time"
)

const NONE = ^uint32(0)

type failure string

func fail(m string) { panic(failure(m)) }

const (
	tUndef uint8 = iota
	tNull
	tBool
	tNum
	tStr
	tList
	tMap
)

type V struct {
	t, flag uint8
	aux     uint32
	bits    uint64
}

var null = V{t: tNull}

func num(n float64, unit uint32) V { return V{t: tNum, aux: unit, bits: math.Float64bits(n)} }
func str(id uint32, quoted bool) V {
	v := V{t: tStr, aux: id}
	if quoted {
		v.flag = 1
	}
	return v
}
func boolean(b bool) V {
	v := V{t: tBool}
	if b {
		v.bits = 1
	}
	return v
}
func list(i uint32) V      { return V{t: tList, aux: i} }
func mapv(i uint32) V      { return V{t: tMap, aux: i} }
func (v V) f() float64     { return math.Float64frombits(v.bits) }
func (v V) truthy() bool   { return !(v.t == tNull || v.t == tBool && v.bits == 0) }

const (
	UNDECIDED uint8 = iota
	SPACE
	COMMA
)

type List struct {
	start, len uint32
	sep        uint8
}
type Map struct{ start, len uint32 }
type Ent struct {
	hash uint64
	k, v V
}

const (
	eLit uint8 = iota
	eLocal
	eGlobal
	eAnd
	eOr
	eNot
	eNeg
	eBin
	eIf
	eCall
	eBuiltin
	eList
	eMap
	eInterp
)

type Expr struct {
	k, f    uint8
	a, b, c uint32
}

const (
	sSetLocal uint8 = iota
	sSetGlobal
	sRule
	sDecl
	sCustom
	sEach
	sIf
	sFor
	sReturn
	sInclude
	sContent
	sMedia
	sComment
	sFunc
	sMixin
	sError
)

type Stmt struct {
	k, f       uint8
	a, b, c, d uint32
}
type Decl struct{ params, nparams, nslots, body uint32 }
type Content struct{ body, base, prev uint32 }
type Span struct{ at, n uint32 }
type Local struct{ name, slot uint32 }

const (
	ADD uint8 = iota
	SUB
	MUL
	EQ
	NE
	LT
	LE
	GT
	GE
)

var names = [...]string{"map-get", "map-has-key", "map-keys", "map-values", "map-merge", "type-of", "nth", "length", "index", "zip", "append", "str-slice", "unquote", "if", "true", "false", "null", "number", "string", "list", "map", "bool", "!important", "-"}

const (
	B_LAST = 13 + iota
	S_IF
	S_TRUE
	S_FALSE
	S_NULL
	S_NUMBER
	S_STRING
	S_LIST
	S_MAP
	S_BOOL
	S_IMPORTANT
)

func mix(a, b uint64) uint64 {
	hi, lo := bits.Mul64(a^0x9e3779b97f4a7c15, b^0xe7037ed1a0b428db)
	return hi ^ lo
}
func hashBytes(s []byte) uint32 {
	h := uint64(len(s))
	for len(s) > 16 {
		h = mix(h^binary.LittleEndian.Uint64(s), binary.LittleEndian.Uint64(s[8:]))
		s = s[16:]
	}
	var a, b uint64
	n := len(s)
	if n >= 8 {
		a = binary.LittleEndian.Uint64(s)
		b = binary.LittleEndian.Uint64(s[n-8:])
	} else if n >= 4 {
		a = uint64(binary.LittleEndian.Uint32(s))
		b = uint64(binary.LittleEndian.Uint32(s[n-4:]))
	} else if n > 0 {
		a = uint64(s[0]) | uint64(s[n/2])<<8 | uint64(s[n-1])<<16
	}
	return uint32(mix(h^a, b))
}
func feq(a, b float64) bool {
	return a == b || math.Abs(a-b) <= 1e-11 && math.Round(a*1e11) == math.Round(b*1e11)
}
func isDigit(c byte) bool { return c >= '0' && c <= '9' }
func isAlpha(c byte) bool { return c|32 >= 'a' && c|32 <= 'z' }
func isIdent(c byte) bool { return isAlpha(c) || isDigit(c) || c == '-' || c == '_' || c >= 0x80 }
func isWs(c byte) bool    { return c == ' ' || c == '\n' || c == '\t' || c == '\r' }

func putNum(out []byte, n float64) []byte {
	a := math.Abs(n)
	if !(a < 1e5) {
		fail("large number")
	}
	s := a * 1e10
	rounded := math.Round(s)
	if math.Abs(math.Abs(s-rounded)-0.5) < 1e-5 && math.Trunc(a) != a {
		fail("a tie in the eleventh decimal")
	}
	r := uint64(rounded)
	if r == 0 {
		return append(out, '0')
	}
	if n < 0 {
		out = append(out, '-')
	}
	whole, frac := r/10_000_000_000, r%10_000_000_000
	if whole < 10 {
		out = append(out, '0'+byte(whole))
	} else {
		var buf [8]byte
		at := 8
		for whole > 0 {
			at--
			buf[at&7] = '0' + byte(whole%10)
			whole /= 10
		}
		out = append(out, buf[at:]...)
	}
	if frac != 0 {
		digits := 10
		for frac%100 == 0 {
			frac /= 100
			digits -= 2
		}
		if frac%10 == 0 {
			frac /= 10
			digits--
		}
		var buf [11]byte
		buf[0] = '.'
		for i := digits; i >= 1; i-- {
			buf[i] = '0' + byte(frac%10)
			frac /= 10
		}
		out = append(out, buf[:digits+1]...)
	}
	return out
}

type Engine struct {
	src                             []byte
	pos                             int
	text                            []byte
	spans                           []Span
	hashes, table                   []uint32
	exprs                           []Expr
	stmts                           []Stmt
	extra                           []uint32
	consts                          []V
	decls                           []Decl
	globalsOf, funcsOf, mixinsOf    []uint32
	declared                        []bool
	locals                          []Local
	nextSlot, maxSlot               uint32
	inCallable                      bool
	depth                           uint32
	openItems                       []uint32
	globals                         []V
	funcs, mixins                   []uint32
	stack                           []V
	base, sp                        uint32
	ret                             V
	vals                            []V
	lists                           []List
	ents                            []Ent
	maps                            []Map
	openVals                        []V
	contents                        []Content
	content                         uint32
	scratch, out                    []byte
	sels                            []uint32
	selStart, selLen                uint32
	ruleOpen, inMedia, groupEnd     bool
	count                           uint32
}

func newEngine() *Engine {
	return &Engine{table: make([]uint32, 4096), stack: make([]V, 16384), content: NONE, ret: null}
}
func (e *Engine) reset() {
	clear(e.table)
	*e = Engine{
		src: e.src[:0], text: e.text[:0], spans: e.spans[:0], hashes: e.hashes[:0], table: e.table, exprs: e.exprs[:0], stmts: e.stmts[:0],
		extra: e.extra[:0], consts: e.consts[:0], decls: e.decls[:0], globalsOf: e.globalsOf[:0], funcsOf: e.funcsOf[:0], mixinsOf: e.mixinsOf[:0],
		declared: e.declared[:0], locals: e.locals[:0], openItems: e.openItems[:0], globals: e.globals[:0], funcs: e.funcs[:0], mixins: e.mixins[:0],
		stack: e.stack, vals: e.vals[:0], lists: e.lists[:0], ents: e.ents[:0], maps: e.maps[:0], openVals: e.openVals[:0], contents: e.contents[:0],
		content: NONE, scratch: e.scratch[:0], out: e.out[:0], sels: e.sels[:0], ret: null,
	}
}

// ---- text ----
func (e *Engine) str(id uint32) []byte {
	s := e.spans[id]
	return e.text[s.at : s.at+s.n]
}
func (e *Engine) intern(s []byte) uint32 {
	h := hashBytes(s)
	table := e.table
	mask := uint32(len(table) - 1)
	i := h & mask
	for table[i] != 0 {
		x := table[i] - 1
		if e.hashes[x] == h && string(e.str(x)) == string(s) {
			return x
		}
		i = (i + 1) & mask
	}
	id := uint32(len(e.spans))
	e.spans = append(e.spans, Span{uint32(len(e.text)), uint32(len(s))})
	e.hashes = append(e.hashes, h)
	e.text = append(e.text, s...)
	if int(id+1)*2 > len(table) {
		table = make([]uint32, len(table)*2)
		e.table = table
		mask = uint32(len(table) - 1)
		for j, h := range e.hashes[:id] {
			k := h & mask
			for table[k] != 0 {
				k = (k + 1) & mask
			}
			table[k] = uint32(j) + 1
		}
		i = h & mask
		for table[i] != 0 {
			i = (i + 1) & mask
		}
	}
	table[i] = id + 1
	return id
}
func (e *Engine) internScratch(from int) uint32 {
	id := e.intern(e.scratch[from:])
	e.scratch = e.scratch[:from]
	return id
}
func indexOf(of *[]uint32, id, next uint32) (uint32, bool) {
	for int(id) >= len(*of) {
		*of = append(*of, 0)
	}
	if x := (*of)[id]; x != 0 {
		return x - 1, false
	}
	(*of)[id] = next + 1
	return next, true
}
func (e *Engine) global(name uint32) uint32 {
	i, fresh := indexOf(&e.globalsOf, name, uint32(len(e.globals)))
	if fresh {
		e.globals = append(e.globals, V{})
		e.declared = append(e.declared, false)
	}
	return i
}
func (e *Engine) fn(name uint32) uint32 {
	i, fresh := indexOf(&e.funcsOf, name, uint32(len(e.funcs)))
	if fresh {
		e.funcs = append(e.funcs, NONE)
	}
	return i
}
func (e *Engine) mixin(name uint32) uint32 {
	i, fresh := indexOf(&e.mixinsOf, name, uint32(len(e.mixins)))
	if fresh {
		e.mixins = append(e.mixins, NONE)
	}
	return i
}

// ---- parser ----
func (e *Engine) cur() byte { return e.src[e.pos] }
func (e *Engine) ws() {
	src, i := e.src, e.pos
	for {
		c := src[i]
		if isWs(c) {
			i++
		} else if c == '/' && src[i+1] == '/' {
			for src[i] != '\n' && src[i] != 0 {
				i++
			}
		} else {
			break
		}
	}
	e.pos = i
}
func (e *Engine) expect(c byte) {
	e.ws()
	if e.cur() != c {
		fail("unexpected character")
	}
	e.pos++
}
func (e *Engine) end() {
	e.ws()
	if e.cur() != '}' {
		e.expect(';')
	}
}
func (e *Engine) expr(k, f uint8, a, b, c uint32) uint32 {
	e.exprs = append(e.exprs, Expr{k, f, a, b, c})
	return uint32(len(e.exprs) - 1)
}
func (e *Engine) stmt(k, f uint8, a, b, c, d uint32) uint32 {
	e.stmts = append(e.stmts, Stmt{k, f, a, b, c, d})
	return uint32(len(e.stmts) - 1)
}
func (e *Engine) lit(v V) uint32 {
	e.consts = append(e.consts, v)
	return e.expr(eLit, 0, uint32(len(e.consts)-1), 0, 0)
}
func (e *Engine) open(x uint32) { e.openItems = append(e.openItems, x) }
func (e *Engine) close(mark int) uint32 {
	p := uint32(len(e.extra))
	e.extra = append(e.extra, uint32(len(e.openItems)-mark))
	e.extra = append(e.extra, e.openItems[mark:]...)
	e.openItems = e.openItems[:mark]
	return p
}
func (e *Engine) scanIdent() {
	src, i := e.src, e.pos
	for isIdent(src[i]) {
		i++
	}
	e.pos = i
}
func (e *Engine) word() uint32 {
	from := e.pos
	e.scanIdent()
	if from == e.pos {
		fail("expected a name")
	}
	return e.intern(e.src[from:e.pos])
}
func (e *Engine) local(name uint32) uint32 {
	for i := len(e.locals) - 1; i >= 0; i-- {
		if e.locals[i].name == name {
			return e.locals[i].slot
		}
	}
	return NONE
}
func (e *Engine) declare(name uint32) uint32 {
	slot := e.nextSlot
	e.nextSlot++
	e.maxSlot = max(e.maxSlot, e.nextSlot)
	e.locals = append(e.locals, Local{name, slot})
	return slot
}
func (e *Engine) varName() uint32 { e.expect('$'); return e.word() }
func (e *Engine) startsWith(k string) bool {
	return len(e.src)-e.pos > len(k) && string(e.src[e.pos:e.pos+len(k)]) == k
}
func (e *Engine) kw(k string) bool { return e.startsWith(k) && !isIdent(e.src[e.pos+len(k)]) }

func (e *Engine) pComma() uint32 {
	first := e.pSpace()
	e.ws()
	if e.cur() != ',' {
		return first
	}
	return e.pCommas(first)
}
func (e *Engine) pCommas(first uint32) uint32 {
	mark := len(e.openItems)
	e.open(first)
	for e.cur() == ',' {
		e.pos++
		e.ws()
		if c := e.cur(); c == ')' || c == ';' || c == '{' || c == '}' {
			break
		}
		e.open(e.pSpace())
		e.ws()
	}
	return e.expr(eList, COMMA, e.close(mark), 0, 0)
}
func (e *Engine) starts() bool {
	c := e.cur()
	if isIdent(c) {
		return true
	}
	switch c {
	case '.', '#', '$', '"', '\'', '(', '+':
		return true
	case '!':
		return e.src[e.pos+1] != '='
	}
	return false
}
func (e *Engine) pSpace() uint32 {
	first := e.pOr()
	e.ws()
	if !e.starts() {
		return first
	}
	mark := len(e.openItems)
	e.open(first)
	for e.starts() {
		e.open(e.pOr())
		e.ws()
	}
	return e.expr(eList, SPACE, e.close(mark), 0, 0)
}
func (e *Engine) pOr() uint32 {
	a := e.pAnd()
	for {
		e.ws()
		if e.cur() != 'o' || !e.kw("or") {
			return a
		}
		e.pos += 2
		e.ws()
		a = e.expr(eOr, 0, a, e.pAnd(), 0)
	}
}
func (e *Engine) pAnd() uint32 {
	a := e.pEq()
	for {
		e.ws()
		if e.cur() != 'a' || !e.kw("and") {
			return a
		}
		e.pos += 3
		e.ws()
		a = e.expr(eAnd, 0, a, e.pEq(), 0)
	}
}
func (e *Engine) pEq() uint32 {
	a := e.pRel()
	for {
		e.ws()
		c := e.cur()
		if c != '=' && c != '!' || e.src[e.pos+1] != '=' {
			return a
		}
		e.pos += 2
		e.ws()
		op := NE
		if c == '=' {
			op = EQ
		}
		a = e.expr(eBin, op, a, e.pRel(), 0)
	}
}
func (e *Engine) pRel() uint32 {
	a := e.pAdd()
	for {
		e.ws()
		c := e.cur()
		if c != '<' && c != '>' {
			return a
		}
		e.pos++
		op := GT
		if c == '<' {
			op = LT
		}
		if e.cur() == '=' {
			op++
			e.pos++
		}
		e.ws()
		a = e.expr(eBin, op, a, e.pAdd(), 0)
	}
}
func (e *Engine) pAdd() uint32 {
	a := e.pMul()
	for {
		e.ws()
		c := e.cur()
		if c != '+' && c != '-' {
			return a
		}
		if isWs(e.src[e.pos-1]) && !isWs(e.src[e.pos+1]) {
			return a
		}
		e.pos++
		e.ws()
		op := SUB
		if c == '+' {
			op = ADD
		}
		a = e.expr(eBin, op, a, e.pMul(), 0)
	}
}
func (e *Engine) pMul() uint32 {
	a := e.pUnary()
	for {
		e.ws()
		c := e.cur()
		if c == '/' {
			fail("division")
		}
		if c != '*' {
			return a
		}
		e.pos++
		e.ws()
		a = e.expr(eBin, MUL, a, e.pUnary(), 0)
	}
}
func (e *Engine) pUnary() uint32 {
	c, d := e.src[e.pos], e.src[e.pos+1]
	if c == 'n' && e.kw("not") {
		e.pos += 3
		e.ws()
		return e.expr(eNot, 0, e.pUnary(), 0, 0)
	}
	if c == '-' && (d == '$' || d == '(') {
		e.pos++
		return e.expr(eNeg, 0, e.pUnary(), 0, 0)
	}
	if isDigit(c) || c == '.' || (c == '-' || c == '+') && (isDigit(d) || d == '.') {
		return e.pNumber()
	}
	switch c {
	case '$':
		e.pos++
		name := e.word()
		if slot := e.local(name); slot != NONE {
			return e.expr(eLocal, 0, slot, 0, 0)
		}
		return e.expr(eGlobal, 0, e.global(name), name, 0)
	case '(':
		return e.pParen()
	case '"', '\'':
		return e.pString()
	case '!':
		e.pos++
		e.ws()
		if !e.kw("important") {
			fail("unknown flag")
		}
		e.pos += 9
		return e.lit(str(S_IMPORTANT, false))
	}
	if c == '#' && d != '{' {
		from := e.pos
		e.pos++
		e.scanIdent()
		return e.lit(str(e.intern(e.src[from:e.pos]), false))
	}
	if !isIdent(c) && c != '#' {
		fail("expected an expression")
	}
	return e.pIdent()
}

var pow10 = [19]float64{1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18}

func (e *Engine) pNumber() uint32 {
	src, i := e.src, e.pos
	neg := src[i] == '-'
	if neg || src[i] == '+' {
		i++
	}
	var m uint64
	digits, decimals := 0, 0
	for isDigit(src[i]) {
		m = m*10 + uint64(src[i]-'0')
		digits++
		i++
	}
	if src[i] == '.' {
		i++
		for isDigit(src[i]) {
			m = m*10 + uint64(src[i]-'0')
			digits++
			decimals++
			i++
		}
	}
	if digits > 18 || m >= 1<<53 {
		fail("long number")
	}
	n := float64(m) / pow10[decimals]
	if neg {
		n = -n
	}
	from := i
	if src[i] == '%' {
		i++
	} else {
		for isAlpha(src[i]) {
			i++
		}
	}
	e.pos = i
	unit := uint32(0)
	if from != i {
		unit = e.intern(src[from:i])
	}
	return e.lit(num(n, unit))
}
func (e *Engine) pParen() uint32 {
	e.pos++
	e.ws()
	if e.cur() == ')' {
		e.pos++
		return e.expr(eList, UNDECIDED, e.close(len(e.openItems)), 0, 0)
	}
	first := e.pSpace()
	e.ws()
	x := first
	if e.cur() == ':' {
		mark := len(e.openItems)
		e.pos++
		e.ws()
		v := e.pSpace()
		e.open(first)
		e.open(v)
		e.ws()
		for e.cur() == ',' {
			e.pos++
			e.ws()
			if e.cur() == ')' {
				break
			}
			k := e.pSpace()
			e.expect(':')
			e.ws()
			v := e.pSpace()
			e.open(k)
			e.open(v)
			e.ws()
		}
		x = e.expr(eMap, 0, e.close(mark), 0, 0)
	} else if e.cur() == ',' {
		x = e.pCommas(first)
	}
	e.expect(')')
	return x
}
func (e *Engine) flush(from, to int) {
	if from < to {
		e.open(e.lit(str(e.intern(e.src[from:to]), false)))
	}
}
func (e *Engine) pHole() {
	e.pos += 2
	e.ws()
	e.open(e.pComma())
	e.expect('}')
}
func (e *Engine) interp(mark int, quoted bool) uint32 {
	n := len(e.openItems) - mark
	if n == 0 {
		return e.lit(str(0, quoted))
	}
	if n == 1 {
		x := e.exprs[e.openItems[mark]]
		if x.k == eLit && e.consts[x.a].t == tStr {
			e.openItems = e.openItems[:mark]
			return e.lit(str(e.consts[x.a].aux, quoted))
		}
	}
	f := uint8(0)
	if quoted {
		f = 1
	}
	return e.expr(eInterp, f, e.close(mark), 0, 0)
}
func (e *Engine) hole() bool { return e.src[e.pos] == '#' && e.src[e.pos+1] == '{' }
func (e *Engine) pString() uint32 {
	q := e.cur()
	e.pos++
	mark := len(e.openItems)
	from := e.pos
	for {
		c := e.cur()
		if c == q {
			break
		}
		if c == '\\' || c == '\n' || c == 0 {
			fail("string")
		}
		if e.hole() {
			e.flush(from, e.pos)
			e.pHole()
			from = e.pos
			continue
		}
		e.pos++
	}
	e.flush(from, e.pos)
	e.pos++
	return e.interp(mark, true)
}
func (e *Engine) pIdent() uint32 {
	from := e.pos
	e.scanIdent()
	if e.cur() == '(' {
		return e.pCall(e.intern(e.src[from:e.pos]))
	}
	if !e.hole() {
		id := e.intern(e.src[from:e.pos])
		switch id {
		case S_TRUE:
			return e.lit(boolean(true))
		case S_FALSE:
			return e.lit(boolean(false))
		case S_NULL:
			return e.lit(null)
		}
		return e.lit(str(id, false))
	}
	mark := len(e.openItems)
	for {
		if isIdent(e.cur()) {
			e.pos++
		} else if e.hole() {
			e.flush(from, e.pos)
			e.pHole()
			from = e.pos
		} else {
			break
		}
	}
	e.flush(from, e.pos)
	return e.interp(mark, false)
}
func (e *Engine) pArgs() uint32 {
	e.expect('(')
	mark := len(e.openItems)
	e.ws()
	for e.cur() != ')' {
		e.open(e.pSpace())
		e.ws()
		if e.cur() == ',' {
			e.pos++
			e.ws()
		} else if e.cur() != ')' {
			fail("argument")
		}
	}
	e.pos++
	return e.close(mark)
}
func (e *Engine) pCall(name uint32) uint32 {
	args := e.pArgs()
	n := e.extra[args]
	if name == S_IF {
		if n != 3 {
			fail("if() needs three arguments")
		}
		x := e.extra[args+1:]
		return e.expr(eIf, 0, x[0], x[1], x[2])
	}
	if name >= 1 && name <= B_LAST {
		if n > 4 {
			fail("too many arguments")
		}
		return e.expr(eBuiltin, uint8(name), args, 0, 0)
	}
	return e.expr(eCall, 0, e.fn(name), args, name)
}
func (e *Engine) pText(stop, stop2 byte) uint32 {
	e.ws()
	mark := len(e.openItems)
	from := e.pos
	for {
		c := e.cur()
		if c == stop || c == stop2 {
			break
		}
		if c == 0 {
			fail("unexpected end")
		}
		if e.hole() {
			e.flush(from, e.pos)
			e.pHole()
			from = e.pos
			continue
		}
		e.pos++
	}
	to := e.pos
	for to > from && isWs(e.src[to-1]) {
		to--
	}
	e.flush(from, to)
	return e.interp(mark, false)
}
func (e *Engine) pMedia() uint32 {
	mark := len(e.openItems)
	e.ws()
	from := e.pos
	for e.cur() != '{' {
		if e.cur() == '(' {
			for e.cur() != ':' {
				if e.cur() == ')' || e.cur() == 0 {
					fail("media query")
				}
				e.pos++
			}
			e.pos++
			if e.cur() != ' ' {
				fail("media query")
			}
			e.pos++
			e.flush(from, e.pos)
			e.open(e.pSpace())
			e.ws()
			from = e.pos
			e.expect(')')
		} else if e.cur() == 0 {
			fail("media query")
		} else {
			e.pos++
		}
	}
	to := e.pos
	for to > from && isWs(e.src[to-1]) {
		to--
	}
	e.flush(from, to)
	return e.interp(mark, false)
}
func (e *Engine) pBody(stop byte) uint32 {
	mark := len(e.openItems)
	for {
		e.ws()
		c := e.cur()
		if c == stop {
			break
		}
		if c == ';' {
			e.pos++
			continue
		}
		if c == 0 {
			fail("unexpected end")
		}
		e.open(e.pStmt())
	}
	return e.close(mark)
}
func (e *Engine) pBlock() uint32 {
	e.expect('{')
	n, slot := len(e.locals), e.nextSlot
	e.depth++
	b := e.pBody('}')
	e.pos++
	e.depth--
	e.locals = e.locals[:n]
	e.nextSlot = slot
	return b
}
func (e *Engine) pStmt() uint32 {
	switch e.cur() {
	case '$':
		name := e.varName()
		e.expect(':')
		e.ws()
		x := e.pComma()
		e.end()
		if slot := e.local(name); slot != NONE {
			return e.stmt(sSetLocal, 0, slot, x, 0, 0)
		}
		if !e.inCallable {
			g := e.global(name)
			if e.depth == 0 || e.declared[g] {
				e.declared[g] = true
				return e.stmt(sSetGlobal, 0, g, x, 0, 0)
			}
		}
		return e.stmt(sSetLocal, 0, e.declare(name), x, 0, 0)
	case '@':
		e.pos++
		return e.pAt()
	case '/':
		from := e.pos
		e.pos += 2
		for !(e.cur() == '*' && e.src[e.pos+1] == '/') {
			if e.cur() == 0 {
				fail("comment")
			}
			e.pos++
		}
		e.pos += 2
		return e.stmt(sComment, 0, e.intern(e.src[from:e.pos]), 0, 0, 0)
	}
	if e.cur() == '-' && e.src[e.pos+1] == '-' {
		p := e.pText(':', ';')
		e.expect(':')
		v := e.pText(';', '}')
		e.end()
		return e.stmt(sCustom, 0, p, v, 0, 0)
	}
	if e.ruleNext() {
		s := e.pText('{', '{')
		b := e.pBlock()
		return e.stmt(sRule, 0, s, b, 0, 0)
	}
	p := e.pText(':', ';')
	e.expect(':')
	e.ws()
	v := e.pComma()
	e.end()
	return e.stmt(sDecl, 0, p, v, 0, 0)
}
func (e *Engine) ruleNext() bool {
	src, holes := e.src, 0
	for i := e.pos; ; i++ {
		switch src[i] {
		case '#':
			if src[i+1] == '{' {
				holes++
				i++
			}
		case '}':
			if holes == 0 {
				return false
			}
			holes--
		case '{':
			if holes == 0 {
				return true
			}
		case ';':
			if holes == 0 {
				return false
			}
		case 0:
			fail("unexpected end")
		}
	}
}
func (e *Engine) pIf() uint32 {
	e.ws()
	c := e.pSpace()
	then := e.pBlock()
	e.ws()
	other := NONE
	if e.cur() == '@' && e.startsWith("@else") {
		e.pos += 5
		e.ws()
		if e.kw("if") {
			e.pos += 2
			mark := len(e.openItems)
			e.open(e.pIf())
			other = e.close(mark)
		} else {
			other = e.pBlock()
		}
	}
	return e.stmt(sIf, 0, c, then, other, 0)
}
func (e *Engine) pAt() uint32 {
	from := e.pos
	e.scanIdent()
	isFn := false
	switch string(e.src[from:e.pos]) {
	case "if":
		return e.pIf()
	case "each":
		mark := len(e.openItems)
		for {
			e.open(e.varName())
			e.ws()
			if e.cur() != ',' {
				break
			}
			e.pos++
		}
		if !e.kw("in") {
			fail("expected in")
		}
		e.pos += 2
		e.ws()
		l := e.pComma()
		n, slot := len(e.locals), e.nextSlot
		for i := mark; i < len(e.openItems); i++ {
			e.openItems[i] = e.declare(e.openItems[i])
		}
		vars := e.close(mark)
		b := e.pBlock()
		e.locals, e.nextSlot = e.locals[:n], slot
		return e.stmt(sEach, 0, vars, l, b, 0)
	case "for":
		v := e.varName()
		e.ws()
		if !e.kw("from") {
			fail("expected from")
		}
		e.pos += 4
		e.ws()
		a := e.pOr()
		e.ws()
		f := uint8(0)
		if e.kw("through") {
			f = 1
			e.pos += 7
		} else if e.kw("to") {
			e.pos += 2
		} else {
			fail("expected through")
		}
		e.ws()
		b := e.pOr()
		n, slot := len(e.locals), e.nextSlot
		s := e.declare(v)
		body := e.pBlock()
		e.locals, e.nextSlot = e.locals[:n], slot
		return e.stmt(sFor, f, s, a, b, body)
	case "return":
		e.ws()
		x := e.pComma()
		e.end()
		return e.stmt(sReturn, 0, x, 0, 0, 0)
	case "error":
		e.ws()
		x := e.pComma()
		e.end()
		return e.stmt(sError, 0, x, 0, 0, 0)
	case "content":
		e.end()
		return e.stmt(sContent, 0, 0, 0, 0, 0)
	case "include":
		e.ws()
		m := e.mixin(e.word())
		var args uint32
		if e.cur() == '(' {
			args = e.pArgs()
		} else {
			args = e.close(len(e.openItems))
		}
		e.ws()
		body := NONE
		if e.cur() == '{' {
			body = e.pBlock()
		} else {
			e.end()
		}
		return e.stmt(sInclude, 0, m, args, body, 0)
	case "media":
		q := e.pMedia()
		b := e.pBlock()
		return e.stmt(sMedia, 0, q, b, 0, 0)
	case "function":
		isFn = true
	case "mixin":
	default:
		fail("unknown at-rule")
	}
	if e.depth != 0 {
		fail("nested declaration")
	}
	e.ws()
	id := e.word()
	k, index := sMixin, uint32(0)
	if isFn {
		k, index = sFunc, e.fn(id)
	} else {
		index = e.mixin(id)
	}
	mark := len(e.openItems)
	e.inCallable, e.maxSlot = true, 0
	e.ws()
	if e.cur() == '(' {
		e.pos++
		e.ws()
		for e.cur() != ')' {
			p := e.varName()
			e.ws()
			def := NONE
			if e.cur() == ':' {
				e.pos++
				e.ws()
				def = e.pSpace()
				e.ws()
			}
			e.declare(p)
			e.open(def)
			if e.cur() == ',' {
				e.pos++
				e.ws()
			} else if e.cur() != ')' {
				fail("parameter")
			}
		}
		e.pos++
	}
	nparams := uint32(len(e.openItems) - mark)
	params := e.close(mark) + 1
	body := e.pBlock()
	e.decls = append(e.decls, Decl{params, nparams, e.maxSlot, body})
	e.locals, e.nextSlot, e.inCallable = e.locals[:0], 0, false
	return e.stmt(k, 0, index, uint32(len(e.decls)-1), 0, 0)
}

// ---- values ----
func (e *Engine) newList(mark int, sep uint8) V {
	start := uint32(len(e.vals))
	e.vals = append(e.vals, e.openVals[mark:]...)
	e.lists = append(e.lists, List{start, uint32(len(e.openVals) - mark), sep})
	e.openVals = e.openVals[:mark]
	return list(uint32(len(e.lists) - 1))
}
func (e *Engine) pair(a, b V) V {
	start := uint32(len(e.vals))
	e.vals = append(e.vals, a, b)
	e.lists = append(e.lists, List{start, 2, SPACE})
	return list(uint32(len(e.lists) - 1))
}
func (e *Engine) len(v V) uint32 {
	switch v.t {
	case tList:
		return e.lists[v.aux].len
	case tMap:
		return e.maps[v.aux].len
	}
	return 1
}
func (e *Engine) item(v V, i uint32) V {
	switch v.t {
	case tList:
		return e.vals[e.lists[v.aux].start+i]
	case tMap:
		x := &e.ents[e.maps[v.aux].start+i]
		return e.pair(x.k, x.v)
	}
	return v
}
func (e *Engine) eq(a, b V) bool {
	if a.t != b.t {
		return false
	}
	switch a.t {
	case tNum:
		return a.aux == b.aux && feq(a.f(), b.f())
	case tStr, tMap:
		return a.aux == b.aux
	case tBool:
		return a.bits == b.bits
	case tList:
		x, y := e.lists[a.aux], e.lists[b.aux]
		if x.len != y.len || x.sep != y.sep {
			return false
		}
		for i := range x.len {
			if !e.eq(e.vals[x.start+i], e.vals[y.start+i]) {
				return false
			}
		}
	}
	return true
}
func (e *Engine) hash(v V) uint64 {
	switch v.t {
	case tNum:
		return mix(math.Float64bits(math.Round(v.f()*1e11)), uint64(v.aux))
	case tStr:
		return mix(uint64(v.aux), 4)
	case tList:
		return mix(uint64(e.lists[v.aux].len), 5)
	}
	return mix(v.bits, uint64(v.t))
}
func (e *Engine) find(m, key V, h uint64) uint32 {
	if m.t != tMap {
		if !e.isEmpty(m) {
			fail("not a map")
		}
		return NONE
	}
	r := e.maps[m.aux]
	ents := e.ents[r.start : r.start+r.len]
	for i := range ents {
		if ents[i].hash == h && e.eq(ents[i].k, key) {
			return r.start + uint32(i)
		}
	}
	return NONE
}
func (e *Engine) isEmpty(v V) bool { return v.t == tList && e.lists[v.aux].len == 0 }
func (e *Engine) blank(v V) bool {
	switch v.t {
	case tNull:
		return true
	case tStr:
		return v.aux == 0 && v.flag == 0
	case tList:
		l := e.lists[v.aux]
		for _, x := range e.vals[l.start : l.start+l.len] {
			if !e.blank(x) {
				return false
			}
		}
		return true
	}
	return false
}
func (e *Engine) putVal(out []byte, v V, plain bool) []byte {
	switch v.t {
	case tStr:
		if v.flag != 0 && !plain {
			out = append(out, '"')
			out = append(out, e.str(v.aux)...)
			return append(out, '"')
		}
		return append(out, e.str(v.aux)...)
	case tNum:
		out = putNum(out, v.f())
		if v.aux != 0 {
			out = append(out, e.str(v.aux)...)
		}
	case tBool:
		if v.bits != 0 {
			return append(out, "true"...)
		}
		return append(out, "false"...)
	case tList:
		l := e.lists[v.aux]
		first := true
		for _, x := range e.vals[l.start : l.start+l.len] {
			if e.blank(x) {
				continue
			}
			if !first {
				if l.sep == COMMA {
					out = append(out, ',')
				}
				out = append(out, ' ')
			}
			first = false
			out = e.putVal(out, x, plain)
		}
	case tMap:
		fail("a map isn't a valid CSS value")
	}
	return out
}

// ---- expressions ----
func (e *Engine) eval(id uint32) V {
	x := &e.exprs[id] // The parser is done, so this array no longer moves.
	switch x.k {
	case eLit:
		return e.consts[x.a]
	case eLocal:
		return e.stack[e.base+x.a]
	case eGlobal:
		v := e.globals[x.a]
		if v.t == tUndef {
			fail("undefined variable")
		}
		return v
	case eAnd:
		a := e.eval(x.a)
		if a.truthy() {
			return e.eval(x.b)
		}
		return a
	case eOr:
		a := e.eval(x.a)
		if a.truthy() {
			return a
		}
		return e.eval(x.b)
	case eNot:
		return boolean(!e.eval(x.a).truthy())
	case eNeg:
		a := e.eval(x.a)
		if a.t != tNum {
			fail("minus")
		}
		return num(-a.f(), a.aux)
	case eBin:
		a := e.eval(x.a)
		b := e.eval(x.b)
		return e.bin(x.f, a, b)
	case eIf:
		if e.eval(x.a).truthy() {
			return e.eval(x.b)
		}
		return e.eval(x.c)
	case eCall:
		return e.call(x.a, x.b, x.c)
	case eBuiltin:
		n := e.extra[x.a]
		args := [4]V{null, null, null, null}
		for i, id := range e.extra[x.a+1 : x.a+1+n] {
			args[i&3] = e.eval(id)
		}
		return e.builtin(x.f, &args, int(n))
	case eList:
		mark := len(e.openVals)
		for _, id := range e.extra[x.a+1 : x.a+1+e.extra[x.a]] {
			v := e.eval(id)
			e.openVals = append(e.openVals, v)
		}
		return e.newList(mark, x.f)
	case eMap:
		mark := len(e.openVals)
		n := e.extra[x.a]
		for _, id := range e.extra[x.a+1 : x.a+1+n] {
			v := e.eval(id)
			e.openVals = append(e.openVals, v)
		}
		start := uint32(len(e.ents))
		for i := mark; i+1 < len(e.openVals); i += 2 {
			k := e.openVals[i]
			e.ents = append(e.ents, Ent{e.hash(k), k, e.openVals[i+1]})
		}
		e.openVals = e.openVals[:mark]
		e.maps = append(e.maps, Map{start, n / 2})
		return mapv(uint32(len(e.maps) - 1))
	}
	from := len(e.scratch)
	e.interpToScratch(id)
	return str(e.internScratch(from), x.f != 0)
}
func (e *Engine) interpToScratch(id uint32) {
	x := &e.exprs[id]
	if x.k != eInterp {
		v := e.eval(id)
		e.scratch = e.putVal(e.scratch, v, true)
		return
	}
	for _, id := range e.extra[x.a+1 : x.a+1+e.extra[x.a]] {
		v := e.eval(id)
		e.scratch = e.putVal(e.scratch, v, true)
	}
}
func (e *Engine) bin(op uint8, a, b V) V {
	if op == EQ {
		return boolean(e.eq(a, b))
	}
	if op == NE {
		return boolean(!e.eq(a, b))
	}
	if a.t == tNum && b.t == tNum {
		x, y := a.f(), b.f()
		unit := a.aux | b.aux
		if op == MUL {
			if a.aux != 0 && b.aux != 0 {
				fail("units")
			}
			return num(x*y, unit)
		}
		if a.aux != b.aux && a.aux != 0 && b.aux != 0 {
			fail("units")
		}
		switch op {
		case ADD:
			return num(x+y, unit)
		case SUB:
			return num(x-y, unit)
		case LT:
			return boolean(x < y && !feq(x, y))
		case LE:
			return boolean(x < y || feq(x, y))
		case GT:
			return boolean(x > y && !feq(x, y))
		}
		return boolean(x > y || feq(x, y))
	}
	if op != ADD {
		fail("operands")
	}
	quoted := b.t == tStr && b.flag != 0
	if a.t == tStr {
		quoted = a.flag != 0
	}
	from := len(e.scratch)
	e.scratch = e.putVal(e.scratch, a, true)
	e.scratch = e.putVal(e.scratch, b, true)
	return str(e.internScratch(from), quoted)
}
func (e *Engine) bind(d *Decl, args uint32) uint32 {
	base := e.sp
	n := e.extra[args]
	e.sp += d.nslots
	if int(e.sp)+64 > len(e.stack) {
		fail("too deep")
	}
	if n > d.nparams {
		fail("too many arguments")
	}
	for i, id := range e.extra[args+1 : args+1+n] {
		v := e.eval(id)
		e.stack[base+uint32(i)] = v
	}
	return base
}
func (e *Engine) defaults(d *Decl, args uint32) {
	for i := e.extra[args]; i < d.nparams; i++ {
		x := e.extra[d.params+i]
		if x == NONE {
			fail("missing argument")
		}
		v := e.eval(x)
		e.stack[e.base+i] = v
	}
}
func (e *Engine) call(f, args, name uint32) V {
	if e.funcs[f] == NONE {
		return e.plainCall(name, args)
	}
	d := &e.decls[e.funcs[f]]
	base := e.bind(d, args)
	old := e.base
	e.base = base
	e.defaults(d, args)
	if !e.run(d.body) {
		fail("function without @return")
	}
	e.base, e.sp = old, base
	return e.ret
}
func (e *Engine) plainCall(name, args uint32) V {
	mark := len(e.openVals)
	for _, id := range e.extra[args+1 : args+1+e.extra[args]] {
		v := e.eval(id)
		e.openVals = append(e.openVals, v)
	}
	from := len(e.scratch)
	out := append(e.scratch, e.str(name)...)
	out = append(out, '(')
	for i, v := range e.openVals[mark:] {
		if i > 0 {
			out = append(out, ", "...)
		}
		out = e.putVal(out, v, false)
	}
	e.scratch = append(out, ')')
	e.openVals = e.openVals[:mark]
	return str(e.internScratch(from), false)
}

var need = [14]uint8{0, 2, 2, 1, 1, 2, 1, 2, 1, 2, 2, 2, 2, 1}

func (e *Engine) builtin(f uint8, a *[4]V, n int) V {
	if n < int(need[f]) {
		fail("missing argument")
	}
	switch f {
	case 1:
		i := e.find(a[0], a[1], e.hash(a[1]))
		if i == NONE {
			return null
		}
		return e.ents[i].v
	case 2:
		return boolean(e.find(a[0], a[1], e.hash(a[1])) != NONE)
	case 3, 4:
		if a[0].t != tMap {
			fail("not a map")
		}
		m := e.maps[a[0].aux]
		mark := len(e.openVals)
		ents := e.ents[m.start : m.start+m.len]
		for i := range ents {
			if f == 3 {
				e.openVals = append(e.openVals, ents[i].k)
			} else {
				e.openVals = append(e.openVals, ents[i].v)
			}
		}
		return e.newList(mark, COMMA)
	case 5:
		return e.merge(a[0], a[1])
	case 6:
		id := uint32(S_NULL)
		switch a[0].t {
		case tNum:
			id = S_NUMBER
		case tStr:
			id = S_STRING
		case tList:
			id = S_LIST
		case tMap:
			id = S_MAP
		case tBool:
			id = S_BOOL
		}
		return str(id, false)
	case 7:
		l := float64(e.len(a[0]))
		if a[1].t != tNum {
			fail("nth")
		}
		i := a[1].f()
		if i < 0 {
			i += l
		} else {
			i--
		}
		if math.Trunc(i) != i || i < 0 || i >= l {
			fail("nth")
		}
		return e.item(a[0], uint32(i))
	case 8:
		return num(float64(e.len(a[0])), 0)
	case 9:
		for i := range e.len(a[0]) {
			if e.eq(e.item(a[0], i), a[1]) {
				return num(float64(i+1), 0)
			}
		}
		return null
	case 10:
		l := NONE
		for _, x := range a[:n] {
			l = min(l, e.len(x))
		}
		outer := len(e.openVals)
		for i := range l {
			mark := len(e.openVals)
			for _, x := range a[:n] {
				v := e.item(x, i)
				e.openVals = append(e.openVals, v)
			}
			v := e.newList(mark, SPACE)
			e.openVals = append(e.openVals, v)
		}
		return e.newList(outer, COMMA)
	case 11:
		mark := len(e.openVals)
		for i := range e.len(a[0]) {
			v := e.item(a[0], i)
			e.openVals = append(e.openVals, v)
		}
		e.openVals = append(e.openVals, a[1])
		sep := UNDECIDED
		if a[0].t == tList {
			sep = e.lists[a[0].aux].sep
		} else if a[0].t == tMap {
			sep = COMMA
		}
		if sep == UNDECIDED {
			sep = SPACE
		}
		return e.newList(mark, sep)
	case 12:
		if a[0].t != tStr || a[1].t != tNum || n > 2 && a[2].t != tNum {
			fail("str-slice")
		}
		s := e.str(a[0].aux)
		l := float64(len(s))
		from, to := a[1].f(), -1.0
		if n > 2 {
			to = a[2].f()
		}
		if from > 0 {
			from--
		} else if from < 0 {
			from = max(l+from, 0)
		}
		if to < 0 {
			to += l + 1
		} else {
			to = min(to, l)
		}
		if from >= to {
			return V{t: tStr, flag: a[0].flag}
		}
		return V{t: tStr, flag: a[0].flag, aux: e.intern(s[int(from):int(to)])}
	}
	if a[0].t == tStr {
		return str(a[0].aux, false)
	}
	return a[0]
}
func (e *Engine) merge(a, b V) V {
	if a.t != tMap {
		if !e.isEmpty(a) {
			fail("not a map")
		}
		return b
	}
	if b.t != tMap {
		if !e.isEmpty(b) {
			fail("not a map")
		}
		return a
	}
	x, y := e.maps[a.aux], e.maps[b.aux]
	start := uint32(len(e.ents))
	e.ents = append(e.ents, e.ents[x.start:x.start+x.len]...)
next:
	for i := range y.len {
		z := e.ents[y.start+i]
		old := e.ents[start : start+x.len]
		for j := range old {
			if old[j].hash == z.hash && e.eq(old[j].k, z.k) {
				old[j].v = z.v
				continue next
			}
		}
		e.ents = append(e.ents, z)
	}
	e.maps = append(e.maps, Map{start, uint32(len(e.ents)) - start})
	return mapv(uint32(len(e.maps) - 1))
}

// ---- statements ----
func (e *Engine) run(body uint32) bool {
	for _, id := range e.extra[body+1 : body+1+e.extra[body]] {
		if e.exec(id) {
			return true
		}
	}
	return false
}
func (e *Engine) exec(id uint32) bool {
	x := &e.stmts[id]
	switch x.k {
	case sSetLocal:
		v := e.eval(x.b)
		e.stack[e.base+x.a] = v
	case sSetGlobal:
		v := e.eval(x.b)
		e.globals[x.a] = v
	case sReturn:
		e.ret = e.eval(x.a)
		return true
	case sIf:
		if e.eval(x.a).truthy() {
			return e.run(x.b)
		}
		if x.c != NONE {
			return e.run(x.c)
		}
	case sEach:
		return e.each(x)
	case sFor:
		a := e.eval(x.b)
		b := e.eval(x.c)
		if a.t != tNum || b.t != tNum || math.Trunc(a.f()) != a.f() || math.Trunc(b.f()) != b.f() {
			fail("@for")
		}
		i, stop, step := int64(a.f()), int64(b.f()), int64(1)
		if i > stop {
			step = -1
		}
		if x.f != 0 {
			stop += step
		}
		for ; i != stop; i += step {
			e.stack[e.base+x.a] = num(float64(i), a.aux)
			if e.run(x.d) {
				return true
			}
		}
	case sInclude:
		if e.mixins[x.a] == NONE {
			fail("undefined mixin")
		}
		d := &e.decls[e.mixins[x.a]]
		base := e.bind(d, x.b)
		oldBase, oldContent, n := e.base, e.content, len(e.contents)
		if x.c != NONE {
			e.contents = append(e.contents, Content{x.c, oldBase, oldContent})
			e.content = uint32(n)
		} else {
			e.content = NONE
		}
		e.base = base
		e.defaults(d, x.b)
		e.run(d.body)
		e.contents = e.contents[:n]
		e.content, e.base, e.sp = oldContent, oldBase, base
	case sContent:
		if e.content != NONE {
			c := e.contents[e.content]
			base, content := e.base, e.content
			e.base, e.content = c.base, c.prev
			e.run(c.body)
			e.base, e.content = base, content
		}
	case sRule:
		e.rule(x.a, x.b)
	case sDecl:
		from := len(e.scratch)
		e.interpToScratch(x.a)
		v := e.eval(x.b)
		if e.blank(v) {
			e.scratch = e.scratch[:from]
			return false
		}
		e.startDecl(from)
		e.out = append(e.putVal(e.out, v, false), ";\n"...)
	case sCustom:
		from := len(e.scratch)
		e.interpToScratch(x.a)
		e.startDecl(from)
		e.interpToScratch(x.b)
		e.out = append(append(e.out, e.scratch[from:]...), ";\n"...)
		e.scratch = e.scratch[:from]
	case sMedia:
		e.media(x.a, x.b)
	case sComment:
		if e.selLen > 0 {
			fail("comment in a rule")
		}
		e.node()
		if e.inMedia {
			e.out = append(e.out, "  "...)
		}
		e.out = append(append(e.out, e.str(x.a)...), '\n')
	case sFunc:
		e.funcs[x.a] = x.b
	case sMixin:
		e.mixins[x.a] = x.b
	case sError:
		fail("@error")
	}
	return false
}
func (e *Engine) each(x *Stmt) bool {
	l := e.eval(x.b)
	vars := e.extra[x.a+1 : x.a+1+e.extra[x.a]]
	for i := range e.len(l) {
		if len(vars) == 1 {
			v := e.item(l, i)
			e.stack[e.base+vars[0]] = v
		} else if l.t == tMap && len(vars) == 2 {
			p := &e.ents[e.maps[l.aux].start+i]
			e.stack[e.base+vars[0]] = p.k
			e.stack[e.base+vars[1]] = p.v
		} else {
			row := e.item(l, i)
			n := e.len(row)
			for j, slot := range vars {
				v := null
				if uint32(j) < n {
					v = e.item(row, uint32(j))
				}
				e.stack[e.base+slot] = v
			}
		}
		if e.run(x.c) {
			return true
		}
	}
	return false
}
func (e *Engine) node() {
	if e.count > 0 && e.groupEnd {
		e.out = append(e.out, '\n')
	}
	e.count++
	e.groupEnd = false
}
func (e *Engine) startDecl(from int) {
	if e.selLen == 0 {
		fail("declaration outside a rule")
	}
	if !e.ruleOpen {
		e.node()
		out := e.out
		if e.inMedia {
			out = append(out, "  "...)
		}
		for i, s := range e.sels[e.selStart : e.selStart+e.selLen] {
			if i > 0 {
				out = append(out, ", "...)
			}
			out = append(out, e.str(s)...)
		}
		e.out = append(out, " {\n"...)
		e.ruleOpen = true
	}
	out := append(e.out, "  "...)
	if e.inMedia {
		out = append(out, "  "...)
	}
	out = append(out, e.scratch[from:]...)
	e.out = append(out, ": "...)
	e.scratch = e.scratch[:from]
}
func (e *Engine) closeRule() {
	if e.ruleOpen {
		if e.inMedia {
			e.out = append(e.out, "  "...)
		}
		e.out = append(e.out, "}\n"...)
		e.ruleOpen = false
	}
}
func (e *Engine) rule(sel, body uint32) {
	e.closeRule()
	from := len(e.scratch)
	e.interpToScratch(sel)
	oldStart, oldLen, start := e.selStart, e.selLen, uint32(len(e.sels))
	if oldLen == 0 && !slices.Contains(e.scratch[from:], ',') {
		id := e.internScratch(from)
		e.sels = append(e.sels, id)
	} else {
		stop := len(e.scratch)
		for i := from; i < stop; {
			to := i
			for to < stop && e.scratch[to] != ',' {
				to++
			}
			p, q := i, to
			for p < q && isWs(e.scratch[p]) {
				p++
			}
			for q > p && isWs(e.scratch[q-1]) {
				q--
			}
			for k := range max(oldLen, 1) {
				mark := len(e.scratch)
				if oldLen > 0 {
					parent := e.str(e.sels[oldStart+k])
					hasParent := false
					out := e.scratch
					for _, c := range out[p:q] {
						if c == '&' {
							hasParent = true
							out = append(out, parent...)
						} else {
							out = append(out, c)
						}
					}
					if !hasParent {
						out = append(append(out[:mark], parent...), ' ')
						out = append(out, out[p:q]...)
					}
					e.scratch = out
				} else {
					e.scratch = append(e.scratch, e.scratch[p:q]...)
				}
				id := e.internScratch(mark)
				e.sels = append(e.sels, id)
			}
			i = to + 1
		}
		e.scratch = e.scratch[:from]
	}
	e.selStart, e.selLen = start, uint32(len(e.sels))-start
	e.run(body)
	e.closeRule()
	e.sels = e.sels[:start]
	e.selStart, e.selLen = oldStart, oldLen
	if oldLen == 0 && !e.inMedia && e.count > 0 {
		e.groupEnd = true
	}
}
func (e *Engine) media(query, body uint32) {
	if e.inMedia || e.selLen > 0 {
		fail("nested @media")
	}
	from := len(e.scratch)
	e.interpToScratch(query)
	start, count, groupEnd := len(e.out), e.count, e.groupEnd
	e.node()
	out := append(e.out, "@media "...)
	out = append(out, e.scratch[from:]...)
	e.out = append(out, " {\n"...)
	e.scratch = e.scratch[:from]
	e.count, e.groupEnd, e.inMedia = 0, false, true
	e.run(body)
	e.inMedia = false
	if e.count == 0 {
		e.out, e.count, e.groupEnd = e.out[:start], count, groupEnd
	} else {
		e.out = append(e.out, "}\n"...)
		e.count, e.groupEnd = count+1, false
	}
}
func (e *Engine) compile(src []byte) {
	e.src = append(append(e.src, src...), 0, 0)
	e.intern(nil)
	for _, n := range names {
		e.intern([]byte(n))
	}
	body := e.pBody(0)
	e.sp = e.maxSlot
	e.run(body)
}

func main() {
	src, err := os.ReadFile(os.Args[1])
	if err != nil {
		panic(err)
	}
	e := newEngine()
	defer func() {
		if r := recover(); r != nil {
			m, ok := r.(failure)
			if !ok {
				panic(r)
			}
			fmt.Printf("Error: %s at %d\n", string(m), e.pos)
			os.Exit(1)
		}
	}()
	if len(os.Args) < 3 {
		e.compile(src)
		os.Stdout.Write(e.out)
		return
	}
	defer profile()()
	n, _ := strconv.Atoi(os.Args[2])
	fresh := os.Args[3] == "fresh"
	times := make([]int64, 0, n)
	total := 0
	for range n {
		t := time.Now()
		if fresh {
			e = newEngine()
		} else {
			e.reset()
		}
		e.compile(src)
		times = append(times, time.Since(t).Nanoseconds())
		total += len(e.out)
	}
	half := times[n/2:]
	slices.Sort(half)
	fmt.Println(half[len(half)/2], half[0], total/n)
}
