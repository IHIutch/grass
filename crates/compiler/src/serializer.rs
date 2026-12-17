use std::{borrow::Cow, io::Write, sync::Arc};

use codemap::{CodeMap, File, Span};
use rustc_hash::FxHashMap;

use crate::{
    ast::{CssStmt, MediaQuery, SassMixin, Style, SupportsRule},
    color::{Color, ColorFormat, ColorSpace, NAMED_COLORS},
    common::{BinaryOp, Brackets, ListSeparator, QuoteKind},
    error::SassResult,
    selector::{
        Combinator, ComplexSelector, ComplexSelectorComponent, CompoundSelector, Namespace, Pseudo,
        SelectorList, SimpleSelector,
    },
    unit::Unit,
    utils::hex_char_for,
    value::{
        fuzzy_equals, ArgList, CalculationArg, CalculationName, SassCalculation, SassFunction,
        SassMap, SassNumber, Value,
    },
    Options,
};

/// Smallest buffer [`Serializer::output_capacity`] reserves.
const MIN_OUTPUT_CAPACITY: usize = 4 * 1024;

/// Counts `stmts` and the statements nested in their bodies, except comments
/// that [`comment_is_emitted`] rejects.
///
/// Other dropped statements still count: invisible or bogus rules, blank
/// declarations, and containers left empty. Checking selectors and values
/// here cost 0.1–0.2% of instructions on the corpus. [`Serializer::finish`]
/// releases the buffer when the output is under a quarter of it.
fn count_stmts(stmts: &[CssStmt], compressed: bool) -> usize {
    stmts
        .iter()
        .map(|stmt| match stmt {
            CssStmt::RuleSet { body, .. } => 1 + count_stmts(body, compressed),
            CssStmt::Media(rule, _) => 1 + count_stmts(&rule.body, compressed),
            CssStmt::UnknownAtRule(rule, _) => 1 + count_stmts(&rule.body, compressed),
            CssStmt::Supports(rule, _) => 1 + count_stmts(&rule.body, compressed),
            CssStmt::KeyframesRuleSet(rule) => 1 + count_stmts(&rule.body, compressed),
            CssStmt::Comment(comment, _) => usize::from(comment_is_emitted(comment, compressed)),
            CssStmt::Style(_) | CssStmt::Import(..) => 1,
        })
        .sum()
}

/// Whether the serializer writes `comment`. Compressed output keeps only
/// `/*!` comments, and no output keeps source-map URL comments, per the CSS
/// spec. Comment writers and [`count_stmts`] share this filter.
fn comment_is_emitted(comment: &str, compressed: bool) -> bool {
    if compressed && !comment.starts_with("/*!") {
        return false;
    }
    let trimmed = comment.trim_start_matches("/*").trim_start();
    !(trimmed.starts_with("# sourceMappingURL=") || trimmed.starts_with("# sourceURL="))
}

pub(crate) fn serialize_selector_list(
    list: &SelectorList,
    options: &Options,
    span: Span,
) -> String {
    let mut serializer = Serializer::new_expr(options, false, span);

    serializer.write_selector_list(list);

    serializer.into_string()
}

pub(crate) fn serialize_calculation_arg(
    arg: &CalculationArg,
    options: &Options,
    span: Span,
) -> SassResult<String> {
    let mut serializer = Serializer::new_expr(options, false, span);

    serializer.write_calculation_arg(arg)?;

    Ok(serializer.into_string())
}

pub(crate) fn serialize_number(
    number: &SassNumber,
    options: &Options,
    span: Span,
) -> SassResult<String> {
    let mut serializer = Serializer::new_expr(options, false, span);

    serializer.visit_number(number)?;

    Ok(serializer.into_string())
}

/// Expanded Sass text assembled during evaluation. Keep bytes in one buffer
/// and validate UTF-8 once, after the last literal or value has been appended.
#[derive(Default)]
pub(crate) struct SassText(Vec<u8>);

impl SassText {
    pub(crate) fn push_str(&mut self, text: &str) {
        self.0.extend_from_slice(text.as_bytes());
    }

    pub(crate) fn push_value(&mut self, value: &Value, span: Span) -> SassResult<()> {
        self.append(value, span, false)
    }

    pub(crate) fn push_unquoted(&mut self, value: &Value, span: Span) -> SassResult<()> {
        self.append(value, span, true)
    }

    fn append(&mut self, value: &Value, span: Span, unquote: bool) -> SassResult<()> {
        let options = Options::default();
        let mut serializer = Serializer::new_expr(&options, false, span);
        serializer.buffer = std::mem::take(&mut self.0);
        if unquote {
            serializer.visit_unquoted_value(value, span)?;
        } else {
            serializer.visit_value(value, span)?;
        }
        self.0 = serializer.buffer;
        Ok(())
    }

    pub(crate) fn finish(self) -> String {
        String::from_utf8(self.0).expect("serializer must produce valid UTF-8")
    }
}

pub(crate) fn serialize_value(val: &Value, options: &Options, span: Span) -> SassResult<String> {
    let mut serializer = Serializer::new_expr(options, false, span);

    serializer.visit_value(val, span)?;

    Ok(serializer.into_string())
}

pub(crate) fn inspect_value(val: &Value, options: &Options, span: Span) -> SassResult<String> {
    let mut serializer = Serializer::new_expr(options, true, span);

    serializer.visit_value(val, span)?;

    Ok(serializer.into_string())
}

/// A CSS if() branch uses the Sass representation of a single expression.
/// Group unbracketed lists just as within a space-separated list.
pub(crate) fn inspect_if_branch(val: &Value, span: Span) -> SassResult<String> {
    let options = Options::default();
    let mut serializer = Serializer::new_expr(&options, true, span);
    serializer.visit_list_element(val, ListSeparator::Space, span)?;
    Ok(serializer.into_string())
}

pub(crate) fn inspect_float(number: f64, options: &Options, span: Span) -> String {
    let mut serializer = Serializer::new_expr(options, true, span);

    serializer.write_float(number);

    serializer.into_string()
}

pub(crate) fn inspect_map(map: &SassMap, options: &Options, span: Span) -> SassResult<String> {
    let mut serializer = Serializer::new_expr(options, true, span);

    serializer.visit_map(map, span)?;

    Ok(serializer.into_string())
}

pub(crate) fn inspect_function_ref(
    func: &SassFunction,
    options: &Options,
    span: Span,
) -> SassResult<String> {
    let mut serializer = Serializer::new_expr(options, true, span);

    serializer.visit_function_ref(func, span)?;

    Ok(serializer.into_string())
}

pub(crate) fn inspect_mixin_ref(
    mixin: &SassMixin,
    options: &Options,
    span: Span,
) -> SassResult<String> {
    let mut serializer = Serializer::new_expr(options, true, span);

    serializer.visit_mixin_ref(mixin, span)?;

    Ok(serializer.into_string())
}

pub(crate) fn inspect_number(
    number: &SassNumber,
    options: &Options,
    span: Span,
) -> SassResult<String> {
    let mut serializer = Serializer::new_expr(options, true, span);

    serializer.visit_number(number)?;

    Ok(serializer.into_string())
}

pub(crate) struct Serializer<'a> {
    indentation: usize,
    options: &'a Options<'a>,
    inspect: bool,
    indent_width: usize,
    // todo: use this field
    _quote: bool,
    buffer: Vec<u8>,
    map: Option<&'a CodeMap>,
    _span: Span,
    in_calculation: bool,
    in_custom_property: bool,
    /// Plan 013 design-spike prototype: gathers (generated position -> source
    /// position) mappings for style declarations and selectors when
    /// `options.source_map` is set. `None` whenever the option is off, and
    /// ALWAYS `None` for expression serializers (`new_expr` — there is no
    /// `CodeMap` and expression serialization never maps). A single
    /// `Option<Box<_>>` keeps the off-path (and the very-high-frequency
    /// `new_expr` path, once per `#{...}` interpolation) down to one
    /// pointer-sized field instead of five always-initialized fields
    /// (round-1 review finding: the five-field version cost 2-4.5% even
    /// with the option off, from extra struct-init/move cost in `new_expr`).
    mapping_state: Option<Box<MappingState>>,
}

/// Plan 013 design-spike prototype: see `Serializer::mapping_state`.
#[derive(Default)]
struct MappingState {
    mappings: Vec<crate::source_map::RawMapping>,
    /// Deduplicated, first-appearance-ordered source file names; indexed by
    /// `RawMapping::src_file_idx`.
    sources: Vec<String>,
    /// Source file handle for each entry in `sources`, same indexing. Kept
    /// as a cheap `Arc` clone (not `loc.file.source().to_owned()`) so a
    /// maps-on-but-not-embedded compile — the common case — never deep-
    /// copies file text; `SourceMapData::to_json`'s `embed_sources` flag
    /// materializes the text lazily, only when it's actually emitted.
    sources_content: Vec<Arc<File>>,
    /// Byte offset into `buffer` already scanned for generated line/column
    /// tracking; `record_mapping` only rescans `buffer[scan_pos..]`.
    scan_pos: usize,
    dst_line: usize,
    dst_col: usize,
    /// Lazily-built UTF-16 column index per distinct source file touched by
    /// this compile, keyed by file identity (a raw `File` pointer — never
    /// dereferenced as one, only compared/hashed — since two codemap files
    /// can share a name; see `crate::source_map::Utf16ColumnIndex`). Built
    /// once per file on first use, then reused for every later mapped
    /// position in it, including a file revisited after other files were
    /// mapped in between (Plan 154).
    utf16_indices: FxHashMap<*const File, crate::source_map::Utf16ColumnIndex>,
}

/// Transcription of dart-sass's `_writeRounded` (`lib/src/visitor/serialize.dart:1237-1314`).
///
/// `short` is ryu's shortest-round-trip decimal string for a non-negative
/// number, with `dot_pos` its decimal point index and more than 10 digits
/// after it. Rather than rounding the double's exact binary expansion (as
/// `format!("{:.10}", num)` does), dart rounds half-up on the *string's*
/// 11th fractional digit, with carry propagation that can ripple all the
/// way into the integer part (dart's own example: "9.99999999995" -> "10").
/// These two approaches diverge whenever the shortest-round-trip string's
/// 11th digit disagrees with the true value's 11th digit — an inherent
/// property of "shortest disambiguating decimal" vs. "true expansion", not
/// a bug in either rounding algorithm.
fn round_shortest_string_to_precision(short: &str, dot_pos: usize) -> String {
    let int_part = &short[..dot_pos];
    let frac_part = &short.as_bytes()[dot_pos + 1..];

    // digits[0] is a dedicated extra slot to absorb a carry that ripples
    // all the way through the integer part (e.g. "9.99..." -> "10...").
    let mut digits = Vec::with_capacity(1 + int_part.len() + 10);
    digits.push(0u8);
    digits.extend(int_part.bytes().map(|b| b - b'0'));
    let first_fractional_digit = digits.len();
    digits.extend(frac_part[..10].iter().map(|b| b - b'0'));

    let mut digits_index = digits.len();
    if frac_part[10] >= b'5' {
        loop {
            digits[digits_index - 1] += 1;
            if digits[digits_index - 1] != 10 {
                break;
            }
            // `digits[0]` starts at 0, so incrementing it can never
            // overflow to 10 — this loop always terminates with
            // `digits_index >= 1`.
            digits_index -= 1;
        }
    }

    // Positions the carry rippled past hold a stale, invalid "10" — they
    // fall before `digits_index` and are skipped below, except any that
    // lie before the decimal point, which must be zeroed so they print
    // correctly (e.g. the "0" in "10").
    while digits_index < first_fractional_digit {
        digits[digits_index] = 0;
        digits_index += 1;
    }
    // Trim trailing zero fractional digits produced by rounding.
    while digits_index > first_fractional_digit && digits[digits_index - 1] == 0 {
        digits_index -= 1;
    }

    let start_index = usize::from(digits[0] == 0);
    let mut out = String::with_capacity(digits.len());
    for &d in &digits[start_index..first_fractional_digit] {
        out.push((b'0' + d) as char);
    }
    if digits_index > first_fractional_digit {
        out.push('.');
        for &d in &digits[first_fractional_digit..digits_index] {
            out.push((b'0' + d) as char);
        }
    }
    out
}

impl<'a> Serializer<'a> {
    pub fn new(options: &'a Options<'a>, map: &'a CodeMap, inspect: bool, span: Span) -> Self {
        Self {
            inspect,
            _quote: true,
            indentation: 0,
            indent_width: 2,
            options,
            buffer: Vec::new(),
            map: Some(map),
            _span: span,
            in_calculation: false,
            in_custom_property: false,
            mapping_state: if options.source_map {
                Some(Box::new(MappingState::default()))
            } else {
                None
            },
        }
    }

