//! Source maps: which place of which file each piece of the CSS comes from.
//! What gets a mapping, and which mappings are left out as redundant, follows
//! `SourceMapBuffer` of Dart Sass, so that the maps are the same.

use crate::files::{line_starts, Placer, Sources};
use crate::values::*;

/// A piece of CSS that starts at `at` comes from the offset `source` of the
/// program.
#[derive(Clone, Copy)]
pub struct Mark {
    pub at: u32,
    pub source: u32,
}

/// The source of the next line of a piece that has several: that of the mark
/// before it.
const GOES_ON: u32 = NONE;

/// Marks the lines of the piece that starts at `from` and ends here.
pub fn mark_lines(marks: &mut Vec<Mark>, css: &[u8], from: usize) {
    for (i, line) in css[from..].windows(2).enumerate() {
        // An empty line gets none.
        if line[0] == b'\n' && line[1] != b'\n' {
            marks.push(Mark { at: (from + i + 1) as u32, source: GOES_ON });
        }
    }
}

/// A finished map: the string ids of the paths of the files, and the mappings
/// as the format wants them.
pub struct Map {
    pub files: Vec<u32>,
    pub mappings: String,
}

/// Makes the map of `css`, in which `marks` are in order. This many lines and
/// columns will stand before it.
pub fn encode(css: &[u8], marks: &[Mark], sources: &Sources, [skipped, columns]: [usize; 2]) -> Map {
    let mut to = Encoder { text: Vec::with_capacity(marks.len() * 6 + css.len() / 32), last: [0; 4] };
    to.text.extend(std::iter::repeat_n(b';', skipped));
    let mut placer = Placer::new(sources);
    // The place reached and its column, and where the next lines start.
    let starts = line_starts(css);
    let (mut reached, mut column, mut next_lines) = (0, columns as u32, starts[1..].iter());
    let mut next_line = next_lines.next();
    // The file, line and column of the last mapping, and whether it is on the
    // line reached.
    let (mut source, mut same_line, mut last_at) = ([0; 3], false, NONE);
    for &mark in marks {
        let at = mark.at as usize;
        while let Some(&start) = next_line.filter(|&&start| start <= mark.at) {
            (reached, column) = (start as usize, 0);
            next_line = next_lines.next();
            to.text.push(b';');
            to.last[0] = 0;
            same_line = false;
        }
        if mark.source != GOES_ON {
            // A second mapping of a line to the same line says nothing new.
            let next = placer.place(mark.source);
            if same_line && next[1] == source[1] || last_at == mark.at {
                continue;
            }
            source = next;
        }
        // In UTF-16 units: one for the first byte of a character, and one more
        // if it has four.
        column += css[reached..at].iter().map(|&b| u32::from(b & 0xc0 != 0x80) + u32::from(b >= 0xf0)).sum::<u32>();
        reached = at;
        to.mapping(same_line, [column, source[0], source[1], source[2]]);
        (same_line, last_at) = (true, mark.at);
    }
    let mappings = String::from_utf8(to.text).expect("ASCII");
    Map { files: placer.files, mappings }
}

struct Encoder {
    text: Vec<u8>,
    /// Column, file, line and column of the last mapping.
    last: [u32; 4],
}

impl Encoder {
    /// Appends each number as the difference from the last one, in digits of
    /// five bits and the sign in the lowest. A comma goes before it if there is
    /// one on the same line.
    #[inline]
    fn mapping(&mut self, comma: bool, now: [u32; 4]) {
        const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        // A comma and four numbers of at most seven digits.
        let mut digits = [b','; 32];
        let mut len = usize::from(comma);
        let mut push = |digit: u32| {
            digits[len & 31] = DIGITS[digit as usize & 63];
            len += 1;
        };
        for (last, now) in self.last.iter_mut().zip(now) {
            let difference = now as i32 - std::mem::replace(last, now) as i32;
            let mut rest = difference.unsigned_abs() << 1 | u32::from(difference < 0);
            while rest >= 32 {
                push(rest & 31 | 32);
                rest >>= 5;
            }
            push(rest);
        }
        // Copying a fixed length is quicker.
        let end = self.text.len() + len;
        self.text.extend_from_slice(&digits);
        self.text.truncate(end);
    }
}
