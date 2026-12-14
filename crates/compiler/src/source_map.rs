//! Source Map v3 encoder used by the `from_string_with_source_map` /
//! `from_path_with_source_map` prototype (Plan 013 design spike, wired up in
//! Plan 062). Hand-rolled rather than pulling in a dependency: the VLQ
//! alphabet is ~70 lines total and this repo is deliberately dep-skeptical
//! (see `Cargo.toml`).

use std::{path::PathBuf, sync::Arc};

const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// A single (generated position -> source position) mapping, gathered while
/// the serializer writes CSS. Line/column are both 0-indexed, matching both
/// `codemap::LineCol` and the Source Map v3 spec.
#[derive(Debug, Clone)]
pub(crate) struct RawMapping {
    pub dst_line: usize,
    pub dst_col: usize,
    /// Index into the `sources` array this mapping was built from.
    pub src_file_idx: usize,
    pub src_line: usize,
    pub src_col: usize,
}

/// Computes `pos`'s column on line `line` of `file` in UTF-16 code units,
/// matching the Source Map v3 spec (and dart-sass/JS tooling in general).
/// `codemap::File::find_line_col` (used by `CodeMap::look_up_pos`) instead
/// counts Unicode scalar values (`str::chars().count()`), which undercounts
/// by one per supplementary-plane character (e.g. an emoji) — verified
/// against dart-sass with a fixture where a preceding emoji shifts a same-line
/// mapping's column by 2, not 1 (see `crates/lib/tests/cli_source_map.rs`).
/// Built entirely from `codemap`'s public API (`File::line_span`/
/// `File::source_slice`), so this needs no patch to the pinned dependency.
///
/// Superseded on the hot path by [`Utf16ColumnIndex`] (Plan 154): this scans
/// the line's text prefix on every call, which makes mapped compilation
/// quadratic in the number of mapped positions on one long source line.
/// Kept as the reference implementation `Utf16ColumnIndex`'s unit tests
/// check every boundary against.
#[cfg(test)]
fn utf16_column(file: &codemap::File, line: usize, pos: codemap::Pos) -> usize {
    let line_span = file.line_span(line);
    let byte_col = (pos - line_span.low()) as usize;
    let line_text = file.source_slice(line_span);
    line_text[..byte_col].encode_utf16().count()
}

/// A maps-only, per-file UTF-16 column lookup that avoids rescanning a
/// source line's text for every mapped position on it (Plan 154).
///
/// `codemap::File::find_line_col`'s column is a prefix `chars().count()`
/// scan (Unicode scalar values, which [`utf16_column`] then corrects to
/// UTF-16 code units by re-scanning the same prefix with `encode_utf16`).
/// Doing either scan once per mapping makes a stylesheet with many mapped
/// positions on one long line quadratic in that line's mapping count.
///
/// Instead, this indexes only the file's non-ASCII characters once (a
/// single linear pass over the whole file, built lazily on first use per
/// file), each contributing a `(byte length in UTF-8) - (length in UTF-16
/// code units)` correction: 1 or 2 for a 2- or 3-byte BMP character (1
/// UTF-16 unit), 2 for a 4-byte supplementary-plane character (a UTF-16
/// surrogate pair, 2 units). A position's UTF-16 column is then its byte
/// column minus the *change* in cumulative correction between the line's
/// start and the position itself — found by binary search over the sparse
/// correction table rather than a full rescan. An ASCII-only file builds an
/// empty table, making every lookup an immediate `0` before the binary
/// search even runs.
#[derive(Debug, Default)]
pub(crate) struct Utf16ColumnIndex {
    /// `(end_pos, cumulative_correction)` for each non-ASCII character in
    /// the file, sorted by `end_pos` (each character's byte offset
    /// immediately after itself) since characters are visited in source
    /// order. `cumulative_correction` is the running total of
    /// `utf8_len - utf16_len` for every non-ASCII character up to and
    /// including this one. `usize`, not `u32`, to stay correct against
    /// `codemap::Pos`/file-length arithmetic (`u64`/`usize`) without an
    /// overflow ceiling of its own; the tuple's alignment is already
    /// dictated by `codemap::Pos`, so a narrower second field would not
    /// shrink it anyway.
    corrections: Vec<(codemap::Pos, usize)>,
}