    /// Create a serializer for expression formatting (no CodeMap needed).
    /// Used by utility functions that serialize individual values/selectors.
    fn new_expr(options: &'a Options<'a>, inspect: bool, span: Span) -> Self {
        Self {
            inspect,
            _quote: true,
            indentation: 0,
            indent_width: 2,
            options,
            buffer: Vec::new(),
            map: None,
            _span: span,
            in_calculation: false,
            in_custom_property: false,
            // Always None: expression serialization has no CodeMap and never
            // produces mappings, regardless of `options.source_map`.
            mapping_state: None,
        }
    }

    /// Estimates the output size of `stmts` for the stylesheet's buffer.
    ///
    /// Output size is estimated from the number of statements, including
    /// statements nested in rule and at-rule bodies, as counted by
    /// [`count_stmts`]. Across the 14 corpus projects, expanded output ranged
    /// from 22.5 to 50.4 bytes per statement and compressed output from 16.5
    /// to 45.6. The per-statement factors sit just above the largest of those
    /// ratios (Bulma). Every corpus stylesheet then fits without regrowing and
    /// keeps at most 2.9 times its length in capacity. A stylesheet with a
    /// higher ratio, such as one with long selectors, regrows the buffer as
    /// before. One whose statements are mostly dropped, such as unextended
    /// placeholder rules, has its spare capacity released by [`Self::finish`].
    ///
    /// The lower bound stops a small stylesheet from regrowing several times.
    /// The upper bound limits how much a stylesheet of many short statements
    /// can reserve beyond what it emits; past it, the buffer grows on demand.
    pub fn output_capacity(stmts: &[CssStmt], compressed: bool) -> usize {
        const MAX: usize = 4 * 1024 * 1024;
        let bytes_per_stmt = if compressed { 48 } else { 52 };
        count_stmts(stmts, compressed)
            .saturating_mul(bytes_per_stmt)
            .clamp(MIN_OUTPUT_CAPACITY, MAX)
    }

    pub fn with_capacity(
        options: &'a Options<'a>,
        map: &'a CodeMap,
        inspect: bool,
        span: Span,
        capacity: usize,
    ) -> Self {
        Self {
            buffer: Vec::with_capacity(capacity),
            ..Self::new(options, map, inspect, span)
        }
    }

    fn omit_spaces_around_complex_component(&self, component: &ComplexSelectorComponent) -> bool {
        self.options.is_compressed()
            && matches!(component, ComplexSelectorComponent::Combinator(..))
    }

    fn write_pseudo_selector(&mut self, pseudo: &Pseudo) {
        if let Some(sel) = &pseudo.selector {
            if pseudo.name == "not" && sel.is_invisible() {
                return;
            }
        }

        self.buffer.push(b':');

        if !pseudo.is_syntactic_class {
            self.buffer.push(b':');
        }

        self.buffer.extend_from_slice(pseudo.name.as_bytes());

        if pseudo.argument.is_none() && pseudo.selector.is_none() {
            return;
        }

        self.buffer.push(b'(');
        if let Some(arg) = &pseudo.argument {
            self.buffer.extend_from_slice(arg.as_bytes());
            if pseudo.selector.is_some() {
                self.buffer.push(b' ');
            }
        }

        if let Some(sel) = &pseudo.selector {
            self.write_selector_list(sel);
        }

        self.buffer.push(b')');
    }

    fn write_namespace(&mut self, namespace: &Namespace) {
        match namespace {
            Namespace::Empty => self.buffer.push(b'|'),
            Namespace::Asterisk => self.buffer.extend_from_slice(b"*|"),
            Namespace::Other(namespace) => {
                self.buffer.extend_from_slice(namespace.as_bytes());
                self.buffer.push(b'|');
            }
            Namespace::None => {}
        }
    }

    fn write_simple_selector(&mut self, simple: &SimpleSelector) {
        match simple {
            SimpleSelector::Id(name) => {
                self.buffer.push(b'#');
                self.buffer.extend_from_slice(name.as_bytes());
            }
            SimpleSelector::Class(name) => {
                self.buffer.push(b'.');
                self.buffer.extend_from_slice(name.as_bytes());
            }
            SimpleSelector::Placeholder(name) => {
                self.buffer.push(b'%');
                self.buffer.extend_from_slice(name.as_bytes());
            }
            SimpleSelector::Universal(namespace) => {
                self.write_namespace(namespace);
                self.buffer.push(b'*');
            }
            SimpleSelector::Pseudo(pseudo) => self.write_pseudo_selector(pseudo),
            SimpleSelector::Type(name) => {
                self.write_namespace(&name.namespace);
                self.buffer.extend_from_slice(name.ident.as_bytes());
            }
            SimpleSelector::Attribute(attr) => write!(&mut self.buffer, "{attr}").unwrap(),
            SimpleSelector::Parent(suffix) => {
                self.buffer.push(b'&');
                if let Some(s) = suffix {
                    self.buffer.extend_from_slice(s.as_bytes());
                }
            }
        }
    }

    fn write_compound_selector(&mut self, compound: &CompoundSelector) {
        let mut did_write = false;
        for simple in &compound.components {
            if did_write {
                self.write_simple_selector(simple);
            } else {
                let len = self.buffer.len();
                self.write_simple_selector(simple);
                if self.buffer.len() != len {
                    did_write = true;
                }
            }
        }

        // If we emit an empty compound, it's because all of the components got
        // optimized out because they match all selectors, so we just emit the
        // universal selector.
        if !did_write {
            self.buffer.push(b'*');
        }
    }

    fn write_complex_selector_component(&mut self, component: &ComplexSelectorComponent) {
        match component {
            ComplexSelectorComponent::Combinator(Combinator::NextSibling) => self.buffer.push(b'+'),
            ComplexSelectorComponent::Combinator(Combinator::Child) => self.buffer.push(b'>'),
            ComplexSelectorComponent::Combinator(Combinator::FollowingSibling) => {
                self.buffer.push(b'~')
            }
            ComplexSelectorComponent::Compound(compound) => self.write_compound_selector(compound),
        }
    }

    fn write_complex_selector(&mut self, complex: &ComplexSelector) {
        let mut last_component = None;

        for component in &complex.components {
            if let Some(c) = last_component {
                if !self.omit_spaces_around_complex_component(c)
                    && !self.omit_spaces_around_complex_component(component)
                {
                    self.buffer.push(b' ');
                }
            }
            self.write_complex_selector_component(component);
            last_component = Some(component);
        }
    }

    fn write_selector_list(&mut self, list: &SelectorList) {
        self.write_selector_list_filtered(list, false);
    }

    /// Write a top-level selector list, filtering out bogus selectors
    fn write_top_level_selector_list(&mut self, list: &SelectorList) {
        self.write_selector_list_filtered(list, true);
    }

    fn write_selector_list_filtered(&mut self, list: &SelectorList, filter_bogus: bool) {
        let mut first = true;

        for complex in list
            .components
            .iter()
            .filter(|c| !c.is_invisible() && (!filter_bogus || !c.is_bogus(false)))
        {
            if first {
                first = false;
            } else {
                self.buffer.push(b',');
                if complex.line_break {
                    self.write_newline();
                    self.write_indentation();
                } else {
                    self.write_optional_space();
                }
            }
            self.write_complex_selector(complex);
        }
    }

    fn write_newline(&mut self) {
        if !self.options.is_compressed() {
            self.buffer.push(b'\n');
        }
    }

    fn write_comma_separator(&mut self) {
        self.buffer.push(b',');
        self.write_optional_space();
    }

    fn write_calculation_name(&mut self, name: CalculationName) {
        let s = match name {
            CalculationName::Calc => b"calc" as &[u8],
            CalculationName::Min => b"min",
            CalculationName::Max => b"max",
            CalculationName::Clamp => b"clamp",
            CalculationName::Abs => b"abs",
            CalculationName::Acos => b"acos",
            CalculationName::Asin => b"asin",
            CalculationName::Atan => b"atan",
            CalculationName::Atan2 => b"atan2",
            CalculationName::Cos => b"cos",
            CalculationName::Exp => b"exp",
            CalculationName::Hypot => b"hypot",
            CalculationName::Log => b"log",
            CalculationName::Mod => b"mod",
            CalculationName::Pow => b"pow",
            CalculationName::Rem => b"rem",
            CalculationName::Round => b"round",
            CalculationName::Sign => b"sign",
            CalculationName::Sin => b"sin",
            CalculationName::Sqrt => b"sqrt",
            CalculationName::Tan => b"tan",
            CalculationName::CalcSize => b"calc-size",
        };
        self.buffer.extend_from_slice(s);
    }

    fn visit_calculation(&mut self, calculation: &SassCalculation) -> SassResult<()> {
        self.write_calculation_name(calculation.name);
        self.buffer.push(b'(');

        let was_in_calculation = self.in_calculation;
        self.in_calculation = true;

        if let Some((last, slice)) = calculation.args.split_last() {
            for arg in slice {
                self.write_calculation_arg(arg)?;
                self.write_comma_separator();
            }

            self.write_calculation_arg(last)?;
        }

        self.in_calculation = was_in_calculation;
        self.buffer.push(b')');

        Ok(())
    }

    fn write_calculation_arg(&mut self, arg: &CalculationArg) -> SassResult<()> {
        match arg {
            CalculationArg::Number(num) => self.visit_number(num)?,
            CalculationArg::Calculation(calc) => {
                self.visit_calculation(calc)?;
            }
            CalculationArg::String(s) | CalculationArg::Interpolation(s) => {
                if s.starts_with('(') {
                    self.write_calculation_text(s, false);
                } else {
                    self.buffer.extend_from_slice(s.as_bytes());
                }
            }
            CalculationArg::Operation { lhs, op, rhs } => {
                let (paren_left, omit_left_parens) = match &**lhs {
                    CalculationArg::Operation { op: op2, .. } => {
                        (op2.precedence() < op.precedence(), false)
                    }
                    CalculationArg::String(_) | CalculationArg::Interpolation(_) => {
                        (false, Self::can_omit_calculation_lhs_parens(lhs, *op))
                    }
                    _ => (false, false),
                };

                if paren_left {
                    self.buffer.push(b'(');
                }

                if omit_left_parens {
                    if let CalculationArg::String(text) | CalculationArg::Interpolation(text) =
                        &**lhs
                    {
                        self.write_calculation_text(text, true);
                    } else {
                        unreachable!("omit_left_parens only applies to calculation text");
                    }
                } else {
                    self.write_calculation_arg(lhs)?;
                }

                if paren_left {
                    self.buffer.push(b')');
                }

                let operator_whitespace =
                    !self.options.is_compressed() || matches!(op, BinaryOp::Plus | BinaryOp::Minus);

                if operator_whitespace {
                    self.buffer.push(b' ');
                }

                self.buffer.extend_from_slice(op.as_bytes());

                if operator_whitespace {
                    self.buffer.push(b' ');
                }

                let (paren_right, omit_right_parens) = match &**rhs {
                    CalculationArg::Operation { op: op2, .. } => (
                        CalculationArg::parenthesize_calculation_rhs(*op, *op2),
                        false,
                    ),
                    // Degenerate numbers (NaN/infinity) with units serialize as
                    // multi-token expressions (e.g. "infinity * 1px"), which need
                    // parens to preserve precedence in division context
                    CalculationArg::Number(n)
                        if *op == BinaryOp::Div
                            && (n.num.0.is_infinite() || n.num.0.is_nan())
                            && n.unit != Unit::None =>
                    {
                        (true, false)
                    }
                    CalculationArg::String(_) | CalculationArg::Interpolation(_) => {
                        (false, Self::can_omit_calculation_rhs_parens(rhs, *op))
                    }
                    _ => (false, false),
                };

                if paren_right {
                    self.buffer.push(b'(');
                }

                if omit_right_parens {
                    if let CalculationArg::String(text) | CalculationArg::Interpolation(text) =
                        &**rhs
                    {
                        self.write_calculation_text(text, true);
                    } else {
                        unreachable!("omit_right_parens only applies to calculation text");
                    }
                } else {
                    self.write_calculation_arg(rhs)?;
                }

                if paren_right {
                    self.buffer.push(b')');
                }
            }
        }

        Ok(())
    }

    /// Write text embedded in a calculation using the whitespace normalization
    /// applied by Dart Sass when the text is represented as a calculation
    /// operation. Interpolated calc fragments can arrive here as strings rather
    /// than structured operations, including source newlines and indentation.
    fn write_calculation_text(&mut self, text: &str, omit_outer_parens: bool) {
        let normalized = Self::normalize_calculation_text(text);
        let text = if omit_outer_parens {
            Self::outer_calculation_parens(&normalized).unwrap_or(normalized.as_ref())
        } else {
            normalized.as_ref()
        };
        self.buffer.extend_from_slice(text.as_bytes());
    }

    fn normalize_calculation_text(text: &str) -> Cow<'_, str> {
        if !text.starts_with('(') {
            return Cow::Borrowed(text);
        }

