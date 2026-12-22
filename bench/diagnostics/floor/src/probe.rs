//! Does only the work a compile seems unable to skip, as fast as we know how,
//! on one thread. It compiles nothing. See README.md for what the time means.
//!
//!     probe <runs> <list of source files> <CSS file> <distinct calls> <distinct expressions>
//!
//! Prints one CSV line per run, in nanoseconds: checking UTF-8, finding tokens,
//! looking up and storing one result per call and expression, writing the CSS,
//! all of these together, and reading the files (not part of the total). The last
//! column is the instructions of the four parts. Counts go to stderr.

mod counters;

use std::{collections::HashMap, fs::File, hint::black_box, io::Read, time::Instant};

/// Bytes past the end of every buffer, so that a block can be read or written
/// whole.
const SLACK: usize = 128;

/// A source file followed by [`SLACK`] spaces.
struct Source {
    bytes: Vec<u8>,
    len: usize,
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-' || byte >= 0x80
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// The token rule, spelled out. A token is a run of letters, digits, `-`, `_`
/// and non-ASCII bytes, or a whole string, or any other single byte. Spaces
/// and comments separate tokens. Used to check [`find_tokens`].
fn find_tokens_simply(source: &Source, tokens: &mut Vec<u32>) {
    let bytes = &source.bytes[..source.len];
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        let start = at;
        at += 1;
        if is_space(byte) {
            continue;
        }
        if is_word(byte) {
            while at < bytes.len() && is_word(bytes[at]) {
                at += 1;
            }
        } else if let Some(end) = end_of_text(source, start) {
            at = end;
            if byte == b'/' {
                continue;
            }
        }
        tokens.push(start as u32);
    }
}

/// Where the comment or string that starts at `start` ends, if one does.
fn end_of_text(source: &Source, start: usize) -> Option<usize> {
    let bytes = &source.bytes;
    let mut at = start + 1;
    match bytes[start] {
        b'/' if bytes[at] == b'*' => loop {
            at = find(source, at + 1, b'*');
            if at >= source.len {
                return Some(source.len);
            }
            if bytes[at + 1] == b'/' {
                return Some(at + 2);
            }
        },
        // `url(https://...)` is not a comment.
        b'/' if bytes[at] == b'/' && (start == 0 || bytes[start - 1] != b':') => {
            Some(find(source, at, b'\n').min(source.len))
        }
        quote @ (b'"' | b'\'') => loop {
            at = find(source, at, quote);
            let before = bytes[start + 1..at.min(source.len)].iter().rev();
            let escapes = before.take_while(|byte| **byte == b'\\').count();
            at += 1;
            if at > source.len || escapes % 2 == 0 {
                return Some(at.min(source.len));
            }
        },
        _ => None,
    }
}

#[cfg(target_arch = "aarch64")]
mod fast {
    use super::{end_of_text, Source, SLACK};
    use std::arch::aarch64::*;

    /// The first `byte` at or after `at`, or the end of the source.
    #[inline]
    pub fn find(source: &Source, mut at: usize, byte: u8) -> usize {
        // SAFETY: a load starts before `len` and SLACK covers what it reads.
        unsafe {
            let wanted = vdupq_n_u8(byte);
            while at < source.len {
                let block = vld1q_u8(source.bytes.as_ptr().add(at));
                let found = vreinterpretq_u16_u8(vceqq_u8(block, wanted));
                let mask = vget_lane_u64::<0>(vreinterpret_u64_u8(vshrn_n_u16::<4>(found)));
                if mask != 0 {
                    return (at + mask.trailing_zeros() as usize / 4).min(source.len);
                }
                at += 16;
            }
        }
        source.len
    }

    /// Bit masks of 64 bytes: word bytes, spaces, and bytes that may start a
    /// string or a comment.
    #[inline(always)]
    unsafe fn classify(block: *const u8) -> (u64, u64, u64) {
        let mut word = [vdupq_n_u8(0); 4];
        let mut space = word;
        let mut text = word;
        for i in 0..4 {
            let bytes = vld1q_u8(block.add(16 * i));
            let letter = vsubq_u8(vorrq_u8(bytes, vdupq_n_u8(0x20)), vdupq_n_u8(b'a'));
            let digit = vsubq_u8(bytes, vdupq_n_u8(b'0'));
            let is = |byte| vceqq_u8(bytes, vdupq_n_u8(byte));
            word[i] = vorrq_u8(
                vorrq_u8(
                    vcltq_u8(letter, vdupq_n_u8(26)),
                    vcltq_u8(digit, vdupq_n_u8(10)),
                ),
                vorrq_u8(
                    vorrq_u8(is(b'-'), is(b'_')),
                    vcgeq_u8(bytes, vdupq_n_u8(0x80)),
                ),
            );
            space[i] = vorrq_u8(
                vorrq_u8(is(b' '), is(b'\n')),
                vorrq_u8(vorrq_u8(is(b'\t'), is(b'\r')), is(0x0c)),
            );
            text[i] = vorrq_u8(vorrq_u8(is(b'"'), is(b'\'')), is(b'/'));
        }
        (pack(word), pack(space), pack(text))
    }