impl Utf16ColumnIndex {
    pub(crate) fn build(file: &codemap::File) -> Self {
        let mut corrections = Vec::new();
        let mut cumulative: usize = 0;
        let mut pos = file.span.low();

        for ch in file.source().chars() {
            let utf8_len = ch.len_utf8() as u64;
            pos = pos + utf8_len;

            if utf8_len > 1 {
                let utf16_len = ch.len_utf16() as u64;
                cumulative += (utf8_len - utf16_len) as usize;
                corrections.push((pos, cumulative));
            }
        }

        Self { corrections }
    }

    /// Cumulative correction for every non-ASCII character strictly before
    /// `pos` (i.e. whose `end_pos <= pos`); `0` before the file's first
    /// non-ASCII character, or throughout an ASCII-only file.
    fn correction_at(&self, pos: codemap::Pos) -> usize {
        if self.corrections.is_empty() {
            // The overwhelmingly common case (every ASCII source file):
            // skip the binary search entirely.
            return 0;
        }

        match self.corrections.binary_search_by(|(end, _)| end.cmp(&pos)) {
            Ok(i) => self.corrections[i].1,
            Err(0) => 0,
            Err(i) => self.corrections[i - 1].1,
        }
    }

    /// UTF-16 column of `pos`, given `line_low` (the start of `pos`'s
    /// line — `file.line_span(line).low()`). Matches [`utf16_column`]
    /// exactly (see that function's unit tests), without rescanning the
    /// line's text.
    pub(crate) fn column_for(&self, line_low: codemap::Pos, pos: codemap::Pos) -> usize {
        let byte_col = (pos - line_low) as usize;
        let correction = self.correction_at(pos) - self.correction_at(line_low);
        byte_col - correction
    }
}

/// Encode a single signed value as Base64 VLQ, appending to `out`.
fn encode_vlq(value: i64, out: &mut String) {
    // Sign lives in the low bit of the first quintet; the magnitude fills the
    // rest, least-significant quintet first.
    let mut num = if value < 0 {
        ((-value) as u64) << 1 | 1
    } else {
        (value as u64) << 1
    };

    loop {
        let mut digit = (num & 0b1_1111) as u8;
        num >>= 5;
        if num > 0 {
            digit |= 0b10_0000;
        }
        out.push(BASE64_ALPHABET[digit as usize] as char);
        if num == 0 {
            break;
        }
    }
}

/// A built Source Map v3 document, prior to any CLI-level `sources` URL
/// rewriting (`--source-map-urls=absolute`) or `file`/`sourcesContent`
/// decoration. `sources` and `sources_content` are `pub` and index-parallel
/// (same length, same order) so a downstream crate (the CLI) can rewrite
/// `sources` in place — e.g. to absolute `file://` URLs, or a path relative
/// to the output `.map` file's directory — without needing any accessor
/// beyond direct field access.
#[derive(Debug, Clone)]
pub struct SourceMapData {
    /// Deduplicated, first-appearance-ordered source file names/URLs.
    pub sources: Vec<String>,
    /// Source file handles, parallel to `sources`. Kept as cheap `Arc`
    /// clones rather than owned text so a maps-on-but-not-embedded compile
    /// never deep-copies file contents; `to_json` reads `.source()` (a
    /// borrow, no clone) only when `embed_sources` is true.
    pub sources_content: Vec<Arc<codemap::File>>,
    /// The full set of files loaded during this compile via `@use`/
    /// `@forward`/`@import` (plus the entry file itself), deduplicated and
    /// sorted for a deterministic order. Unlike `sources`, this is *not*
    /// limited to files that contributed an emitted CSS mapping -- e.g. a
    /// `@use`d partial containing only variables never appears in `sources`
    /// but does appear here. Intended for precise dependency tracking (e.g.
    /// `--watch`), not for anything source-map-spec-shaped.
    pub loaded_files: Vec<PathBuf>,
    /// Pre-encoded VLQ `mappings` string. Computed once at construction time
    /// since it depends only on the numeric fields of each `RawMapping`
    /// (line/column/file-index deltas), never on the string contents of
    /// `sources`, so rewriting `sources` afterward cannot invalidate it.
    encoded_mappings: String,
}