        let needs_whitespace_normalization = text
            .bytes()
            .any(|character| matches!(character, b'\n' | b'\r' | b'\t'));
        let needs_parenthesis_normalization = text
            .strip_prefix('(')
            .and_then(|text| text.strip_suffix(')'))
            .is_some_and(|text| Self::calculation_text_precedence(text).is_some());
        if !needs_whitespace_normalization && !needs_parenthesis_normalization {
            return Cow::Borrowed(text);
        }

        let mut normalized = String::with_capacity(text.len());
        let mut pending_space = false;
        let mut pending_literal_space = false;
        let mut pending_newline = false;
        for character in text.chars() {
            if character.is_whitespace() {
                pending_space = true;
                pending_literal_space = character == ' ' && !pending_newline;
                pending_newline |= matches!(character, '\n' | '\r');
                continue;
            }

            if pending_space
                && !normalized.is_empty()
                && !normalized.ends_with('(')
                && (character != ')' || pending_literal_space)
            {
                normalized.push(' ');
            }
            normalized.push(character);
            pending_space = false;
            pending_literal_space = false;
            pending_newline = false;
        }
        Cow::Owned(Self::remove_redundant_calculation_parens(normalized))
    }

    fn remove_redundant_calculation_parens(mut text: String) -> String {
        loop {
            let mut stack = Vec::new();
            let mut pairs = Vec::new();
            for (index, character) in text.bytes().enumerate() {
                match character {
                    b'(' => stack.push(index),
                    b')' => {
                        if let Some(start) = stack.pop() {
                            pairs.push((start, index));
                        }
                    }
                    _ => {}
                }
            }

            let mut removed = false;
            for (start, end) in pairs {
                let before = text[..start]
                    .bytes()
                    .rev()
                    .find(|byte| !byte.is_ascii_whitespace());
                let after = text[end + 1..]
                    .bytes()
                    .find(|byte| !byte.is_ascii_whitespace());
                let inner_precedence = Self::calculation_text_precedence(&text[start + 1..end]);

                let omit = match (before, after, inner_precedence) {
                    (Some(operator @ (b'+' | b'-' | b'*' | b'/')), _, Some(inner)) => {
                        let outer = Self::calculation_operator_precedence(operator);
                        match operator {
                            b'/' | b'+' => false,
                            b'-' => inner > outer,
                            b'*' => inner >= outer,
                            _ => unreachable!(),
                        }
                    }
                    (
                        None | Some(b'('),
                        Some(operator @ (b'+' | b'-' | b'*' | b'/')),
                        Some(inner),
                    ) => inner >= Self::calculation_operator_precedence(operator),
                    _ => false,
                };

                if omit {
                    text.remove(end);
                    text.remove(start);
                    removed = true;
                    break;
                }
            }

            if !removed {
                return text;
            }
        }
    }

    fn calculation_operator_precedence(operator: u8) -> u8 {
        match operator {
            b'+' | b'-' => 5,
            b'*' | b'/' => 6,
            _ => unreachable!("not a calculation operator"),
        }
    }

    fn outer_calculation_parens(text: &str) -> Option<&str> {
        if !text.starts_with('(') || !text.ends_with(')') {
            return None;
        }

        let mut depth = 0;
        for (index, character) in text.bytes().enumerate() {
            match character {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 && index != text.len() - 1 {
                        return None;
                    }
                }
                _ => {}
            }
        }
        (depth == 0).then(|| &text[1..text.len() - 1])
    }

    fn calculation_text_precedence(text: &str) -> Option<u8> {
        let mut depth = 0;
        let mut precedence = None;
        for (index, character) in text.bytes().enumerate() {
            match character {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b'+' | b'-' if depth == 0 && index != 0 => precedence = Some(5),
                b'*' | b'/' if depth == 0 && precedence.is_none() => precedence = Some(6),
                _ => {}
            }
        }
        precedence
    }

    fn can_omit_calculation_lhs_parens(lhs: &CalculationArg, outer: BinaryOp) -> bool {
        let text = match lhs {
            CalculationArg::String(text) | CalculationArg::Interpolation(text) => text,
            _ => return false,
        };
        let Some(inner) = Self::outer_calculation_parens(text) else {
            return false;
        };
        if inner.contains("var(") {
            return false;
        }
        Self::calculation_text_precedence(inner)
            .is_some_and(|precedence| precedence >= outer.precedence())
    }

    fn can_omit_calculation_rhs_parens(rhs: &CalculationArg, outer: BinaryOp) -> bool {
        let text = match rhs {
            CalculationArg::String(text) | CalculationArg::Interpolation(text) => text,
            _ => return false,
        };
        let Some(inner) = Self::outer_calculation_parens(text) else {
            return false;
        };
        if inner.contains("var(") {
            return false;
        }
        let Some(precedence) = Self::calculation_text_precedence(inner) else {
            return false;
        };
        match outer {
            BinaryOp::Div | BinaryOp::Plus => false,
            _ => precedence > outer.precedence(),
        }
    }

    /// Write a potentially degenerate (NaN/Infinity) value in legacy color syntax.
    /// Wraps NaN/Infinity in calc() wrappers per CSS spec.
    /// `has_percent`: if true, uses `calc(NaN * 1%)` instead of `calc(NaN)`.
    fn write_legacy_degenerate_or_float(&mut self, val: f64, has_percent: bool) {
        if val.is_nan() {
            if has_percent {
                self.buffer.extend_from_slice(b"calc(NaN * 1%)");
            } else {
                self.buffer.extend_from_slice(b"calc(NaN)");
            }
        } else if val.is_infinite() {
            let sign = if val.is_sign_negative() { "-" } else { "" };
            if has_percent {
                write!(&mut self.buffer, "calc({sign}infinity * 1%)").unwrap();
            } else {
                write!(&mut self.buffer, "calc({sign}infinity)").unwrap();
            }
        } else {
            self.write_float(val);
            if has_percent {
                self.buffer.push(b'%');
            }
        }
    }

    fn write_rgb(&mut self, color: &Color) {
        let is_opaque = fuzzy_equals(color.alpha().0, 1.0);

        if is_opaque {
            self.buffer.extend_from_slice(b"rgb(");
        } else {
            self.buffer.extend_from_slice(b"rgba(");
        }

        self.write_float(color.red().0);
        self.buffer.extend_from_slice(b",");
        self.write_optional_space();
        self.write_float(color.green().0);
        self.buffer.extend_from_slice(b",");
        self.write_optional_space();
        self.write_float(color.blue().0);

        if !is_opaque {
            self.buffer.extend_from_slice(b",");
            self.write_optional_space();
            self.write_float(color.alpha().0);
        }

        self.buffer.push(b')');
    }

    /// Write RGB color with fractional channel values (from space conversions).
    fn write_rgb_fractional(&mut self, color: &Color, rgb: &[f64; 3]) {
        let is_opaque = fuzzy_equals(color.alpha().0, 1.0);

        if is_opaque {
            self.buffer.extend_from_slice(b"rgb(");
        } else {
            self.buffer.extend_from_slice(b"rgba(");
        }

        self.write_float(rgb[0]);
        self.buffer.extend_from_slice(b", ");
        self.write_float(rgb[1]);
        self.buffer.extend_from_slice(b", ");
        self.write_float(rgb[2]);

        if !is_opaque {
            self.buffer.extend_from_slice(b", ");
            self.write_float(color.alpha().0);
        }

        self.buffer.push(b')');
    }

    fn write_hsl(&mut self, color: &Color) {
        let is_opaque = fuzzy_equals(color.alpha().0, 1.0);

        if is_opaque {
            self.buffer.extend_from_slice(b"hsl(");
        } else {
            self.buffer.extend_from_slice(b"hsla(");
        }

        // For HSL-stored colors, read raw channels to preserve out-of-gamut values.
        // For HWB-stored colors, convert through sRGB to get HSL values.
        let (hue, sat, light) = if color.color_space() == ColorSpace::Hsl {
            let raw = color.raw_channels();
            (
                raw[0].unwrap_or(0.0),
                raw[1].unwrap_or(0.0),
                raw[2].unwrap_or(0.0),
            )
        } else if color.color_space() == ColorSpace::Hwb {
            let raw = color.raw_channels();
            let srgb = crate::color::conversion::hwb_to_srgb(
                raw[0].unwrap_or(0.0),
                raw[1].unwrap_or(0.0),
                raw[2].unwrap_or(0.0),
            );
            let hsl = crate::color::conversion::srgb_to_hsl(srgb[0], srgb[1], srgb[2]);
            (hsl[0], hsl[1], hsl[2])
        } else {
            (color.hue().0, color.saturation().0, color.lightness().0)
        };

        self.write_legacy_degenerate_or_float(hue, false);
        self.buffer.extend_from_slice(b", ");
        self.write_legacy_degenerate_or_float(sat, true);
        self.buffer.extend_from_slice(b", ");
        self.write_legacy_degenerate_or_float(light, true);

        if !is_opaque {
            self.buffer.extend_from_slice(b", ");
            let alpha = color.alpha().0;
            // NaN alpha clamps to 0 in legacy colors
            self.write_float(if alpha.is_nan() { 0.0 } else { alpha });
        }

        self.buffer.push(b')');
    }

    /// Writes an HWB color using the modern `hwb()` function. Only used in
    /// inspect mode, matching dart-sass's `_writeHwb`.
    fn write_hwb(&mut self, color: &Color) {
        let is_opaque = fuzzy_equals(color.alpha().0, 1.0);
        self.buffer.extend_from_slice(b"hwb(");

        let raw = color.raw_channels();
        self.write_float(raw[0].unwrap_or(0.0));
        self.buffer.push(b' ');
        self.write_float(raw[1].unwrap_or(0.0));
        self.buffer.push(b'%');
        self.buffer.push(b' ');
        self.write_float(raw[2].unwrap_or(0.0));
        self.buffer.push(b'%');

        if !is_opaque {
            self.buffer.extend_from_slice(b" / ");
            self.write_float(color.alpha().0);
        }

        self.buffer.push(b')');
    }

    /// Serialize a legacy color (RGB, HSL, HWB) that has missing (none) channels.
    /// Uses modern space-separated syntax: `hsl(none 100% 50%)`, `rgb(none 100 200)`.
    fn write_legacy_with_none(&mut self, color: &Color) {
        let space = color.color_space();
        let is_opaque = fuzzy_equals(color.alpha().0, 1.0);
        let has_missing_alpha = color.has_missing_alpha();

        // Write function name
        self.buffer.extend_from_slice(space.name().as_bytes());
        self.buffer.push(b'(');

        // Write channels with none support
        for i in 0..3 {
            if i > 0 {
                self.buffer.push(b' ');
            }
            if color.has_missing_channel(i) {
                self.buffer.extend_from_slice(b"none");
            } else {
                let val = color.channel_value(i).0;
                match space {
                    ColorSpace::Rgb => {
                        self.write_float(val);
                    }
                    ColorSpace::Hsl => {
                        if i == 0 {
                            // hue
                            self.write_float(val);
                            self.buffer.extend_from_slice(b"deg");
                        } else {
                            // saturation, lightness (stored as [0,100], matching display)
                            self.write_float(val);
                            self.buffer.push(b'%');
                        }
                    }
                    ColorSpace::Hwb => {
                        if i == 0 {
                            // hue
                            self.write_float(val);
                            self.buffer.extend_from_slice(b"deg");
                        } else {
                            // whiteness, blackness (stored as [0,100], matching display)
                            self.write_float(val);
                            self.buffer.push(b'%');
                        }
                    }
                    _ => {
                        self.write_float(val);
                    }
                }
            }
        }

        // Alpha
        if !is_opaque || has_missing_alpha {
            self.buffer.extend_from_slice(b" / ");
            if has_missing_alpha {
                self.buffer.extend_from_slice(b"none");
            } else {
                self.write_float(color.alpha().0);
            }
        }

        self.buffer.push(b')');
    }

    fn write_hex_component(&mut self, channel: u32) {
        debug_assert!(channel < 256);

        self.buffer.push(hex_char_for(channel >> 4) as u8);
        self.buffer.push(hex_char_for(channel & 0xF) as u8);
    }

    fn is_symmetrical_hex(channel: u32) -> bool {
        channel & 0xF == channel >> 4
    }

    fn can_use_short_hex(color: &Color) -> bool {
        Self::is_symmetrical_hex(color.red().0.round() as u32)
            && Self::is_symmetrical_hex(color.green().0.round() as u32)
            && Self::is_symmetrical_hex(color.blue().0.round() as u32)
    }

    pub fn visit_color(&mut self, color: &Color) {
        // Modern (non-legacy) color spaces get their own serialization
        if !color.color_space().is_legacy() {
            self.write_modern_color(color);
            return;
        }

        // Legacy colors with missing channels use modern space-separated syntax
        let has_missing = color.has_missing_channel(0)
            || color.has_missing_channel(1)
            || color.has_missing_channel(2)
            || color.has_missing_alpha();
        if has_missing {
            self.write_legacy_with_none(color);
            return;
        }

        // In inspect mode, HWB-space colors always serialize via the modern
        // `hwb()` function regardless of gamut or fractional-channel status
        // (dart-sass's `_writeHwb`, reached only when inspecting).
        if self.inspect && color.color_space() == ColorSpace::Hwb {
            self.write_hwb(color);
            return;
        }

        // Check for degenerate (NaN/Infinity) channel values in HSL/HWB colors.
        // These must be serialized via write_hsl to get calc() wrappers.
        if matches!(color.color_space(), ColorSpace::Hsl | ColorSpace::Hwb) {
            let raw = color.raw_channels();
            let has_degenerate = raw.iter().any(|ch| ch.is_some_and(|v| !v.is_finite()));
            if has_degenerate {
                self.write_hsl(color);
                return;
            }
        }

        // Check raw RGB channels for out-of-gamut or fractional values.
        {
            let rgb = color.to_rgb_channels_raw();
            let out_of_gamut = rgb.iter().any(|v| *v < -0.0001 || *v > 255.0001);
            if out_of_gamut {
                self.write_hsl(color);
                return;
            }
            let has_fractional = rgb.iter().any(|v| {
                let rounded = v.round();
                (v - rounded).abs() > 1e-10
            });
            if has_fractional {
                match color.color_space() {
                    // HWB always serializes fractional RGB as hsl()
                    ColorSpace::Hwb => self.write_hsl(color),
                    // HSL with explicit Hsl format (from hsl() literal) → hsl()
                    // HSL with Infer format (from adjust/change) → rgb() with fractional values
                    ColorSpace::Hsl if color.format == ColorFormat::Hsl => self.write_hsl(color),
                    _ => self.write_rgb_fractional(color, &rgb),
                }
                return;
            }
            // HWB-stored colors with non-opaque alpha always serialize as hsla()
            if color.color_space() == ColorSpace::Hwb && !fuzzy_equals(color.alpha().0, 1.0) {
                self.write_hsl(color);
                return;
            }
        }

        let red = color.red().0.round() as u8;
        let green = color.green().0.round() as u8;
        let blue = color.blue().0.round() as u8;

        let name = if fuzzy_equals(color.alpha().0, 1.0) {
            NAMED_COLORS.get_by_rgba([red, green, blue])
        } else {
            None
        };

        #[allow(clippy::unnecessary_unwrap)]
        if self.options.is_compressed() {
            if fuzzy_equals(color.alpha().0, 1.0) {
                let hex_length = if Self::can_use_short_hex(color) { 4 } else { 7 };
                if name.is_some() && name.unwrap().len() <= hex_length {
                    self.buffer.extend_from_slice(name.unwrap().as_bytes());
                } else if Self::can_use_short_hex(color) {
                    self.buffer.push(b'#');
                    self.buffer.push(hex_char_for(red as u32 & 0xF) as u8);
                    self.buffer.push(hex_char_for(green as u32 & 0xF) as u8);
                    self.buffer.push(hex_char_for(blue as u32 & 0xF) as u8);
                } else {
                    self.buffer.push(b'#');
                    self.write_hex_component(red as u32);
                    self.write_hex_component(green as u32);
                    self.write_hex_component(blue as u32);
                }
            } else {
                self.write_rgb(color);
            }
        } else if color.format != ColorFormat::Infer {
            match &color.format {
                ColorFormat::Rgb => self.write_rgb(color),
                ColorFormat::Hsl => {
                    // For HWB-stored colors from to-space(), serialize as hex
                    // (like any other legacy color) rather than hsl().
                    // HSL-stored colors always use hsl() format (matching dart-sass).
                    if color.color_space() == ColorSpace::Hwb && fuzzy_equals(color.alpha().0, 1.0)
                    {
                        if let Some(name) = name {
                            self.buffer.extend_from_slice(name.as_bytes());
                        } else {
                            self.buffer.push(b'#');
                            self.write_hex_component(red as u32);
                            self.write_hex_component(green as u32);
                            self.write_hex_component(blue as u32);
                        }
                    } else {
                        self.write_hsl(color);
                    }
                }
                ColorFormat::Literal(text) => self.buffer.extend_from_slice(text.as_bytes()),
                ColorFormat::Infer => unreachable!(),
            }
            // Always emit generated transparent colors in rgba format. This works
            // around an IE bug. See sass/sass#1782.
        } else if name.is_some() && !fuzzy_equals(color.alpha().0, 0.0) {
            self.buffer.extend_from_slice(name.unwrap().as_bytes());
        } else if fuzzy_equals(color.alpha().0, 1.0) {
            self.buffer.push(b'#');
            self.write_hex_component(red as u32);
            self.write_hex_component(green as u32);
            self.write_hex_component(blue as u32);
        } else {
            self.write_rgb(color);
        }
    }

    /// Serialize a color in a modern (non-legacy) color space.
    fn write_modern_color(&mut self, color: &Color) {
        let space = color.color_space();
        let alpha = color.alpha();
        let is_opaque = fuzzy_equals(alpha.0, 1.0);
        let has_missing_alpha = color.has_missing_alpha();

        // Out-of-range perceptual colors serialize as color-mix() when
        // lightness (channel 0) is out of range, unless they have missing channels.
        // Other channels (a/b, chroma) are unbounded and don't trigger fallback.
        if space.is_perceptual() {
            let has_any_missing = color.has_missing_channel(0)
                || color.has_missing_channel(1)
                || color.has_missing_channel(2)
                || color.has_missing_alpha();

            if !has_any_missing {
                let channel_defs = space.channels();
                let lightness = color.channel_value(0).0;
                // Use fuzzy comparison: lightness < min or lightness > max
                // but not when it's within epsilon of the boundary.
                let epsilon = 1e-11;
                let lightness_oor = lightness < channel_defs[0].min - epsilon
                    || lightness > channel_defs[0].max + epsilon;
                if lightness_oor {
                    self.write_color_mix_fallback(color);
                    return;
                }
            }
        }

        match space {
            // Lab-family: lab(L a b) / lch(L C H)
            ColorSpace::Lab | ColorSpace::Lch | ColorSpace::Oklab | ColorSpace::Oklch => {
                self.buffer.extend_from_slice(space.name().as_bytes());
                self.buffer.push(b'(');
                self.write_channel(color, 0);
                self.buffer.push(b' ');
                self.write_channel(color, 1);
                self.buffer.push(b' ');
                self.write_channel(color, 2);
                if !is_opaque || has_missing_alpha {
                    self.buffer.extend_from_slice(b" / ");
                    if has_missing_alpha {
                        self.buffer.extend_from_slice(b"none");
                    } else {
                        self.write_float(alpha.0);
                    }
                }
                self.buffer.push(b')');
            }
            // Predefined RGB spaces + XYZ: color(space r g b)
            _ => {
                self.buffer.extend_from_slice(b"color(");
                self.buffer.extend_from_slice(space.name().as_bytes());
                self.buffer.push(b' ');
                self.write_channel(color, 0);
                self.buffer.push(b' ');
                self.write_channel(color, 1);
                self.buffer.push(b' ');
                self.write_channel(color, 2);
                if !is_opaque || has_missing_alpha {
                    self.buffer.extend_from_slice(b" / ");
                    if has_missing_alpha {
                        self.buffer.extend_from_slice(b"none");
                    } else {
                        self.write_float(alpha.0);
                    }
                }
                self.buffer.push(b')');
            }
        }
    }

    /// Serialize an out-of-range perceptual color as `color-mix(in <space>, color(xyz ...) 100%, black)`.
    fn write_color_mix_fallback(&mut self, color: &Color) {
        let space = color.color_space();
        let alpha = color.alpha();
        let is_opaque = fuzzy_equals(alpha.0, 1.0);

        let xyz = color.to_space(ColorSpace::XyzD65);

        self.buffer.extend_from_slice(b"color-mix(in ");
        self.buffer.extend_from_slice(space.name().as_bytes());
        if self.options.is_compressed() {
            self.buffer.extend_from_slice(b",color(xyz ");
        } else {
            self.buffer.extend_from_slice(b", color(xyz ");
        }
        self.write_float(xyz.channel_value(0).0);
        self.buffer.push(b' ');
        self.write_float(xyz.channel_value(1).0);
        self.buffer.push(b' ');
        self.write_float(xyz.channel_value(2).0);
        if !is_opaque {
            self.buffer.extend_from_slice(b" / ");
            self.write_float(alpha.0);
        }
        if self.options.is_compressed() {
            self.buffer.extend_from_slice(b")100%,red)");
        } else {
            self.buffer.extend_from_slice(b") 100%, black)");
        }
    }

    /// Write a single channel value, or "none" if missing.
    /// Adds appropriate units: `%` for lightness, `deg` for hue.
    fn write_channel(&mut self, color: &Color, index: usize) {
        if color.has_missing_channel(index) {
            self.buffer.extend_from_slice(b"none");
        } else {
            let space = color.color_space();
            let channel_defs = space.channels();
            let val = color.channel_value(index).0;

            // Handle NaN and infinity with calc() wrapper
            if val.is_nan() {
                if channel_defs[index].is_polar {
                    self.buffer.extend_from_slice(b"calc(NaN * 1deg)");
                } else if channel_defs[index].name == "lightness" {
                    self.buffer.extend_from_slice(b"calc(NaN * 1%)");
                } else {
                    self.buffer.extend_from_slice(b"calc(NaN)");
                }
                return;
            }
            if val.is_infinite() {
                let sign = if val.is_sign_negative() { "-" } else { "" };
                if channel_defs[index].is_polar {
                    write!(&mut self.buffer, "calc({sign}infinity * 1deg)").unwrap();
                } else if channel_defs[index].name == "lightness" {
                    write!(&mut self.buffer, "calc({sign}infinity * 1%)").unwrap();
                } else {
                    write!(&mut self.buffer, "calc({sign}infinity)").unwrap();
                }
                return;
            }

            // Lightness channels in perceptual spaces serialize with %
            if channel_defs[index].name == "lightness" {
                // OKLab/OKLCh: lightness is in [0, 1], serialize as percentage
                if matches!(space, ColorSpace::Oklab | ColorSpace::Oklch) {
                    self.write_float(val * 100.0);
                } else {
                    // Lab/LCH: lightness is already in [0, 100]
                    self.write_float(val);
                }
                self.buffer.push(b'%');
            } else if channel_defs[index].is_polar {
                // Hue channels serialize with deg
                self.write_float(val);
                self.buffer.extend_from_slice(b"deg");
            } else {
                self.write_float(val);
            }
        }
    }

    fn write_media_query(&mut self, query: &MediaQuery) {
        if let Some(modifier) = &query.modifier {
            self.buffer.extend_from_slice(modifier.as_bytes());
            self.buffer.push(b' ');
        }

        if let Some(media_type) = &query.media_type {
            self.buffer.extend_from_slice(media_type.as_bytes());

            if !query.conditions.is_empty() {
                self.buffer.extend_from_slice(b" and ");
            }
        }

        if query.conditions.len() == 1 && query.conditions.first().unwrap().starts_with("(not ") {
            self.buffer.extend_from_slice(b"not ");
            let condition = query.conditions.first().unwrap();
            self.buffer
                .extend_from_slice(&condition.as_bytes()["(not ".len()..condition.len() - 1]);
        } else {
            let operator = if query.conjunction { " and " } else { " or " };
            self.buffer
                .extend_from_slice(query.conditions.join(operator).as_bytes());
        }
    }

    /// Write the unit suffix for complex units in calc() expressions.
    /// For numerators [a, b] and denominators [c, d], writes:
    ///   ` * 1a * 1b / 1c / 1d`
    fn write_complex_unit_suffix(&mut self, numer: &[Unit], denom: &[Unit]) {
        for unit in numer {
            let _ = write!(&mut self.buffer, " * 1{unit}");
        }
        for unit in denom {
            let _ = write!(&mut self.buffer, " / 1{unit}");
        }
    }

    pub fn visit_number(&mut self, number: &SassNumber) -> SassResult<()> {
        if let Some(as_slash) = &number.as_slash {
            self.visit_number(&as_slash.0)?;
            self.buffer.push(b'/');
            self.visit_number(&as_slash.1)?;
            return Ok(());
        }

        let is_complex = number.unit.is_complex();

        {
            let f = number.num.0;
            if f.is_nan() {
                let (numer, denom) = number.unit.clone().numer_and_denom();
                if self.in_calculation {
                    self.buffer.extend_from_slice(b"NaN");
                    self.write_complex_unit_suffix(&numer, &denom);
                } else {
                    self.buffer.extend_from_slice(b"calc(NaN");
                    self.write_complex_unit_suffix(&numer, &denom);
                    self.buffer.push(b')');
                }
                return Ok(());
            }
            if f.is_infinite() {
                let sign = if f.is_sign_negative() { "-" } else { "" };
                let (numer, denom) = number.unit.clone().numer_and_denom();
                if self.in_calculation {
                    write!(&mut self.buffer, "{sign}infinity")?;
                    self.write_complex_unit_suffix(&numer, &denom);
                } else {
                    write!(&mut self.buffer, "calc({sign}infinity")?;
                    self.write_complex_unit_suffix(&numer, &denom);
                    self.buffer.push(b')');
                }
                return Ok(());
            }
        }

        if is_complex {
            // Wrap finite complex-unit numbers in calc() — dart-sass's
            // `visitNumber` does this unconditionally, in both inspect
            // (`@debug`/`meta.inspect`) and normal CSS-value serialization;
            // it does not special-case `_inspect` for this branch (verified
            // against dart-sass 1.97.3 via npx: `@debug 1px * 1em` and
            // `meta.inspect(1px * 1em)` both print `calc(1px * 1em)`).
            let (numer, denom) = number.unit.clone().numer_and_denom();
            if self.in_calculation {
                self.write_float(number.num.0);
                if let Some(first) = numer.first() {
                    write!(&mut self.buffer, "{first}")?;
                }
                for unit in numer.iter().skip(1) {
                    write!(&mut self.buffer, " * 1{unit}")?;
                }
                for unit in &denom {
                    write!(&mut self.buffer, " / 1{unit}")?;
                }
            } else {
                self.buffer.extend_from_slice(b"calc(");
                self.write_float(number.num.0);
                if let Some(first) = numer.first() {
                    write!(&mut self.buffer, "{first}")?;
                }
                for unit in numer.iter().skip(1) {
                    write!(&mut self.buffer, " * 1{unit}")?;
                }
                for unit in &denom {
                    write!(&mut self.buffer, " / 1{unit}")?;
                }
                self.buffer.push(b')');
            }
            return Ok(());
        }

        self.write_float(number.num.0);
        write!(&mut self.buffer, "{}", number.unit)?;

        Ok(())
    }

    fn write_float(&mut self, float: f64) {
        if float.is_infinite() && float.is_sign_negative() {
            self.buffer.extend_from_slice(b"-Infinity");
            return;
        } else if float.is_infinite() {
            self.buffer.extend_from_slice(b"Infinity");
            return;
        }

        let start = self.buffer.len();

        if float < 0.0 {
            self.buffer.push(b'-');
        }

        let num = float.abs();

        // dart-sass's `_writeNumber` (lib/src/visitor/serialize.dart) takes
        // `fuzzyAsInt(number)`, which rounds via Dart's native `int` — a
        // 64-bit twos-complement type. Below 2^63 that round-trips exactly
        // (the double is already integer-valued, so rounding is a no-op),
        // and dart prints that EXACT decimal integer. At/above 2^63,
        // `int.round()` *saturates* to i64::MAX/MIN instead of the true
        // value, `fuzzyEquals` then rejects the saturated result, and dart
        // falls back to printing its own shortest-round-trip `toString()`
        // with the exponent expanded via zero-padding — the same strategy
        // this file used before this fix. So the two regimes need two
        // different algorithms; verified against the real dart-sass
        // library (`dart run`) at both the 2^53 (int-exactness) and 2^63
        // (int64-saturation) boundaries, and against sass-spec's
        // `values/numbers/{bounds,very_large}` and
        // `core_functions/color/*/out_of_range` tests.
        const I64_SATURATION_BOUNDARY: f64 = 9_223_372_036_854_775_808.0; // 2^63

        if num >= 1e15 && num.fract() == 0.0 && num < I64_SATURATION_BOUNDARY {
            // Rust's `{:.0}` uses an exact (not shortest-round-trip) decimal
            // algorithm, so for an already-integer-valued f64 within this
            // range it reproduces dart's exact string — unlike
            // reconstructing from the shortest-round-trip `{:e}` mantissa,
            // which may omit true non-zero low digits and get zero-padded
            // incorrectly above 2^53.
            let formatted = format!("{num:.0}");
            self.buffer.extend_from_slice(formatted.as_bytes());
        } else if num >= I64_SATURATION_BOUNDARY && num.fract() == 0.0 {
            let s = format!("{num:e}");
            if let Some(e_pos) = s.find('e') {
                let mantissa = &s[..e_pos];
                let exp: usize = s[e_pos + 1..].parse().unwrap_or(0);
                let digits: String = mantissa.replace('.', "").trim_end_matches('0').to_string();
                let num_digits = digits.len();
                if exp + 1 > num_digits {
                    self.buffer.extend_from_slice(digits.as_bytes());
                    for _ in 0..(exp + 1 - num_digits) {
                        self.buffer.push(b'0');
                    }
                } else {
                    self.buffer.extend_from_slice(&digits.as_bytes()[..exp + 1]);
                }
            } else {
                let formatted = format!("{num:.10}");
                let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
                self.buffer.extend_from_slice(trimmed.as_bytes());
            }
        } else {
            // Use ryu for fast shortest-representation formatting, falling
            // back to {:.10} when ryu uses scientific notation or exceeds
            // 10 decimal places.
            let mut ryu_buf = ryu::Buffer::new();
            let short = ryu_buf.format(num);

            let fixed;
            let trimmed = if short.contains('e') || short.contains('E') {
                // ryu used scientific notation — CSS needs decimal form
                fixed = format!("{num:.10}");
                fixed.trim_end_matches('0').trim_end_matches('.')
            } else if let Some(dot_pos) = short.find('.') {
                let short_decimals = short.len() - dot_pos - 1;
                if short_decimals <= 10 {
                    short.trim_end_matches('0').trim_end_matches('.')
                } else {
                    fixed = round_shortest_string_to_precision(short, dot_pos);
                    fixed.as_str()
                }
            } else {
                // No decimal point — integer
                short
            };

            if self.options.is_compressed() && num < 1.0 && trimmed.starts_with('0') {
                self.buffer.extend_from_slice(&trimmed.as_bytes()[1..]);
            } else {
                self.buffer.extend_from_slice(trimmed.as_bytes());
            }
        }

        // Check if we only wrote a sign or "-0"
        let written = &self.buffer[start..];
        if written.is_empty() || written == b"-" || written == b"-0" {
            self.buffer.truncate(start);
            self.buffer.push(b'0');
        }
    }

    pub fn visit_group(
        &mut self,
        stmt: CssStmt,
        prev_was_group_end: bool,
        prev_requires_semicolon: bool,
        had_previous_visible: bool,
        trailing_comment: bool,
    ) -> SassResult<()> {
        if prev_requires_semicolon {
            self.buffer.push(b';');
        }

        if !trailing_comment && (!self.buffer.is_empty() || had_previous_visible) {
            self.write_optional_newline();
        }

        if !trailing_comment && prev_was_group_end && !self.buffer.is_empty() {
            self.write_optional_newline();
        }

        if trailing_comment {
            if let CssStmt::Comment(comment, span) = stmt {
                self.write_inline_comment(&comment, span, false)?;
            } else {
                unreachable!("only comments can be trailing comments");
            }
        } else {
            self.visit_stmt(stmt)?;
        }

        Ok(())
    }

    pub fn buffer_len(&self) -> usize {
        self.buffer.len()
    }

    fn into_string(self) -> String {
        String::from_utf8(self.buffer).expect("serializer must produce valid UTF-8")
    }

    pub fn finish(mut self, prev_requires_semicolon: bool) -> String {
        if prev_requires_semicolon {
            self.buffer.push(b';');
        }

        if !self.buffer.is_empty() {
            self.write_optional_newline();
        }

        let options = self.options;
        let mut as_string = self.into_string();
        if options.allows_charset && !as_string.is_ascii() {
            if options.is_compressed() {
                as_string.insert(0, '\u{FEFF}');
            } else {
                as_string.insert_str(0, "@charset \"UTF-8\";\n");
            }
        }

        // Release the buffer when the result is under a quarter of it. The
        // estimate counts statements that the serializer may drop, such as
        // unextended placeholder rules, and output of very short statements
        // can also fall under this ratio. Every corpus project stays above
        // it, so none pays the copy.
        if as_string.capacity() > MIN_OUTPUT_CAPACITY && as_string.capacity() / 4 > as_string.len()
        {
            as_string.shrink_to_fit();
        }

        as_string
    }

    fn write_indentation(&mut self) {
        if self.options.is_compressed() {
            return;
        }

        // Use a static buffer for common indentation depths to avoid per-byte pushes
        const SPACES: [u8; 32] = [b' '; 32];
        let n = self.indentation;
        if n <= 32 {
            self.buffer.extend_from_slice(&SPACES[..n]);
        } else {
            self.buffer.resize(self.buffer.len() + n, b' ');
        }
    }

    fn write_list_separator(&mut self, sep: ListSeparator) {
        match (sep, self.options.is_compressed()) {
            (ListSeparator::Space | ListSeparator::Undecided, _) => self.buffer.push(b' '),
            (ListSeparator::Comma, true) => self.buffer.push(b','),
            (ListSeparator::Comma, false) => self.buffer.extend_from_slice(b", "),
            (ListSeparator::Slash, true) => self.buffer.push(b'/'),
            (ListSeparator::Slash, false) => self.buffer.extend_from_slice(b" / "),
        }
    }

    fn elem_needs_parens(sep: ListSeparator, elem: &Value) -> bool {
        match elem {
            Value::List(elems, sep2, brackets) => {
                if elems.len() < 2 {
                    return false;
                }

                if *brackets == Brackets::Bracketed {
                    return false;
                }

                match sep {
                    ListSeparator::Comma => *sep2 == ListSeparator::Comma,
                    ListSeparator::Slash => {
                        *sep2 == ListSeparator::Comma || *sep2 == ListSeparator::Slash
                    }
                    _ => *sep2 != ListSeparator::Undecided,
                }
            }
            // ArgLists are always comma-separated, so they need parens in the
            // same contexts as comma-separated lists
            Value::ArgList(arglist) => {
                if arglist.elems.len() < 2 {
                    return false;
                }
                matches!(
                    sep,
                    ListSeparator::Comma | ListSeparator::Slash | ListSeparator::Space
                )
            }
            _ => false,
        }
    }

    fn visit_list_element(
        &mut self,
        elem: &Value,
        sep: ListSeparator,
        span: Span,
    ) -> SassResult<()> {
        let needs_parens = self.inspect && Self::elem_needs_parens(sep, elem);
        if needs_parens {
            self.buffer.push(b'(');
        }
        self.visit_value(elem, span)?;
        if needs_parens {
            self.buffer.push(b')');
        }
        Ok(())
    }

    // Match Value::unquote: recurse only through ordinary lists. In
    // particular, argument lists retain their original string quotes.
    fn visit_unquoted_value(&mut self, value: &Value, span: Span) -> SassResult<()> {
        match value {
            Value::String(s, _) => self.visit_unquoted_string(s),
            Value::List(elems, sep, brackets) => {
                return self.visit_list(elems, *sep, *brackets, span, true)
            }
            _ => return self.visit_value(value, span),
        }
        Ok(())
    }

    fn visit_list(
        &mut self,
        list_elems: &[Value],
        sep: ListSeparator,
        brackets: Brackets,
        span: Span,
        unquote: bool,
    ) -> SassResult<()> {
        if brackets == Brackets::Bracketed {
            self.buffer.push(b'[');
        } else if list_elems.is_empty() {
            if !self.inspect {
                return Err(("() isn't a valid CSS value.", span).into());
            }

            self.buffer.extend_from_slice(b"()");
            return Ok(());
        }

        let is_singleton = self.inspect
            && list_elems.len() == 1
            && (sep == ListSeparator::Comma || sep == ListSeparator::Slash);

        if is_singleton && brackets != Brackets::Bracketed {
            self.buffer.push(b'(');
        }

        let (mut x, mut y);
        let elems: &mut dyn Iterator<Item = &Value> = if self.inspect {
            x = list_elems.iter();
            &mut x
        } else {
            y = list_elems
                .iter()
                .filter(|elem| !elem.is_blank_after_unquote(unquote));
            &mut y
        };

        let mut elems = elems.peekable();

        while let Some(elem) = elems.next() {
            if unquote {
                self.visit_unquoted_value(elem, span)?;
            } else {
                self.visit_list_element(elem, sep, span)?;
            }

            if elems.peek().is_some() {
                self.write_list_separator(sep);
            }
        }

        if is_singleton {
            match sep {
                ListSeparator::Comma => self.buffer.push(b','),
                ListSeparator::Slash => self.buffer.push(b'/'),
                _ => unreachable!(),
            }

            if brackets != Brackets::Bracketed {
                self.buffer.push(b')');
            }
        }

        if brackets == Brackets::Bracketed {
            self.buffer.push(b']');
        }

        Ok(())
    }

    fn write_map_element(&mut self, value: &Value, span: Span) -> SassResult<()> {
        let needs_parens = matches!(value, Value::List(_, ListSeparator::Comma, Brackets::None))
            || matches!(value, Value::ArgList(..));

        if needs_parens {
            self.buffer.push(b'(');
        }

        self.visit_value(value, span)?;

        if needs_parens {
            self.buffer.push(b')');
        }

        Ok(())
    }

    fn visit_map(&mut self, map: &SassMap, span: Span) -> SassResult<()> {
        if !self.inspect {
            return Err((
                format!(
                    "{} isn't a valid CSS value.",
                    inspect_map(map, self.options, span)?
                ),
                span,
            )
                .into());
        }

        self.buffer.push(b'(');

        let mut elems = map.iter().peekable();

        while let Some((k, v)) = elems.next() {
            self.write_map_element(&k.node, k.span)?;
            self.buffer.extend_from_slice(b": ");
            self.write_map_element(v, k.span)?;
            if elems.peek().is_some() {
                self.buffer.extend_from_slice(b", ");
            }
        }

        self.buffer.push(b')');

        Ok(())
    }

    fn visit_unquoted_string(&mut self, string: &str) {
        let mut after_newline = false;
        self.buffer.reserve(string.len());

        for c in string.chars() {
            match c {
                '\n' => {
                    if self.in_custom_property {
                        self.buffer.push(b'\n');
                    } else {
                        self.buffer.push(b' ');
                    }
                    after_newline = true;
                }
                ' ' => {
                    if !after_newline || self.in_custom_property {
                        self.buffer.push(b' ');
                    }
                }
                _ if is_private_use(c) => {
                    self.buffer.push(b'\\');
                    let hex = format!("{:x}", c as u32);
                    self.buffer.extend_from_slice(hex.as_bytes());
                    after_newline = false;
                }
                _ => {
                    let mut buf = [0u8; 4];
                    self.buffer
                        .extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                    after_newline = false;
                }
            }
        }
    }

    fn visit_quoted_string(&mut self, force_double_quote: bool, string: &str) {
        let mut has_single_quote = false;
        let mut has_double_quote = false;

        let start = self.buffer.len();
        self.buffer.push(b'"');
        let mut chars = string.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\'' => {
                    if force_double_quote {
                        self.buffer.push(b'\'');
                    } else if has_double_quote {
                        self.buffer.truncate(start);
                        self.visit_quoted_string(true, string);
                        return;
                    } else {
                        has_single_quote = true;
                        self.buffer.push(b'\'');
                    }
                }
                '"' => {
                    if force_double_quote {
                        self.buffer.push(b'\\');
                        self.buffer.push(b'"');
                    } else if has_single_quote {
                        self.buffer.truncate(start);
                        self.visit_quoted_string(true, string);
                        return;
                    } else {
                        has_double_quote = true;
                        self.buffer.push(b'"');
                    }
                }
                '\x00'..='\x08' | '\x0A'..='\x1F' | '\x7F' => {
                    write_hex_escape(&mut self.buffer, c as u32, chars.peek().copied());
                }
                '\\' => {
                    self.buffer.push(b'\\');
                    self.buffer.push(b'\\');
                }
                _ if is_private_use(c) => {
                    write_hex_escape(&mut self.buffer, c as u32, chars.peek().copied());
                }
                _ => {
                    let mut buf = [0u8; 4];
                    self.buffer
                        .extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
            }
        }

        if force_double_quote {
            self.buffer.push(b'"');
        } else {
            let quote = if has_double_quote { b'\'' } else { b'"' };
            self.buffer[start] = quote;
            self.buffer.push(quote);
        }
    }

    fn visit_function_ref(&mut self, func: &SassFunction, span: Span) -> SassResult<()> {
        if !self.inspect {
            return Err((
                format!(
                    "{} isn't a valid CSS value.",
                    inspect_function_ref(func, self.options, span)?
                ),
                span,
            )
                .into());
        }

        self.buffer.extend_from_slice(b"get-function(");
        func.name().with_str(|s| self.visit_quoted_string(false, s));
        self.buffer.push(b')');

        Ok(())
    }

    fn visit_mixin_ref(&mut self, mixin: &SassMixin, span: Span) -> SassResult<()> {
        if !self.inspect {
            return Err((
                format!(
                    "{} isn't a valid CSS value.",
                    inspect_mixin_ref(mixin, self.options, span)?
                ),
                span,
            )
                .into());
        }

        self.buffer.extend_from_slice(b"get-mixin(");
        mixin
            .name()
            .with_str(|s| self.visit_quoted_string(false, s));
        self.buffer.push(b')');

        Ok(())
    }

    fn visit_arglist(&mut self, arglist: &ArgList, span: Span) -> SassResult<()> {
        self.visit_list(
            &arglist.elems,
            arglist.separator,
            Brackets::None,
            span,
            false,
        )
    }

    fn visit_value(&mut self, value: &Value, span: Span) -> SassResult<()> {
        match value {
            Value::Dimension(num) => self.visit_number(num)?,
            Value::Color(color) => self.visit_color(color),
            Value::Calculation(calc) => self.visit_calculation(calc)?,
            Value::List(elems, sep, brackets) => {
                self.visit_list(elems.as_slice(), *sep, *brackets, span, false)?
            }
            Value::True => self.buffer.extend_from_slice(b"true"),
            Value::False => self.buffer.extend_from_slice(b"false"),
            Value::Null => {
                if self.inspect {
                    self.buffer.extend_from_slice(b"null")
                }
            }
            Value::Map(map) => self.visit_map(map, span)?,
            Value::FunctionRef(func) => self.visit_function_ref(func, span)?,
            Value::MixinRef(mixin) => self.visit_mixin_ref(mixin, span)?,
            Value::String(s, QuoteKind::Quoted) => self.visit_quoted_string(false, s),
            Value::String(s, QuoteKind::None) => self.visit_unquoted_string(s),
            Value::ArgList(arglist) => self.visit_arglist(arglist, span)?,
        }

        Ok(())
    }

    fn write_style(&mut self, style: Style) -> SassResult<()> {
        if !self.options.is_compressed() {
            self.write_indentation();
        }

        self.record_mapping(style.property_span.low());

        style
            .property
            .with_str(|s| self.buffer.extend_from_slice(s.as_bytes()));
        self.buffer.push(b':');

        if !style.declared_as_custom_property && !self.options.is_compressed() {
            self.buffer.push(b' ');
        }

        // dart maps every declaration value (its `valueSpanForMap`, added
        // right before the value is written); `record_mapping`'s same-line
        // dedup drops it again unless the mapped span (a bare `$var`'s
        // declaration site, or a value on its own line) is on a different
        // source line than the property mapping above.
        if let Some(span) = style.value_span_for_map {
            self.record_mapping(span.low());
        }

        if style.declared_as_custom_property {
            let start = self.buffer.len();
            self.in_custom_property = true;
            self.visit_value(&style.value.node, style.value.span)?;
            self.in_custom_property = false;
            if self.buffer[start..].contains(&b'\n') {
                let name_col = self.map.map_or(0, |m| {
                    m.look_up_pos(style.property_span.low()).position.column
                });
                self.reindent_buffer_from(start, name_col);
            }
        } else {
            self.visit_value(&style.value.node, style.value.span)?;
        }

        Ok(())
    }

    /// Re-indent continuation lines in the buffer starting from `start` position.
    /// Matches dart-sass `_writeReindentedValue` / `_writeWithIndent` algorithm.
    fn reindent_buffer_from(&mut self, start: usize, name_col: usize) {
        if !self.buffer[start..].contains(&b'\n') {
            return;
        }

        let value_bytes = self.buffer[start..].to_vec();
        let value_str = String::from_utf8_lossy(&value_bytes);

        // Use _minimumIndentation logic: scan past first \n, find min indent of rest
        let first_newline = match value_str.find('\n') {
            Some(pos) => pos,
            None => return, // No newlines, nothing to reindent
        };

        // Check if everything after the first newline is just whitespace
        let after_first = &value_str[first_newline + 1..];
        let has_non_whitespace_continuation =
            after_first.lines().any(|line| !line.trim().is_empty());

        if !has_non_whitespace_continuation {
            // dart-sass: -1 case — trimAsciiRight + space
            let trimmed = value_str.trim_end();
            self.buffer.truncate(start);
            self.buffer.extend_from_slice(trimmed.as_bytes());
            self.buffer.push(b' ');
            return;
        }

        // Find minimum indentation of non-empty continuation lines
        let min_indent = after_first
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| line.len() - line.trim_start().len())
            .min()
            .unwrap_or(0);

        // dart-sass: min(minimumIndentation, node.name.span.start.column)
        let strip_amount = std::cmp::min(min_indent, name_col);

        // Now rewrite: first line as-is, then process continuation lines
        self.buffer.truncate(start);
        self.buffer
            .extend_from_slice(value_str[..first_newline].as_bytes());

        // Process the rest using a scanner-like approach matching dart-sass _writeWithIndent
        let rest = &value_str[first_newline + 1..];
        let mut pos = 0;
        let rest_bytes = rest.as_bytes();

        while pos < rest_bytes.len() {
            // Scan forward past whitespace/newlines to find the next non-empty line start
            let _scan_start = pos;
            let mut newlines = 1; // We already consumed one \n
            let mut line_start = pos;

            loop {
                if pos >= rest_bytes.len() {
                    // End of text while in whitespace — write trailing space
                    self.buffer.push(b' ');
                    return;
                }
                match rest_bytes[pos] {
                    b' ' | b'\t' => {
                        pos += 1;
                    }
                    b'\n' => {
                        pos += 1;
                        line_start = pos;
                        newlines += 1;
                    }
                    _ => break,
                }
            }

            // Write newlines
            for _ in 0..newlines {
                self.buffer.push(b'\n');
            }

            // Write indentation + content after stripping
            let line_indent = pos - line_start;
            let actual_strip = std::cmp::min(strip_amount, line_indent);
            self.write_indentation();
            // Write from line_start + actual_strip to end of line
            let content_start = line_start + actual_strip;
            while pos < rest_bytes.len() && rest_bytes[pos] != b'\n' {
                pos += 1;
            }
            self.buffer
                .extend_from_slice(&rest_bytes[content_start..pos]);

            // Skip the newline
            if pos < rest_bytes.len() {
                pos += 1;
                // If the value ended with a newline (no more content),
                // add trailing space so serialized `;` becomes `} ;`
                if pos >= rest_bytes.len() {
                    self.buffer.push(b' ');
                    return;
                }
            } else {
                return;
            }
        }
    }

    fn write_import(
        &mut self,
        import: &str,
        modifiers: Option<String>,
        span: Option<Span>,
    ) -> SassResult<()> {
        self.write_indentation();
        if let Some(span) = span {
            self.record_mapping(span.low());
        }
        self.buffer.extend_from_slice(b"@import ");
        write!(&mut self.buffer, "{import}")?;

        if let Some(modifiers) = modifiers {
            self.buffer.push(b' ');
            self.buffer.extend_from_slice(modifiers.as_bytes());
        }

        Ok(())
    }

    fn write_comment(&mut self, comment: &str, span: Span) -> SassResult<()> {
        if !comment_is_emitted(comment, self.options.is_compressed()) {
            return Ok(());
        }

        // dart-sass maps a standalone comment to column 0 of its generated
        // line — i.e. *before* indentation is written, unlike declarations/
        // selectors which map after (verified via npx: a nested comment's
        // mapping targets dst col0, not the indented comment-text column).
        // A comment squeezed inline onto an already-started line (e.g.
        // issue_894's "comment-only body renders on one line") gets no
        // mapping at all, matching `write_inline_comment`'s existing
        // no-mapping convention — so only record when the buffer is
        // genuinely at the start of a fresh output line.
        if self.buffer.last().is_none_or(|&b| b == b'\n') {
            self.record_mapping(span.low());
        }

        self.write_indentation();
        let col = self
            .map
            .map_or(0, |m| m.look_up_pos(span.low()).position.column);
        let mut lines = comment.lines();

        if let Some(line) = lines.next() {
            self.buffer.extend_from_slice(line.trim_start().as_bytes());
        }

        let continuation: Vec<&str> = lines.collect();

        if !continuation.is_empty() {
            // Find minimum indentation of continuation lines
            let min_indent = continuation
                .iter()
                .filter(|line| !line.trim_start().is_empty())
                .map(|line| line.len() - line.trim_start().len())
                .min()
                .unwrap_or(0);

            // Use the smaller of source column and min indentation as the base
            let base = std::cmp::min(col, min_indent);

            for line in &continuation {
                let leading = line.len() - line.trim_start().len();
                let relative = leading.saturating_sub(base);
                let output_indent = self.indentation + relative;
                write!(
                    &mut self.buffer,
                    "\n{}{}",
                    " ".repeat(output_indent),
                    line.trim_start()
                )?;
            }
        }

        Ok(())
    }

    pub fn requires_semicolon(stmt: &CssStmt) -> bool {
        match stmt {
            CssStmt::Style(_) | CssStmt::Import(_, _, _) => true,
            CssStmt::UnknownAtRule(rule, _) => !rule.has_body,
            _ => false,
        }
    }

    /// Get the source line number for a span position
    fn source_line(&self, pos: codemap::Pos) -> usize {
        self.map.map_or(0, |m| m.find_file(pos).find_line(pos))
    }

    /// Plan 013 design-spike prototype: record a mapping from the current
    /// generated (buffer) position to `src_pos`, if source-map collection is
    /// enabled. No-op when `mapping_state` is `None` — the option is off, or
    /// this is an expression serializer (`new_expr` always leaves it `None`).
    ///
    /// Generated line/column are tracked by scanning only the unscanned tail
    /// of `buffer` (`buffer[scan_pos..]`) rather than instrumenting every
    /// low-level `buffer.push`/`extend_from_slice` call site — the serializer
    /// has dozens of those, and touching them all would be a much larger and
    /// riskier change for a design spike. This scan is amortized O(total
    /// output size) across the whole serialization, since each byte is
    /// scanned at most once.
    fn record_mapping(&mut self, src_pos: codemap::Pos) {
        let Some(state) = &mut self.mapping_state else {
            return;
        };

        // `mapping_state` is only ever `Some` via `new`, which always pairs
        // it with `map: Some(map)` (gated on the same `options.source_map`
        // check) — `new_expr` leaves both `None`. So this is infallible in
        // practice, but stays a graceful no-op rather than an unwrap.
        let Some(map) = self.map else { return };

        debug_assert!(
            state.scan_pos <= self.buffer.len(),
            "mapping scan_pos must never point past the current buffer end"
        );

        for &byte in &self.buffer[state.scan_pos..] {
            if byte == b'\n' {
                state.dst_line += 1;
                state.dst_col = 0;
            } else if byte & 0b1100_0000 != 0b1000_0000 {
                // Source Map v3 columns are UTF-16 code units (verified
                // against dart-sass: a non-BMP char like an emoji preceding a
                // mapped token on the same line shifts dart's column by 2,
                // not 1). A 4-byte UTF-8 lead byte is always a supplementary-
                // plane codepoint (U+10000..U+10FFFF), which UTF-16 encodes
                // as a surrogate pair — 2 code units. Every other lead byte
                // (1-3 byte UTF-8 sequences) encodes a BMP codepoint — 1 code
                // unit. This mirrors `char::len_utf16()` without decoding the
                // full codepoint.
                state.dst_col += if byte & 0b1111_1000 == 0b1111_0000 {
                    2
                } else {
                    1
                };
            }
        }
        state.scan_pos = self.buffer.len();

        // `find_file` + `find_line` are both binary searches (over the
        // codemap's non-overlapping file spans, and over one file's
        // line-start table, respectively) — unlike `look_up_pos` (==
        // `find_file` + `find_line_col`), neither scans the line's text.
        // This keeps the same-line dedup check below free of a line-prefix
        // scan for every mapping that ends up deduped away, and is why the
        // line lookup happens before the (maps-only) UTF-16 column lookup.
        let file = map.find_file(src_pos);
        let src_line = file.find_line(src_pos);

        // dart-sass's `SourceMapBuffer._addEntry` drops any entry whose
        // source line AND generated line both match the previous entry's
        // ("browsers don't care about the columns of entries") — lines only,
        // no file comparison, matching dart exactly. This is what makes the
        // per-declaration value mapping above invisible for same-line
        // literal/arithmetic values.
        if let Some(last) = state.mappings.last() {
            if last.dst_line == state.dst_line && last.src_line == src_line {
                return;
            }
        }

        let src_file_idx = match state.sources.iter().position(|name| name == file.name()) {
            Some(idx) => idx,
            None => {
                state.sources.push(file.name().to_owned());
                state.sources_content.push(Arc::clone(file));
                state.sources.len() - 1
            }
        };

        // Maps-only UTF-16 column lookup (Plan 154): built once per
        // distinct file (by identity, not name), then reused — including
        // on a later mapping that revisits a file already seen earlier in
        // this compile.
        let index = state
            .utf16_indices
            .entry(Arc::as_ptr(file))
            .or_insert_with(|| crate::source_map::Utf16ColumnIndex::build(file));
        let src_col = index.column_for(file.line_span(src_line).low(), src_pos);

        state.mappings.push(crate::source_map::RawMapping {
            dst_line: state.dst_line,
            dst_col: state.dst_col,
            src_file_idx,
            src_line,
            src_col,
        });
    }

    /// Take the mappings, source names, and source contents collected via
    /// `record_mapping`. All empty when `mapping_state` was `None` (option
    /// off).
    #[allow(clippy::type_complexity)]
    pub(crate) fn take_mappings(
        &mut self,
    ) -> (
        Vec<crate::source_map::RawMapping>,
        Vec<String>,
        Vec<Arc<File>>,
    ) {
        match self.mapping_state.take() {
            Some(state) => (state.mappings, state.sources, state.sources_content),
            None => (Vec::new(), Vec::new(), Vec::new()),
        }
    }

    /// Write a comment inline (after a semicolon or opening brace) without indentation.
    ///
    /// `after_closing_brace` distinguishes dart-sass's three "squeeze onto one
    /// line" cases (verified via npx): a comment trailing a `}` (e.g. `} /*
    /// c */`) DOES get its own mapping (at the column right after `} `), but
    /// a comment trailing a declaration (`color: red; /* c */`) or one on the
    /// same line as an opening `{` (`.x { /* c */`) does NOT — dart emits no
    /// second segment for those. Callers pass `true` only for the
    /// after-`}` case.
    pub(crate) fn write_inline_comment(
        &mut self,
        comment: &str,
        span: Span,
        after_closing_brace: bool,
    ) -> SassResult<()> {
        if !comment_is_emitted(comment, self.options.is_compressed()) {
            return Ok(());
        }

        self.buffer.push(b' ');
        if after_closing_brace {
            self.record_mapping(span.low());
        }
        // For inline comments, write on the same line without indentation
        let col = self
            .map
            .map_or(0, |m| m.look_up_pos(span.low()).position.column);
        let mut lines = comment.lines();

        if let Some(line) = lines.next() {
            self.buffer.extend_from_slice(line.trim_start().as_bytes());
        }

        let continuation: Vec<&str> = lines.collect();

        if !continuation.is_empty() {
            let min_indent = continuation
                .iter()
                .filter(|line| !line.trim_start().is_empty())
                .map(|line| line.len() - line.trim_start().len())
                .min()
                .unwrap_or(0);

            let base = std::cmp::min(col, min_indent);

            for line in &continuation {
                let leading = line.len() - line.trim_start().len();
                let relative = leading.saturating_sub(base);
                let output_indent = self.indentation + relative;
                write!(
                    &mut self.buffer,
                    "\n{}{}",
                    " ".repeat(output_indent),
                    line.trim_start()
                )?;
            }
        }

        Ok(())
    }

    /// Source position whose line a same-line trailing comment must match.
    fn stmt_end_pos(stmt: &CssStmt) -> Option<codemap::Pos> {
        match stmt {
            CssStmt::Style(style) => Some(style.value.span.high()),
            CssStmt::Comment(_, span) => Some(span.high()),
            _ => None,
        }
    }

    /// Source position of a block statement's closing `}`.
    fn stmt_closing_brace_pos(stmt: &CssStmt) -> Option<codemap::Pos> {
        match stmt {
            CssStmt::RuleSet {
                source_span: Some(span),
                ..
            } => Some(span.high()),
            _ => None,
        }
    }

    /// Whether the first visible statement is a comment, the only case in
    /// which a source-line comparison can change the output.
    fn first_visible_is_comment<'s>(stmts: impl IntoIterator<Item = &'s CssStmt>) -> bool {
        stmts
            .into_iter()
            .find(|c| !c.is_invisible())
            .is_some_and(|c| matches!(c, CssStmt::Comment(..)))
    }

    /// Get the source line of the closing `}` for block-level statements
    pub(crate) fn stmt_closing_brace_line(&self, stmt: &CssStmt) -> Option<usize> {
        match stmt {
            CssStmt::RuleSet {
                source_span: Some(span),
                ..
            } => Some(self.source_line(span.high())),
            _ => None,
        }
    }

    /// Get the start source line of a comment statement
    pub(crate) fn comment_start_line(&self, stmt: &CssStmt) -> Option<usize> {
        match stmt {
            CssStmt::Comment(_, span) => Some(self.source_line(span.low())),
            _ => None,
        }
    }

    /// Whether `comment` is a trailing comment for a preceding comment.
    ///
    /// Dart Sass uses the source span relationship here rather than treating
    /// every comment as a standalone statement. In particular, consecutive
    /// comments that start on the line where the previous comment ends stay
    /// on that line. This is deliberately limited to comment/comment pairs;
    /// the other trailing-comment cases have their own statement-specific
    /// handling below.
    pub(crate) fn is_trailing_comment_after_comment(
        &self,
        comment: &CssStmt,
        previous: Option<Span>,
    ) -> bool {
        if self.options.is_compressed() {
            return false;
        }

        let (CssStmt::Comment(_, comment_span), Some(previous_span)) = (comment, previous) else {
            return false;
        };

        let Some(map) = self.map else { return false };

        // Repeated imports can emit the same source comment span more than
        // once. Dart Sass treats that as a distinct node occurrence rather
        // than a trailing comment (its containment path rejects the equal
        // span), so don't splice equal/contained spans together.
        if previous_span.contains(*comment_span) {
            return false;
        }

        std::ptr::eq(
            map.find_file(comment_span.low()),
            map.find_file(previous_span.low()),
        ) && self.source_line(comment_span.low()) == self.source_line(previous_span.high())
    }

    fn write_children(
        &mut self,
        children: Vec<CssStmt>,
        opening_brace_line: Option<usize>,
    ) -> SassResult<()> {
        use std::collections::VecDeque;

        if self.options.is_compressed() {
            self.buffer.push(b'{');
        } else {
            self.buffer.extend_from_slice(b" {");
        }

        self.indentation += self.indent_width;

        let mut children: VecDeque<CssStmt> = children.into();

        // Sub-problem B: Check if first visible child is an inline comment
        // on the same source line as the opening `{`
        if !self.options.is_compressed() {
            if let Some(brace_line) = opening_brace_line {
                // Find first visible child
                let first_visible = children.iter().position(|c| !c.is_invisible());
                if let Some(idx) = first_visible {
                    if let Some(comment_line) = self.comment_start_line(&children[idx]) {
                        if comment_line == brace_line {
                            if let CssStmt::Comment(ref comment, span) = children[idx] {
                                let comment = comment.clone();
                                self.write_inline_comment(&comment, span, false)?;
                                children.remove(idx);
                            }
                        }
                    }
                }
            }
        }

        if !self.options.is_compressed() {
            self.buffer.push(b'\n');
        }

        while let Some(child) = children.pop_front() {
            let needs_semicolon = Self::requires_semicolon(&child);
            let end_pos = Self::stmt_end_pos(&child);
            let closing_brace_pos = Self::stmt_closing_brace_pos(&child);
            let previous_comment_span = match &child {
                CssStmt::Comment(_, span) => Some(*span),
                _ => None,
            };
            let is_last = children.is_empty();
            let did_write = self.visit_stmt(child)?;

            if !did_write {
                continue;
            }

            if needs_semicolon {
                if is_last && self.options.is_compressed() {
                    // skip trailing semicolon in compressed mode
                } else {
                    self.buffer.push(b';');
                }
            }

            if !self.options.is_compressed() {
                // Sub-problem A: If we just wrote a Style and the next visible child
                // is a Comment on the same source line, write it inline
                let next_is_comment = Self::first_visible_is_comment(children.iter());
                // Only a statement with a semicolon can take the comment inline here.
                // Consecutive comments are handled by the check below.
                let end_line = if next_is_comment && needs_semicolon {
                    end_pos.map(|pos| self.source_line(pos))
                } else {
                    None
                };
                let closing_brace_line = if next_is_comment {
                    closing_brace_pos.map(|pos| self.source_line(pos))
                } else {
                    None
                };
                if let Some(style_end_line) = end_line {
                    let next_visible = children.iter().position(|c| !c.is_invisible());
                    if let Some(idx) = next_visible {
                        if let Some(comment_line) = self.comment_start_line(&children[idx]) {
                            if comment_line == style_end_line {
                                if let CssStmt::Comment(ref comment, span) = children[idx] {
                                    let comment = comment.clone();
                                    self.write_inline_comment(&comment, span, false)?;
                                    children.remove(idx);
                                }
                            }
                        }
                    }
                }

                // Consecutive comments on one source line are also trailing
                // comments in dart-sass. They don't have a semicolon to trigger
                // the style-specific case above.
                if !needs_semicolon {
                    let next_visible = children.iter().position(|c| !c.is_invisible());
                    if let Some(idx) = next_visible {
                        if self.is_trailing_comment_after_comment(
                            &children[idx],
                            previous_comment_span,
                        ) {
                            if let CssStmt::Comment(ref comment, span) = children[idx] {
                                let comment = comment.clone();
                                self.write_inline_comment(&comment, span, false)?;
                                children.remove(idx);
                            }
                        }
                    }
                }

                // Sub-problem C: If we just wrote a block with closing `}` and the next
                // visible child is a Comment on the same source line, write it inline
                if let Some(brace_line) = closing_brace_line {
                    let next_visible = children.iter().position(|c| !c.is_invisible());
                    if let Some(idx) = next_visible {
                        if let Some(comment_line) = self.comment_start_line(&children[idx]) {
                            if comment_line == brace_line {
                                if let CssStmt::Comment(ref comment, span) = children[idx] {
                                    let comment = comment.clone();
                                    self.write_inline_comment(&comment, span, true)?;
                                    children.remove(idx);
                                }
                            }
                        }
                    }
                }
            }

            self.write_optional_newline();
        }

        // In compressed mode, remove trailing semicolons before closing brace
        if self.options.is_compressed() {
            while self.buffer.last() == Some(&b';') {
                self.buffer.pop();
            }
        }

        self.indentation -= self.indent_width;

        if self.options.is_compressed() {
            self.buffer.push(b'}');
        } else {
            self.write_indentation();
            self.buffer.extend_from_slice(b"}");
        }

        Ok(())
    }

    fn write_optional_space(&mut self) {
        if !self.options.is_compressed() {
            self.buffer.push(b' ');
        }
    }

    fn write_optional_newline(&mut self) {
        if !self.options.is_compressed() {
            self.buffer.push(b'\n');
        }
    }

    fn write_supports_rule(&mut self, supports_rule: SupportsRule) -> SassResult<()> {
        self.write_indentation();
        if let Some(span) = supports_rule.at_rule_span {
            self.record_mapping(span.low());
        }
        self.buffer.extend_from_slice(b"@supports");

        if !supports_rule.params.is_empty() {
            self.buffer.push(b' ');
            self.buffer
                .extend_from_slice(supports_rule.params.as_bytes());
        }

        self.write_children(supports_rule.body, None)?;

        Ok(())
    }

    /// Returns whether or not text was written
    fn visit_stmt(&mut self, stmt: CssStmt) -> SassResult<bool> {
        if stmt.is_invisible() {
            return Ok(false);
        }

        match stmt {
            CssStmt::RuleSet { selector, body, .. } => {
                self.write_indentation();
                let sel_list = selector.as_selector_list();
                let brace_line = (!self.options.is_compressed()
                    && Self::first_visible_is_comment(&body))
                .then(|| self.source_line(sel_list.span.high()));
                self.record_mapping(sel_list.span.low());
                self.write_top_level_selector_list(&sel_list);

                // Comment-only body on same line as `{`: render single-line (issue_894)
                if !self.options.is_compressed()
                    && !body.is_empty()
                    && body.iter().all(|s| matches!(s, CssStmt::Comment(..)))
                {
                    if let Some(bl) = brace_line {
                        let all_on_brace_line =
                            body.iter().all(|s| self.comment_start_line(s) == Some(bl));
                        if all_on_brace_line {
                            self.buffer.extend_from_slice(b" { ");
                            for stmt in body {
                                self.visit_stmt(stmt)?;
                            }
                            self.buffer.extend_from_slice(b" }");
                            return Ok(true);
                        }
                    }
                }

                self.write_children(body, brace_line)?;
            }
            CssStmt::Media(media_rule, ..) => {
                self.write_indentation();
                if let Some(span) = media_rule.at_rule_span {
                    self.record_mapping(span.low());
                }
                self.buffer.extend_from_slice(b"@media ");

                if let Some((last, rest)) = media_rule.query.split_last() {
                    for query in rest {
                        self.write_media_query(query);

                        self.buffer.push(b',');

                        self.write_optional_space();
                    }

                    self.write_media_query(last);
                }

                let brace_line = if !self.options.is_compressed()
                    && Self::first_visible_is_comment(&media_rule.body)
                {
                    media_rule
                        .query_span
                        .map(|span| self.source_line(span.high()))
                } else {
                    None
                };
                self.write_children(media_rule.body, brace_line)?;
            }
            CssStmt::UnknownAtRule(unknown_at_rule, ..) => {
                self.write_indentation();
                if let Some(span) = unknown_at_rule.at_rule_span {
                    self.record_mapping(span.low());
                }
                self.buffer.push(b'@');
                self.buffer
                    .extend_from_slice(unknown_at_rule.name.as_bytes());

                if !unknown_at_rule.params.is_empty() {
                    self.buffer.push(b' ');
                    if unknown_at_rule.params.contains('\n') {
                        // Multi-line params: preserve line structure
                        self.buffer
                            .extend_from_slice(unknown_at_rule.params.as_bytes());
                    } else {
                        self.buffer.extend_from_slice(
                            normalize_whitespace(&unknown_at_rule.params).as_bytes(),
                        );
                    }
                }

                if !unknown_at_rule.has_body {
                    debug_assert!(unknown_at_rule.body.is_empty());
                    return Ok(true);
                } else if unknown_at_rule.body.iter().all(CssStmt::is_invisible) {
                    self.buffer.extend_from_slice(b" {}");
                    return Ok(true);
                } else if unknown_at_rule
                    .body
                    .iter()
                    .all(|s| matches!(s, CssStmt::Comment(..)))
                {
                    // Comment-only body renders on a single line
                    self.buffer.extend_from_slice(b" { ");
                    for stmt in unknown_at_rule.body {
                        self.visit_stmt(stmt)?;
                    }
                    self.buffer.extend_from_slice(b" }");
                    return Ok(true);
                }

                self.write_children(unknown_at_rule.body, None)?;
            }
            CssStmt::Style(style) => self.write_style(style)?,
            CssStmt::Comment(comment, span) => self.write_comment(&comment, span)?,
            CssStmt::KeyframesRuleSet(keyframes_rule_set) => {
                self.write_indentation();
                if let Some(span) = keyframes_rule_set.selector_span {
                    self.record_mapping(span.low());
                }
                for (i, selector) in keyframes_rule_set.selector.into_iter().enumerate() {
                    if i > 0 {
                        self.buffer.extend_from_slice(b", ");
                    }
                    write!(&mut self.buffer, "{selector}")?;
                }

                self.write_children(keyframes_rule_set.body, None)?;
            }
            CssStmt::Import(import, modifier, span) => {
                self.write_import(&import, modifier, span)?
            }
            CssStmt::Supports(supports_rule, _) => self.write_supports_rule(supports_rule)?,
        }

        Ok(true)
    }
}

