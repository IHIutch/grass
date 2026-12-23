//! How a message shows the source it is about: the lines with the place
//! underlined, then the calls that led there. The format is that of Dart Sass.
//! Nothing here runs unless there is something to report.

use crate::files::{width, At, Lines, Sources};
use crate::values::*;

/// The characters that lines are drawn with.
struct Glyphs {
    vertical: &'static str,
    horizontal: &'static str,
    bold: &'static str,
    down_end: &'static str,
    up_end: &'static str,
    top_left: &'static str,
    bottom_left: &'static str,
    cross: &'static str,
    /// Where a span over several lines starts, alone and next to another, and
    /// where it ends at the end of a line.
    opens: [&'static str; 2],
    closes: &'static str,
}

const UNICODE: Glyphs = Glyphs {
    vertical: "│",
    horizontal: "─",
    bold: "━",
    down_end: "╷",
    up_end: "╵",
    top_left: "┌",
    bottom_left: "└",
    cross: "┼",
    opens: ["┌", "┬"],
    closes: "└",
};

const ASCII: Glyphs = Glyphs {
    vertical: "|",
    horizontal: "-",
    bold: "=",
    down_end: ",",
    up_end: "'",
    top_left: ",",
    bottom_left: "'",
    cross: "+",
    opens: ["/", "/"],
    closes: "\\",
};

/// How to show source and paths.
#[derive(Clone, Default)]
pub struct Style {
    /// Draw with ASCII characters only.
    pub ascii: bool,
    /// The directory that paths are shown relative to.
    pub directory: String,
}

struct Highlight {
    file: usize,
    start: At,
    end: At,
    label: Option<String>,
    primary: bool,
}

impl Highlight {
    fn multiline(&self) -> bool {
        self.start.line != self.end.line
    }
}

struct Line {
    file: usize,
    number: usize,
    text: String,
    /// Which highlights touch it.
    highlights: Vec<usize>,
}

struct Drawing<'a> {
    glyphs: &'a Glyphs,
    names: Vec<Option<String>>,
    highlights: Vec<Highlight>,
    /// Width of the line numbers.
    margin: usize,
    several: bool,
    out: String,
}

impl Style {
    /// A path as people read it.
    pub fn path(&self, path: &str) -> String {
        if self.directory.is_empty() || !path.starts_with('/') {
            return path.to_owned();
        }
        let from: Vec<&str> = self.directory.split('/').filter(|p| !p.is_empty()).collect();
        let to: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let same = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
        let relative: Vec<&str> =
            std::iter::repeat_n("..", from.len() - same).chain(to[same..].iter().copied()).collect();
        // The root counts as a part of the full path.
        if relative.len() > to.len() + 1 { path.to_owned() } else { relative.join("/") }
    }

    /// The source around some places, with the places marked.
    pub fn highlight(&self, v: &Values, sources: &Sources, marks: &Marks) -> String {
        // Each file with its name and text; other texts are files too.
        let mut files: Vec<(Option<String>, Option<u32>, Lines)> = Vec::new();
        let mut highlights = Vec::new();
        // Whether a place has such line ends in it. Dart Sass only then prints
        // its lines without them.
        let mut crlf = Vec::new();
        let places = std::iter::once((&marks.place, marks.label.clone(), true));
        let others = marks.others.iter().map(|(place, label)| (place, Some(label.clone()), false));
        for (place, label, primary) in places.chain(others) {
            let (name, path, text, all, start, end) = match place {
                Place::Source(span) => {
                    let (path, text, start) = sources.find(span.0);
                    let lines = sources.place(span.0).1;
                    let name = v.text(path);
                    ((!name.is_empty()).then(|| self.path(name)), Some(path), text, lines, start, start + (span.1 - span.0) as usize)
                }
                Place::Text { name, text, start, end } => {
                    (name.map(str::to_owned), None, &text[..], Lines::new(text), *start, *end)
                }
            };
            let known = files.iter().position(|f| path.is_some() && f.1 == path || path.is_none() && name.is_some() && f.0 == name);
                        let file = known.unwrap_or_else(|| {
                files.push((name, path, all.clone()));
                files.len() - 1
            });
            // A place that ends at the start of a line ends on the one before.
            let mut last = end;
            if end > start && text.as_bytes()[end - 1] == b'\n' {
                last -= 1;
                if last > start && text.as_bytes()[last - 1] == b'\r' {
                    last -= 1;
                }
            }
            crlf.push(text[start..end].contains("\r\n"));
            highlights.push(Highlight { file, start: all.at(start), end: all.at(last), label, primary });
        }
        let mut lines: Vec<Line> = Vec::new();
        for (file, (_, _, all)) in files.iter().enumerate() {
            let mut own: Vec<usize> = (0..highlights.len()).filter(|&h| highlights[h].file == file).collect();
            own.sort_by_key(|&h| (highlights[h].start, highlights[h].end));
            let first = lines.len();
            for &h in &own {
                let Highlight { start, end, .. } = highlights[h];
                for number in start.line..=end.line {
                    if lines[first..].last().is_some_and(|l| number <= l.number) {
                        continue;
                    }
                    let mut text = all.line(number);
                    if crlf[h] {
                        text = text.strip_suffix('\r').unwrap_or(text);
                    }
                    if start == end && start.column == 0 && number + 1 == all.len() && number > 0 {
                        // Dart Sass takes this for the end of the file.
                        text = "";
                    }
                    lines.push(Line { file, number, text: text.to_owned(), highlights: Vec::new() });
                }
            }
            for line in &mut lines[first..] {
                let touches = |h: &&usize| (highlights[**h].start.line..=highlights[**h].end.line).contains(&line.number);
                line.highlights = own.iter().filter(touches).copied().collect();
            }
        }
        let next = |i: usize| &lines[i + 1];
        let gaps = (0..lines.len() - 1).any(|i| lines[i].file == next(i).file && lines[i].number + 1 != next(i).number);
        let digits = (lines[lines.len() - 1].number + 1).to_string().len();
        let columns = lines.iter().map(|l| l.highlights.iter().filter(|&&h| highlights[h].multiline()).count()).max();
        let mut drawing = Drawing {
            glyphs: if self.ascii { &ASCII } else { &UNICODE },
            names: files.into_iter().map(|f| f.0).collect(),
            highlights,
            margin: 1 + digits.max(if gaps { 3 } else { 0 }),
            several: lines.iter().any(|l| l.file != lines[0].file),
            out: String::new(),
        };
        drawing.draw(&lines, columns.unwrap());
        drawing.out
    }