impl SourceMapData {
    pub(crate) fn new(
        mappings: &[RawMapping],
        sources: Vec<String>,
        sources_content: Vec<Arc<codemap::File>>,
        loaded_files: Vec<PathBuf>,
    ) -> Self {
        Self {
            sources,
            sources_content,
            loaded_files,
            encoded_mappings: encode_mappings(mappings),
        }
    }

    /// Serialize to a Source Map v3 JSON document.
    ///
    /// `file` is the CLI's output-file-name field; pass `None` to omit it
    /// entirely, matching the JS API's `sourceMap` object (which never has a
    /// `file` key — confirmed via `sass.compileString(..., {sourceMap:
    /// true})`). `embed_sources` toggles whether `sourcesContent` is
    /// emitted (`--embed-sources` / the JS API's `sourceMapIncludeSources`).
    #[must_use]
    pub fn to_json(&self, file: Option<&str>, embed_sources: bool) -> String {
        let mut sources_json = String::from("[");
        for (idx, source) in self.sources.iter().enumerate() {
            if idx > 0 {
                sources_json.push(',');
            }
            sources_json.push('"');
            json_escape_into(source, &mut sources_json);
            sources_json.push('"');
        }
        sources_json.push(']');

        let mut out = format!(
            "{{\"version\":3,\"sourceRoot\":\"\",\"sources\":{sources_json},\"names\":[],\"mappings\":\"{}\"",
            self.encoded_mappings
        );

        if let Some(file) = file {
            out.push_str(",\"file\":\"");
            json_escape_into(file, &mut out);
            out.push('"');
        }

        if embed_sources {
            out.push_str(",\"sourcesContent\":[");
            for (idx, content) in self.sources_content.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                out.push('"');
                json_escape_into(content.source(), &mut out);
                out.push('"');
            }
            out.push(']');
        }

        out.push('}');
        out
    }

    #[cfg(feature = "json-value")]
    /// Build a Source Map v3 JSON value without serializing to an intermediate
    /// string. The field selection matches [`Self::to_json`].
    #[must_use]
    pub fn to_json_value(&self, file: Option<&str>, embed_sources: bool) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert("version".to_owned(), serde_json::Value::from(3));
        map.insert("sourceRoot".to_owned(), serde_json::Value::from(""));
        map.insert(
            "sources".to_owned(),
            serde_json::Value::Array(
                self.sources
                    .iter()
                    .cloned()
                    .map(serde_json::Value::from)
                    .collect(),
            ),
        );
        map.insert("names".to_owned(), serde_json::Value::Array(Vec::new()));
        map.insert(
            "mappings".to_owned(),
            serde_json::Value::from(self.encoded_mappings.clone()),
        );

        if let Some(file) = file {
            map.insert("file".to_owned(), serde_json::Value::from(file));
        }

        if embed_sources {
            map.insert(
                "sourcesContent".to_owned(),
                serde_json::Value::Array(
                    self.sources_content
                        .iter()
                        .map(|content| serde_json::Value::from(content.source().to_owned()))
                        .collect(),
                ),
            );
        }

        serde_json::Value::Object(map)
    }
}