    #[inline(always)]
    unsafe fn pack(blocks: [uint8x16_t; 4]) -> u64 {
        let bits = vld1q_u8([1u8, 2, 4, 8, 16, 32, 64, 128, 1, 2, 4, 8, 16, 32, 64, 128].as_ptr());
        let low = vpaddq_u8(vandq_u8(blocks[0], bits), vandq_u8(blocks[1], bits));
        let high = vpaddq_u8(vandq_u8(blocks[2], bits), vandq_u8(blocks[3], bits));
        let all = vpaddq_u8(low, high);
        vgetq_lane_u64::<0>(vreinterpretq_u64_u8(vpaddq_u8(all, all)))
    }

    /// Writes where each token starts to `out`, which has room for one per
    /// source byte plus 64. Returns how many there are.
    pub fn find_tokens(source: &Source, out: &mut [u32]) -> usize {
        assert!(out.len() >= source.len + 64 && source.bytes.len() >= source.len + SLACK);
        let mut count = 0;
        let mut block = 0;
        // Whether the byte before this block is a word byte.
        let mut carry = 0;
        // Bytes below this one belong to a string or comment already handled.
        let mut from = 0;
        while block < source.len {
            // SAFETY: SLACK covers the bytes read past the end. At most one
            // token per byte is kept, and at most 8 more slots are written.
            unsafe {
                let (word, space, text) = classify(source.bytes.as_ptr().add(block));
                let mut starts = !(word | space) | (word & !(word << 1 | carry));
                carry = word >> 63;
                if from > block {
                    starts &= !0 << (from - block);
                }
                let mut special = starts & text;
                while special != 0 {
                    let bit = special.trailing_zeros() as usize;
                    let at = block + bit;
                    let Some(end) = end_of_text(source, at) else {
                        special &= special - 1;
                        continue;
                    };
                    let is_comment = source.bytes[at] == b'/';
                    let keep = starts & ((1 << bit) - 1) | u64::from(!is_comment) << bit;
                    count = emit(keep, block, out, count);
                    from = end;
                    starts = if end >= block + 64 {
                        0
                    } else {
                        starts & !0 << (end - block)
                    };
                    special = starts & text;
                }
                count = emit(starts, block, out, count);
            }
            block += 64;
            if from >= block + 64 {
                block = from & !63;
                carry = 0;
            }
        }
        // Spaces follow the last byte, so nothing past the end was counted.
        count
    }

    /// Writes the position of each set bit. Always writes eight at a time,
    /// which costs less than deciding when to stop.
    #[inline(always)]
    unsafe fn emit(mut bits: u64, base: usize, out: &mut [u32], count: usize) -> usize {
        let total = count + bits.count_ones() as usize;
        let mut slot = out.as_mut_ptr().add(count);
        while bits != 0 {
            for i in 0..8 {
                *slot.add(i) = (base as u32).wrapping_add(bits.trailing_zeros());
                bits &= bits.wrapping_sub(1);
            }
            slot = slot.add(8);
        }
        total
    }
}

#[cfg(not(target_arch = "aarch64"))]
mod fast {
    use super::{find_tokens_simply, Source};

    pub fn find(source: &Source, at: usize, byte: u8) -> usize {
        (at..source.len)
            .find(|i| source.bytes[*i] == byte)
            .unwrap_or(source.len)
    }

    pub fn find_tokens(source: &Source, out: &mut [u32]) -> usize {
        let mut tokens = Vec::new();
        find_tokens_simply(source, &mut tokens);
        out[..tokens.len()].copy_from_slice(&tokens);
        tokens.len()
    }
}

use fast::{find, find_tokens};

/// A stream of well-mixed numbers that is the same in every run.
fn random(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *seed;
    z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ z >> 31
}

/// Looks each key up and stores a 16-byte result in its place. Two keys that
/// share a slot overwrite each other: resolving that would add time that a
/// better table might save.
#[inline(never)]
fn look_up_and_store(keys: &[u64], table: &mut [[u64; 2]]) -> usize {
    let mask = table.len() - 1;
    let mut found = 0;
    for &key in keys {
        let slot = &mut table[key as usize & mask];
        found += usize::from(slot[0] == key);
        *slot = [key, slot[1] + 1];
    }
    found
}