    /// The places in `trace` with what each is in, one per line.
    pub fn trace(&self, v: &Values, sources: &Sources, trace: &[(Place, String)], indent: &str) -> String {
        // One place alone is in the entry, or came up after the program ended.
        // Then Dart Sass shows what the file really is.
        let name = |path| sources.asked_for(v, path).filter(|_| trace.len() > 1);
        let places: Vec<String> = trace
            .iter()
            .map(|(place, _)| {
                let (path, at) = match place {
                    Place::Source(span) => {
                        let (path, _, at) = sources.place(span.0);
                        (name(path).unwrap_or_else(|| self.path(v.text(path))), at)
                    }
                    Place::Text { name, text, start, .. } => (name.unwrap_or("-").to_owned(), Lines::new(text).at(*start)),
                };
                format!("{path} {}:{}", at.line + 1, at.column + 1)
            })
            .collect();
        let longest = places.iter().map(|p| width(p)).max().unwrap_or(0);
        let mut out = String::new();
        for (place, (_, member)) in places.iter().zip(trace) {
            out.push_str(&format!("\n{indent}{place}{}  {member}", " ".repeat(longest - width(place))));
        }
        out
    }

    /// The file and line where a span starts.
    pub fn line(&self, v: &Values, sources: &Sources, span: Span) -> String {
        let (path, _, at) = sources.place(span.0);
        format!("{}:{}", self.path(v.text(path)), at.line + 1)
    }

    /// An error with all that is known about where it comes from.
    pub fn error(&self, v: &Values, sources: &Sources, error: &Error, trace: &[(Place, String)]) -> String {
        let mut out = "Error: ".to_owned();
        if let Some(span) = error.from {
            let (path, _, at) = sources.place(span.0);
            let path = self.path(v.text(path));
            out.push_str(&format!("From line {}, column {} of {path}: \n", at.line + 1, at.column + 1));
            out.push_str(&self.highlight(v, sources, &Marks::at(span)));
            out.push('\n');
        }
        // A list of files.
        let lines = error.message.split('\n').map(|line| match line.strip_prefix("  /") {
            Some(path) => format!("  {}", self.path(&format!("/{path}"))),
            None => line.to_owned(),
        });
        out.push_str(&lines.collect::<Vec<_>>().join("\n"));
        if let Some(marks) = &error.marks {
            out.push('\n');
            out.push_str(&self.highlight(v, sources, marks));
        }
        out.push_str(&self.trace(v, sources, trace, "  "));
        out
    }
}

/// The highlight that each column next to the line numbers shows.
type Columns = Vec<Option<usize>>;