/// Percent-encode `input` the way JavaScript's `encodeURI` does (verified
/// byte-for-byte against `sass.compileString(..., {sourceMap: true})`'s
/// `data:` URL sources entry for stdin-style input, including a fixture
/// with `"`, `%`, `<`, `>`, `` ` ``, and other punctuation). Unlike
/// `encodeURIComponent`, this preserves URI-reserved characters
/// (`;,/?:@&=+$#`) and the unreserved set (`A-Za-z0-9-_.!~*'()`) unescaped;
/// everything else (including space, `{`, `}`, and all non-ASCII bytes) is
/// percent-encoded.
pub fn encode_uri(input: &str) -> String {
    const UNESCAPED: &[u8] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_.!~*'();,/?:@&=+$#";

    const HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";

    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if UNESCAPED.contains(&byte) {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(HEX_DIGITS[(byte >> 4) as usize] as char);
            out.push(HEX_DIGITS[(byte & 0xF) as usize] as char);
        }
    }
    out
}

/// Builds the `data:` URL dart-sass uses as the `sources` entry for
/// string-only input with no real file path (stdin, or the JS API's
/// `compileString` without a `url` option).
pub(crate) fn stdin_data_url(input: &str) -> String {
    format!("data:;charset=utf-8,{}", encode_uri(input))
}

fn json_escape_into(input: &str, out: &mut String) {
    for c in input.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
}