/// Returns true for Unicode Private Use Area characters, which should be
/// hex-escaped in CSS strings to avoid invisible/empty rendering.
fn is_private_use(c: char) -> bool {
    let cp = c as u32;
    // BMP Private Use Area
    (0xE000..=0xF8FF).contains(&cp)
    // Supplementary Private Use Areas
    || (0xF0000..=0xFFFFD).contains(&cp)
    || (0x100000..=0x10FFFD).contains(&cp)
}

/// Write a CSS hex escape like `\e600` with a trailing space if the next
/// character is a hex digit, space, or tab.
fn write_hex_escape(buffer: &mut Vec<u8>, code_point: u32, next: Option<char>) {
    buffer.push(b'\\');
    let hex = format!("{code_point:x}");
    buffer.extend_from_slice(hex.as_bytes());

    if let Some(next_ch) = next {
        if next_ch.is_ascii_hexdigit() || next_ch == ' ' || next_ch == '\t' {
            buffer.push(b' ');
        }
    }
}

/// Collapse runs of spaces/tabs to single spaces on each line,
/// while preserving newlines and whitespace inside quoted strings.
fn normalize_whitespace(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut in_quote: Option<char> = None;
    let mut last_was_space = false;

    for c in s.chars() {
        match in_quote {
            Some(q) => {
                result.push(c);
                if c == q {
                    in_quote = None;
                }
            }
            None => {
                if c == '"' || c == '\'' {
                    in_quote = Some(c);
                    result.push(c);
                    last_was_space = false;
                } else if c == ' ' || c == '\t' {
                    if !last_was_space {
                        result.push(' ');
                        last_was_space = true;
                    }
                } else {
                    result.push(c);
                    last_was_space = false;
                }
            }
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use codemap::CodeMap;

    use super::*;
    use crate::ast::{KeyframesRuleSet, MediaRule, UnknownAtRule};

    #[test]
    fn unquoted_append_matches_owned_unquote() {
        use std::rc::Rc;
        let span = CodeMap::new().add_file("test".into(), "".into()).span;
        let quoted = |s: &str| Value::String(s.into(), QuoteKind::Quoted);
        let list = |items| Value::List(Rc::new(items), ListSeparator::Comma, Brackets::None);
        let args = ArgList::new(
            vec![quoted("arg")],
            Default::default(),
            Default::default(),
            ListSeparator::Space,
        );
        let value = list(vec![
            list(vec![quoted(""), Value::Null]),
            list(vec![quoted("one"), quoted(""), quoted("two")]),
            Value::ArgList(args),
        ]);
        let mut text = SassText::default();
        text.push_str("prefix ");
        text.push_unquoted(&value, span).unwrap();
        text.push_str(" / ");
        text.push_value(&value, span).unwrap();
        let unquoted = value.clone().unquote().to_sass_text(span).unwrap();
        let original = value.to_sass_text(span).unwrap();
        assert_eq!(text.finish(), format!("prefix {unquoted} / {original}"));
    }

    fn comments(text: &str, n: usize) -> Vec<CssStmt> {
        let mut map = CodeMap::new();
        let span = map.add_file("test".into(), text.into()).span;
        (0..n)
            .map(|_| CssStmt::Comment(text.into(), span))
            .collect()
    }

    fn supports(body: Vec<CssStmt>) -> CssStmt {
        CssStmt::Supports(
            SupportsRule {
                params: String::new(),
                body,
                at_rule_span: None,
            },
            false,
        )
    }

    fn unknown(body: Vec<CssStmt>) -> CssStmt {
        CssStmt::UnknownAtRule(
            UnknownAtRule {
                name: "foo".into(),
                params: String::new(),
                body,
                has_body: true,
                at_rule_span: None,
            },
            false,
        )
    }

    #[test]
    fn counts_statements_in_every_body() {
        let media = CssStmt::Media(
            MediaRule {
                query: Vec::new(),
                body: comments("/* c */", 2),
                query_span: None,
                at_rule_span: None,
            },
            false,
        );
        let keyframes = CssStmt::KeyframesRuleSet(KeyframesRuleSet {
            selector: Vec::new(),
            body: comments("/* c */", 1),
            selector_span: None,
        });
        let mut stmts = vec![supports(vec![media, unknown(vec![keyframes])])];
        stmts.extend(comments("/* c */", 1));

        // supports, media, 2 comments, unknown, keyframes, comment, comment
        assert_eq!(count_stmts(&stmts, false), 8);
    }

    #[test]
    fn skips_comments_the_serializer_strips() {
        // Compressed output strips ordinary comments. Their container still
        // counts; `finish` releases the spare capacity if it emits nothing.
        let stripped = vec![supports(comments("/* c */", 3))];
        assert_eq!(count_stmts(&stripped, false), 4);
        assert_eq!(count_stmts(&stripped, true), 1);

        // `/*!` comments survive compression.
        assert_eq!(count_stmts(&comments("/*! c */", 3), true), 3);

        // Source-map URL comments are stripped in every style.
        let source_map = comments("/*# sourceMappingURL=a.map */", 2);
        assert_eq!(count_stmts(&source_map, false), 0);

        assert_eq!(count_stmts(&[unknown(Vec::new())], true), 1);
    }

    #[test]
    fn output_capacity_scales_with_statements_within_bounds() {
        let kept = |n| comments("/*! c */", n);
        assert_eq!(Serializer::output_capacity(&[], false), 4 * 1024);
        assert_eq!(Serializer::output_capacity(&kept(10), false), 4 * 1024);
        assert_eq!(Serializer::output_capacity(&kept(1_000), false), 52_000);
        assert_eq!(Serializer::output_capacity(&kept(1_000), true), 48_000);
        assert_eq!(
            Serializer::output_capacity(&kept(100_000), false),
            4 * 1024 * 1024
        );
        assert_eq!(
            Serializer::output_capacity(&comments("/* c */", 100_000), true),
            4 * 1024
        );
    }
}