impl Drawing<'_> {
    fn draw(&mut self, lines: &[Line], columns: usize) {
        self.file_start(lines[0].file);
        let mut columns: Columns = vec![None; columns];
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                let last = &lines[i - 1];
                if last.file != line.file {
                    self.margin("", self.glyphs.up_end);
                    self.out.push('\n');
                    self.file_start(line.file);
                } else if last.number + 1 != line.number {
                    self.margin("...", self.glyphs.vertical);
                    self.out.push('\n');
                }
            }
            // Where only white space comes before, there is no need to point at
            // the start.
            for &h in line.highlights.iter().rev() {
                let start = self.highlights[h].start;
                let blank = || line.text.chars().take(start.column).all(|c| c == ' ' || c == '\t');
                if self.highlights[h].multiline() && start.line == line.number && blank() {
                    *columns.iter_mut().find(|c| c.is_none()).unwrap() = Some(h);
                }
            }
            self.margin(&(line.number + 1).to_string(), self.glyphs.vertical);
            self.out.push(' ');
            self.columns(line, &columns, None);
            if !columns.is_empty() {
                self.out.push(' ');
            }
            self.out.push_str(&line.text.replace('\t', "    "));
            self.out.push('\n');
            // The indicator of the primary place comes first.
            let primary = line.highlights.iter().filter(|&&h| self.highlights[h].primary);
            let others = line.highlights.iter().filter(|&&h| !self.highlights[h].primary);
            for h in primary.chain(others).copied().collect::<Vec<_>>() {
                self.indicator(line, h, &mut columns);
            }
        }
        self.margin("", self.glyphs.up_end);
    }

    fn margin(&mut self, text: &str, end: &str) {
        self.out.push_str(&format!("{text:<width$}{end}", width = self.margin));
    }

    fn file_start(&mut self, file: usize) {
        match &self.names[file] {
            Some(name) if self.several => {
                let line = format!("{} {name}", self.glyphs.horizontal.repeat(2) + ">");
                self.margin("", self.glyphs.top_left);
                self.out.push_str(&line);
            }
            _ => self.margin("", self.glyphs.down_end),
        }
        self.out.push('\n');
    }

    /// The bars left of a line. `current` is the highlight that an indicator is
    /// about, from which a line goes to the right.
    fn columns(&mut self, line: &Line, columns: &Columns, current: Option<usize>) {
        let g = self.glyphs;
        let (mut opened, mut found) = (false, false);
        for &column in columns {
            let part = match column {
                Some(h) if current == Some(h) => {
                    found = true;
                    if self.highlights[h].start.line == line.number { g.top_left } else { g.bottom_left }
                }
                None if found => g.horizontal,
                Some(_) if found => g.cross,
                None => {
                    if opened { g.horizontal } else { " " }
                }
                Some(h) => {
                    let h = &self.highlights[h];
                    let vertical = if opened { g.cross } else { g.vertical };
                    if current.is_some() {
                        vertical
                    } else if h.start.line == line.number {
                        g.opens[usize::from(std::mem::replace(&mut opened, true))]
                    } else if h.end.line == line.number && h.end.column == width(&line.text) && h.label.is_none() {
                        g.closes
                    } else {
                        vertical
                    }
                }
            };
            self.out.push_str(part);
        }
    }

    /// What goes below a line to show where a highlight is, starts or ends.
    fn indicator(&mut self, line: &Line, h: usize, columns: &mut Columns) {
        let Highlight { start, end, primary, .. } = self.highlights[h];
        let one_line = !self.highlights[h].multiline();
        let tabs = |to: usize| line.text.chars().take(to).filter(|&c| c == '\t').count() * 3;
        if one_line {
            self.margin("", self.glyphs.vertical);
            self.out.push(' ');
            self.columns(line, columns, Some(h));
            if !columns.is_empty() {
                self.out.push(' ');
            }
            let (from, to) = (start.column + tabs(start.column), end.column + tabs(end.column));
            self.out.push_str(&" ".repeat(from));
            let length = (to - from).max(1);
            self.out.push_str(&if primary { "^" } else { self.glyphs.bold }.repeat(length));
            self.label(h, columns, from + length);
        } else if start.line == line.number {
            if columns.contains(&Some(h)) {
                return;
            }
            *columns.iter_mut().find(|c| c.is_none()).unwrap() = Some(h);
            self.margin("", self.glyphs.vertical);
            self.out.push(' ');
            self.columns(line, columns, Some(h));
            self.arrow(start.column + tabs(start.column));
            self.out.push('\n');
        } else if end.line == line.number {
            let whole = end.column == width(&line.text);
            let at = columns.iter().position(|&c| c == Some(h)).unwrap();
            if whole && self.highlights[h].label.is_none() {
                columns[at] = None;
                return;
            }
            self.margin("", self.glyphs.vertical);
            self.out.push(' ');
            self.columns(line, columns, Some(h));
            let length = if whole {
                self.out.push_str(&self.glyphs.horizontal.repeat(3));
                3
            } else {
                let column = end.column.saturating_sub(1);
                self.arrow(column + tabs(column + 1))
            };
            self.label(h, columns, length);
            columns[at] = None;
        }
    }

    fn arrow(&mut self, column: usize) -> usize {
        self.out.push_str(&self.glyphs.horizontal.repeat(column + 1));
        self.out.push('^');
        column + 2
    }

    fn label(&mut self, h: usize, columns: &Columns, underline: usize) {
        let Some(label) = self.highlights[h].label.clone() else {
            self.out.push('\n');
            return;
        };
        for (i, text) in label.split('\n').enumerate() {
            if i > 0 {
                self.margin("", self.glyphs.vertical);
                self.out.push(' ');
                for &column in columns {
                    let other = column.is_some_and(|c| c != h);
                    self.out.push_str(if other { self.glyphs.vertical } else { " " });
                }
                self.out.push_str(&" ".repeat(underline));
            }
            self.out.push_str(&format!(" {text}\n"));
        }
    }
}