fn encode_mappings(mappings: &[RawMapping]) -> String {
    let mut out = String::new();

    if mappings.is_empty() {
        return out;
    }

    let last_line = mappings.iter().map(|m| m.dst_line).max().unwrap_or(0);

    // Running state for the three source-side fields; per spec these are
    // cumulative across the *entire* mappings string, not reset per line.
    // `dst_col`, by contrast, resets to 0 at the start of every generated line.
    let mut prev_src_file_idx: i64 = 0;
    let mut prev_src_line: i64 = 0;
    let mut prev_src_col: i64 = 0;

    let mut cursor = 0;
    for line in 0..=last_line {
        if line > 0 {
            out.push(';');
        }

        let mut prev_dst_col: i64 = 0;
        let mut first_on_line = true;

        while cursor < mappings.len() && mappings[cursor].dst_line == line {
            let m = &mappings[cursor];

            if !first_on_line {
                out.push(',');
            }
            first_on_line = false;

            encode_vlq(m.dst_col as i64 - prev_dst_col, &mut out);
            encode_vlq(m.src_file_idx as i64 - prev_src_file_idx, &mut out);
            encode_vlq(m.src_line as i64 - prev_src_line, &mut out);
            encode_vlq(m.src_col as i64 - prev_src_col, &mut out);

            prev_dst_col = m.dst_col as i64;
            prev_src_file_idx = m.src_file_idx as i64;
            prev_src_line = m.src_line as i64;
            prev_src_col = m.src_col as i64;

            cursor += 1;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vlq_matches_dart_sass_first_mapping() {
        // dart-sass encodes a (0,0,0,0) mapping as "AAAA" (observed via
        // `npx sass@1.97.3 in.scss out.css` on `a {\n  b: c;\n}\n`).
        let mut out = String::new();
        encode_vlq(0, &mut out);
        encode_vlq(0, &mut out);
        encode_vlq(0, &mut out);
        encode_vlq(0, &mut out);
        assert_eq!(out, "AAAA");
    }

    #[test]
    fn vlq_matches_dart_sass_second_mapping() {
        // Same fixture's second mapping ("EACE"): dst_col +2, file +0,
        // src_line +1, src_col +2.
        let mut out = String::new();
        encode_vlq(2, &mut out);
        encode_vlq(0, &mut out);
        encode_vlq(1, &mut out);
        encode_vlq(2, &mut out);
        assert_eq!(out, "EACE");
    }

    #[test]
    fn vlq_negative_value() {
        // From the two-file fixture's third group ("ACCF"): last field is -2.
        let mut out = String::new();
        encode_vlq(-2, &mut out);
        assert_eq!(out, "F");
    }

    #[test]
    fn encode_uri_matches_dart_sass_stdin_data_url() {
        // `echo 'a { b: c; }' | sass --stdin` (dart-sass 1.97.3, verified via
        // the JS API `compileString('a { b: c; }\n', {sourceMap: true})`)
        // produces this exact `sources` entry.
        assert_eq!(
            stdin_data_url("a { b: c; }\n"),
            "data:;charset=utf-8,a%20%7B%20b:%20c;%20%7D%0A"
        );
    }

    #[test]
    fn encode_uri_preserves_reserved_punctuation() {
        // Verified against `encodeURI` in Node, itself verified byte-for-byte
        // against dart-sass's data: URL for a fixture containing this exact
        // punctuation mix (see docs/design/source-maps.md probe notes).
        let src = "/* \"x\" %b <c> = hi?/\\|^`~@!$&()*+,;:='\t */\na{b:c}";
        assert_eq!(
            encode_uri(src),
            "/*%20%22x%22%20%25b%20%3Cc%3E%20=%20hi?/%5C%7C%5E%60~@!$&()*+,;:='%09%20*/%0Aa%7Bb:c%7D"
        );
    }

    #[test]
    fn json_escape_escapes_control_characters() {
        let mut out = String::new();
        json_escape_into("a\nb\tc\rd", &mut out);
        assert_eq!(out, "a\\nb\\tc\\rd");
    }

    fn test_file(name: &str, source: &str) -> Arc<codemap::File> {
        codemap::CodeMap::new().add_file(name.to_owned(), source.to_owned())
    }

    #[test]
    fn to_json_omits_file_when_none() {
        let data = SourceMapData::new(
            &[],
            vec!["stdin".to_owned()],
            vec![test_file("stdin", "")],
            vec![],
        );
        let json = data.to_json(None, false);
        assert!(!json.contains("\"file\""), "got: {json}");
    }

    #[test]
    fn to_json_includes_file_when_given() {
        let data = SourceMapData::new(
            &[],
            vec!["stdin".to_owned()],
            vec![test_file("stdin", "")],
            vec![],
        );
        let json = data.to_json(Some("out.css"), false);
        assert!(json.contains("\"file\":\"out.css\""), "got: {json}");
    }

    #[test]
    fn to_json_embeds_sources_content_only_when_requested() {
        let data = SourceMapData::new(
            &[],
            vec!["in.scss".to_owned()],
            vec![test_file("in.scss", "a { b: c; }")],
            vec![],
        );
        assert!(!data.to_json(None, false).contains("sourcesContent"));
        let embedded = data.to_json(None, true);
        assert!(embedded.contains("\"sourcesContent\":[\"a { b: c; }\"]"));
    }

    #[cfg(feature = "json-value")]
    #[test]
    fn to_json_value_matches_json_serialization() {
        let data = SourceMapData::new(
            &[],
            vec!["in.scss".to_owned()],
            vec![test_file("in.scss", "a { b: c; }")],
            vec![],
        );
        let serialized: serde_json::Value =
            serde_json::from_str(&data.to_json(None, true)).unwrap();
        assert_eq!(data.to_json_value(None, true), serialized);
    }

    // ---- Utf16ColumnIndex vs. the utf16_column reference scan (Plan 154) ----

    /// Every valid char-boundary position on `line` of `file`, as absolute
    /// `codemap::Pos` values: `0..=line_text.len()` (inclusive of the line's
    /// end boundary, which exercises the EOF/end-of-line edge for the last
    /// line of a file with no trailing newline).
    fn char_boundary_positions(file: &codemap::File, line: usize) -> Vec<codemap::Pos> {
        let line_span = file.line_span(line);
        let line_text = file.source_slice(line_span);
        let mut positions: Vec<codemap::Pos> = line_text
            .char_indices()
            .map(|(byte_off, _)| line_span.low() + byte_off as u64)
            .collect();
        positions.push(line_span.low() + line_text.len() as u64);
        positions
    }

    /// Asserts `Utf16ColumnIndex::column_for` matches the `utf16_column`
    /// reference scan at every char boundary of every line of `file`,
    /// queried in a scrambled (non-monotonic) order — the index must not
    /// depend on being queried front-to-back.
    fn assert_index_matches_reference(file: &Arc<codemap::File>) {
        let index = Utf16ColumnIndex::build(file);

        let mut cases = Vec::new();
        for line in 0..file.num_lines() {
            let line_low = file.line_span(line).low();
            for pos in char_boundary_positions(file, line) {
                cases.push((line, line_low, pos));
            }
        }

        // Scramble: reverse, then interleave from both ends. A purely
        // forward or purely backward order could accidentally pass even a
        // buggy incremental implementation; this can't.
        let mut scrambled = Vec::with_capacity(cases.len());
        let (mut lo, mut hi) = (0, cases.len());
        while lo < hi {
            hi -= 1;
            scrambled.push(cases[hi]);
            if lo < hi {
                scrambled.push(cases[lo]);
                lo += 1;
            }
        }

        for (line, line_low, pos) in scrambled {
            let expected = utf16_column(file, line, pos);
            let actual = index.column_for(line_low, pos);
            assert_eq!(
                actual,
                expected,
                "column_for mismatch at line {line}, pos {pos:?} (file {:?})",
                file.name()
            );
        }
    }

    #[test]
    fn utf16_index_matches_reference_ascii_only() {
        let file = test_file("in.scss", "a {\n  b: c;\n}\n.d {\n  e: fghij;\n}\n");
        assert_index_matches_reference(&file);
        // Bounded-by-non-ASCII-size guarantee: an ASCII-only file builds an
        // empty correction table, so every lookup is an immediate `None`.
        assert!(Utf16ColumnIndex::build(&file).corrections.is_empty());
    }

    #[test]
    fn utf16_index_matches_reference_mixed_unicode() {
        // Mixes 2-byte BMP (é), 3-byte BMP (汉), and 4-byte supplementary
        // (emoji, a UTF-16 surrogate pair) characters, some adjacent to each
        // other and some at line start/end, across multiple lines.
        let file = test_file(
            "in.scss",
            "a {\n  content: \"r\u{00e9}sum\u{00e9}\u{6c49}\u{1F600}\";\n}\n\u{1F600}\u{00e9}.b {\n  c: d;\n}\n",
        );
        assert_index_matches_reference(&file);
        assert!(!Utf16ColumnIndex::build(&file).corrections.is_empty());
    }

    #[test]
    fn utf16_index_matches_reference_crlf() {
        let file = test_file(
            "in.scss",
            "a {\r\n  content: \"r\u{00e9}sum\u{00e9}\";\r\n}\r\n",
        );
        assert_index_matches_reference(&file);
    }

    #[test]
    fn utf16_index_matches_reference_no_trailing_newline() {
        let file = test_file("in.scss", "a {\n  content: \"r\u{00e9}sum\u{00e9}\";\n}");
        assert_index_matches_reference(&file);
    }

    #[test]
    fn utf16_index_reused_across_repeated_and_backwards_queries() {
        // Simulates `record_mapping` revisiting the same file's index for
        // out-of-order positions (e.g. non-monotonic provenance mappings):
        // the SAME `Utf16ColumnIndex` instance, queried many times in a
        // scrambled order, must keep matching the reference on every call.
        let file = test_file(
            "in.scss",
            "\u{1F600}a { b: c; }\n.d\u{00e9} { e: f\u{1F600}g; }\n",
        );
        let index = Utf16ColumnIndex::build(&file);

        let line0_low = file.line_span(0).low();
        let line1_low = file.line_span(1).low();
        let line0_end = char_boundary_positions(&file, 0);
        let line1_end = char_boundary_positions(&file, 1);

        // Query line 1 positions, then line 0, then line 1 again, then line
        // 0 again -- deliberately non-monotonic and repeated.
        for round in [1, 0, 1, 0] {
            let (line_low, positions) = if round == 0 {
                (line0_low, &line0_end)
            } else {
                (line1_low, &line1_end)
            };
            for &pos in positions {
                let line = if round == 0 { 0 } else { 1 };
                assert_eq!(
                    index.column_for(line_low, pos),
                    utf16_column(&file, line, pos),
                    "mismatch on round for line {line}, pos {pos:?}"
                );
            }
        }
    }
}