/// Appends each piece to `out`, which has room for all of them plus SLACK.
#[inline(never)]
fn write_pieces(order: &[(u32, u32)], pieces: &[u8], out: &mut [u8]) -> usize {
    let mut len = 0;
    for &(start, size) in order {
        let (start, size) = (start as usize, size as usize);
        let mut done = 0;
        // Copying 32 bytes at a time is faster than an exact copy.
        while done < size {
            let block: [u8; 32] = pieces[start + done..][..32].try_into().unwrap();
            out[len + done..][..32].copy_from_slice(&block);
            done += 32;
        }
        len += size;
    }
    len
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, runs, list, css, calls, expressions] = &args[..] else {
        panic!("see the top of probe.rs for how to run this");
    };
    let number = |text: &String| text.parse::<usize>().expect("a number");
    let results = number(calls) + number(expressions);

    let paths: Vec<String> = std::fs::read_to_string(list)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    let sources: Vec<Source> = paths
        .iter()
        .map(|path| {
            let mut bytes = std::fs::read(path).unwrap();
            let len = bytes.len();
            bytes.resize(len + SLACK, b' ');
            Source { bytes, len }
        })
        .collect();
    let longest = sources.iter().map(|s| s.len).max().unwrap();
    let source_bytes: usize = sources.iter().map(|s| s.len).sum();

    // The fast tokenizer has to agree with the plain one.
    let mut starts = vec![0u32; source_bytes + 64 * (sources.len() + 1)];
    let mut tokens = 0;
    for source in &sources {
        let mut expected = Vec::new();
        find_tokens_simply(source, &mut expected);
        let found = find_tokens(source, &mut starts);
        assert!(starts[..found] == expected[..], "the tokenizers disagree");
        tokens += found;
    }

    let mut seed = 1;
    let keys: Vec<u64> = (0..results).map(|_| random(&mut seed) | 1).collect();
    let mut table = vec![[0u64; 2]; (results * 2).next_power_of_two()];

    // Each line of the CSS is a piece: a declaration, a selector or a brace.
    // Equal lines are stored once, in random order, as a compiler would find
    // them in different places.
    let css = std::fs::read(css).unwrap();
    let lines: Vec<&[u8]> = css.split_inclusive(|byte| *byte == b'\n').collect();
    let mut distinct: Vec<&[u8]> = lines.clone();
    distinct.sort_unstable();
    distinct.dedup();
    for i in (1..distinct.len()).rev() {
        distinct.swap(i, random(&mut seed) as usize % (i + 1));
    }
    let (mut pieces, mut places) = (Vec::new(), HashMap::new());
    for line in &distinct {
        places.insert(*line, (pieces.len() as u32, line.len() as u32));
        pieces.extend_from_slice(line);
    }
    pieces.resize(pieces.len() + SLACK, 0);
    let order: Vec<(u32, u32)> = lines.iter().map(|line| places[line]).collect();
    let mut out = vec![0u8; css.len() + SLACK];

    eprintln!(
        "{{\"files\": {}, \"source bytes\": {source_bytes}, \"tokens\": {tokens}, \
         \"results\": {results}, \"pieces\": {}, \"distinct pieces\": {}, \"CSS bytes\": {}}}",
        sources.len(),
        lines.len(),
        distinct.len(),
        css.len()
    );

    let mut buffer = vec![0u8; longest + SLACK];
    for run in 0..number(runs) + 5 {
        table.fill([0; 2]);

        let before = counters::instructions();
        let begin = Instant::now();
        for source in &sources {
            black_box(std::str::from_utf8(&source.bytes[..source.len]).unwrap());
        }
        let checked = Instant::now();
        let mut at = 0;
        for source in &sources {
            at += find_tokens(source, &mut starts[at..]);
        }
        black_box(&starts);
        let tokenized = Instant::now();
        let found = black_box(look_up_and_store(&keys, &mut table));
        black_box(&table);
        let stored = Instant::now();
        let written = write_pieces(&order, &pieces, &mut out);
        black_box(&out);
        let end = Instant::now();

        let instructions = counters::instructions() - before;
        assert!(found == 0 && at == tokens && out[..written] == css[..]);

        let reading = Instant::now();
        for path in &paths {
            let mut file = File::open(path).unwrap();
            let mut len = 0;
            loop {
                match file.read(&mut buffer[len..]).unwrap() {
                    0 => break,
                    more => len += more,
                }
            }
            black_box(&buffer);
        }
        let read = reading.elapsed();

        // The first runs warm the caches.
        if run >= 5 {
            println!(
                "{},{},{},{},{},{},{instructions}",
                (checked - begin).as_nanos(),
                (tokenized - checked).as_nanos(),
                (stored - tokenized).as_nanos(),
                (end - stored).as_nanos(),
                (end - begin).as_nanos(),
                read.as_nanos()
            );
        }
    }
}
