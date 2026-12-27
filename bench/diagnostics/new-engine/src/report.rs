//! What the engine has to say, and how that looks: the lines with the place
//! underlined, then the calls that led there. The format is that of Dart Sass.
//! Nothing here runs unless there is something to report.

use crate::files::{At, Lines, Sources, width};
use crate::url;
use crate::values::*;

/// A warning, a `@debug` message or an error.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub kind: Kind,
    /// Without the source and the calls.
    pub message: String,
    /// The place it is about, if there is one, and others that matter. That of a
    /// `@warn` is only in `calls`, as in Dart Sass.
    pub spots: Vec<Spot>,
    pub calls: Vec<Call>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Debug,
    Warning,
    /// The name of the deprecation, such as `slash-div`.
    Deprecation(&'static str),
    Error,
    /// The engine lacks something that the input needs. This says nothing about
    /// whether the input is wrong.
    Unsupported,
}

/// A piece of source.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    /// None if the source has no URL.
    pub url: Option<String>,
    pub start: Point,
    pub end: Point,
    pub text: String,
    /// The lines that it is in.
    pub context: String,
    /// What it has to do with the message, unless it is the only one.
    pub label: Option<String>,
}

/// Counts from zero, and in UTF-16 units like JavaScript.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub offset: usize,
    pub line: usize,
    pub column: usize,
}

/// What was running, innermost first. Lines and columns count from one.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub url: Option<String>,
    pub line: usize,
    pub column: usize,
    /// As in `f()`, `@use` or `root stylesheet`.
    pub member: String,
}

impl Message {
    /// All that Dart Sass prints for it, but the last newline.
    pub fn text(&self, style: &Style) -> String {
        let source = if self.spots.is_empty() { String::new() } else { style.highlight(&self.spots) };
        let (message, trace) = (&self.message, |indent| style.trace(&self.calls, indent));
        let title = match self.kind {
            Kind::Unsupported => return message.clone(),
            Kind::Error if source.is_empty() => return format!("Error: {message}{}", trace("  ")),
            Kind::Error => return format!("Error: {message}\n{source}{}", trace("  ")),
            Kind::Debug => {
                let Spot { url, start, .. } = &self.spots[0];
                let title = if style.color { "\x1b[1mDebug\x1b[0m" } else { "DEBUG" };
                return format!("{}:{} {title}: {message}", style.name(url), start.line + 1);
            }
            Kind::Warning if style.color => "\x1b[33m\x1b[1mWarning\x1b[0m".to_owned(),
            Kind::Warning => "WARNING".to_owned(),
            Kind::Deprecation(name) if style.color => {
                format!("\x1b[33m\x1b[1mDeprecation Warning\x1b[0m [\x1b[34m{name}\x1b[0m]")
            }
            Kind::Deprecation(name) => format!("DEPRECATION WARNING [{name}]"),
        };
        match self.spots.first() {
            None => format!("{title}: {message}{}\n", trace("    ")),
            Some(Spot { url, start, .. }) if self.calls.is_empty() => {
                let of = url.as_ref().map_or(String::new(), |_| format!(" of {}", style.name(url)));
                format!("{title} on line {}, column {}{of}: \n{message}\n{source}\n", start.line + 1, start.column + 1)
            }
            Some(_) => format!("{title}: {message}\n\n{source}{}\n", trace("    ")),
        }
    }

    /// The calls as text, one per line.
    pub fn stack(&self, style: &Style) -> String {
        let text = style.trace(&self.calls, "");
        text.strip_prefix('\n').map_or(String::new(), |text| format!("{text}\n"))
    }

    /// Whether it is about a place in this file, or a call there.
    pub(crate) fn mentions(&self, url: &Option<String>) -> bool {
        self.spots.iter().any(|spot| spot.url == *url) || self.calls.iter().any(|call| call.url == *url)
    }
}

impl Call {
    pub(crate) fn at(v: &Values, sources: &Sources, place: &Place, member: String) -> Call {
        let (url, at) = match place {
            Place::Source(span) => {
                let (path, _, at) = sources.place(span.0);
                (url::of_file(v.text(path)), at)
            }
            Place::Text { name, text, start, .. } => (name.and_then(url::of_file), Lines::new(text).at(*start)),
        };
        Call { url, line: at.line + 1, column: at.column + 1, member }
    }
}

impl Spot {
    pub(crate) fn of(v: &Values, sources: &Sources, place: &Place, label: Option<&str>) -> Spot {
        let (url, text, lines, start, end) = match place {
            Place::Source(span) => {
                let (path, text, start) = sources.find(span.0);
                let lines = sources.place(span.0).1;
                (url::of_file(v.text(path)), text, lines, start, start + (span.1 - span.0) as usize)
            }
            Place::Text { name, text, start, end } => {
                (name.and_then(url::of_file), &text[..], Lines::new(text), *start, *end)
            }
        };
        let context = lines.around(start, end).to_owned();
        let [start_at, end_at] = [lines.at(start), lines.at(end)];
        let (before, text) = (width(&text[..start]), &text[start..end]);
        Spot {
            url,
            start: Point { offset: before, line: start_at.line, column: start_at.column },
            end: Point { offset: before + width(text), line: end_at.line, column: end_at.column },
            text: text.to_owned(),
            context,
            label: label.map(str::to_owned),
        }
    }

    /// Where it ends if the end of a line belongs to that line.
    fn last(&self) -> At {
        let Point { line, column, .. } = self.end;
        match self.text.strip_suffix('\n') {
            None => At { line, column },
            Some(text) => match text.rsplit_once('\n') {
                None => At { line: line - 1, column: self.start.column + width(text) },
                Some((_, last)) => At { line: line - 1, column: width(last) },
            },
        }
    }

    /// Its lines without their ends. A carriage return stays, unless the ends of
    /// lines in the place itself have one.
    fn lines(&self) -> impl Iterator<Item = &str> {
        // See `Lines::new`.
        let end = if self.start.line == self.end.line || self.context.contains('\n') { '\n' } else { '\r' };
        let crlf = self.text.contains("\r\n");
        let lines = self.context.split_inclusive(end).chain(self.context.is_empty().then_some(""));
        lines.map(move |line| {
            let line = line.strip_suffix('\n').unwrap_or(line);
            if crlf { line.strip_suffix('\r').unwrap_or(line) } else { line }
        })
    }
}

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
    /// Use the colors of a terminal.
    pub color: bool,
    /// The directory that paths are shown relative to. On Windows it is like `/C:/a`.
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

const RED: Option<&str> = Some("\x1b[31m");
const BLUE: Option<&str> = Some("\x1b[34m");

struct Drawing<'a> {
    glyphs: &'a Glyphs,
    color: bool,
    names: Vec<Option<String>>,
    highlights: Vec<Highlight>,
    /// Width of the line numbers.
    margin: usize,
    several: bool,
    out: String,
}

impl Style {
    /// A URL as people read it.
    fn name(&self, url: &Option<String>) -> String {
        match url {
            Some(url) if url.starts_with("file:///") => self.path(&url::path(url)),
            Some(url) => url.clone(),
            None => "-".to_owned(),
        }
    }

    /// The same for a path.
    pub fn path(&self, path: &str) -> String {
        if self.directory.is_empty() || !path.starts_with('/') {
            return path.to_owned();
        }
        let from: Vec<&str> = self.directory.split('/').filter(|p| !p.is_empty()).collect();
        let to: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        // Windows has `/C:/a` for `C:\a`, and takes `a` and `A` for the same.
        let is_windows = from.first().is_some_and(|drive| drive.ends_with(':'));
        let is_same = |a: &str, b: &str| a == b || is_windows && a.eq_ignore_ascii_case(b);
        let same = from.iter().zip(&to).take_while(|(a, b)| is_same(a, b)).count();
        let relative: Vec<&str> =
            std::iter::repeat_n("..", from.len() - same).chain(to[same..].iter().copied()).collect();
        if is_windows {
            // There is no way to another drive.
            return if same == 0 || relative.len() > to.len() { to } else { relative }.join("\\");
        }
        // The root counts as a part of the full path.
        if relative.len() > to.len() + 1 { path.to_owned() } else { relative.join("/") }
    }

    /// The source around some places, with the places marked. The first is what
    /// this is about.
    fn highlight(&self, spots: &[Spot]) -> String {
        let highlight = |(i, spot): (usize, &Spot)| Highlight {
            // Without a URL nothing says that they are in one file.
            file: spots[..i].iter().position(|s| s.url.is_some() && s.url == spot.url).unwrap_or(i),
            start: At { line: spot.start.line, column: spot.start.column },
            end: spot.last(),
            label: spot.label.clone(),
            primary: i == 0,
        };
        let highlights: Vec<Highlight> = spots.iter().enumerate().map(highlight).collect();
        let mut lines: Vec<Line> = Vec::new();
        for file in 0..spots.len() {
            let mut own: Vec<usize> = (0..spots.len()).filter(|&h| highlights[h].file == file).collect();
            own.sort_by_key(|&h| (highlights[h].start, highlights[h].end));
            let first = lines.len();
            for &h in &own {
                let Highlight { start, end, .. } = highlights[h];
                for (number, text) in (start.line..=end.line).zip(spots[h].lines()) {
                    if lines[first..].last().is_none_or(|l| number > l.number) {
                        lines.push(Line { file, number, text: text.to_owned(), highlights: Vec::new() });
                    }
                }
            }
            for line in &mut lines[first..] {
                let touches =
                    |h: &&usize| (highlights[**h].start.line..=highlights[**h].end.line).contains(&line.number);
                line.highlights = own.iter().filter(touches).copied().collect();
            }
        }
        let next = |i: usize| &lines[i + 1];
        let gaps = (0..lines.len() - 1).any(|i| lines[i].file == next(i).file && lines[i].number + 1 != next(i).number);
        let digits = (lines[lines.len() - 1].number + 1).to_string().len();
        let columns = lines.iter().map(|l| l.highlights.iter().filter(|&&h| highlights[h].multiline()).count()).max();
        let mut drawing = Drawing {
            glyphs: if self.ascii { &ASCII } else { &UNICODE },
            color: self.color,
            names: spots.iter().map(|spot| spot.url.as_ref().map(|_| self.name(&spot.url))).collect(),
            highlights,
            margin: 1 + digits.max(if gaps { 3 } else { 0 }),
            several: lines.iter().any(|l| l.file != lines[0].file),
            out: String::new(),
        };
        drawing.draw(&lines, columns.unwrap());
        drawing.out
    }

    /// Some calls, each on a line of its own.
    fn trace(&self, calls: &[Call], indent: &str) -> String {
        let place = |call: &Call| format!("{} {}:{}", self.name(&call.url), call.line, call.column);
        let places: Vec<String> = calls.iter().map(place).collect();
        let longest = places.iter().map(|p| width(p)).max().unwrap_or(0);
        let mut out = String::new();
        for (place, call) in places.iter().zip(calls) {
            out.push_str(&format!("\n{indent}{place}{}  {}", " ".repeat(longest - width(place)), call.member));
        }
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
                let blank = || until(&line.text, start.column).chars().all(|c| c == ' ' || c == '\t');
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
            // The primary place has a color in the text too, and its indicator
            // comes first.
            let primary = line.highlights.iter().filter(|&&h| self.highlights[h].primary);
            let (from, to) = primary.clone().next().map_or((0, 0), |&h| {
                let Highlight { start, end, .. } = self.highlights[h];
                let from = if start.line == line.number { until(&line.text, start.column).len() } else { 0 };
                (from, if end.line == line.number { until(&line.text, end.column).len() } else { line.text.len() })
            });
            let [before, text, after] =
                [&line.text[..from], &line.text[from..to], &line.text[to..]].map(|text| text.replace('\t', "    "));
            let color = primary.clone().next().and(RED);
            self.out += &[before, self.painted(color, &text), after, "\n".to_owned()].concat();
            let others = line.highlights.iter().filter(|&&h| !self.highlights[h].primary);
            for h in primary.chain(others).copied().collect::<Vec<_>>() {
                self.indicator(line, h, &mut columns);
            }
        }
        self.margin("", self.glyphs.up_end);
    }

    fn margin(&mut self, text: &str, end: &str) {
        self.out += &self.painted(BLUE, &format!("{text:<width$}{end}", width = self.margin));
    }

    fn painted(&self, color: Option<&str>, text: &str) -> String {
        match color {
            Some(color) if self.color => format!("{color}{text}\x1b[0m"),
            _ => text.to_owned(),
        }
    }

    fn color_of(&self, h: usize) -> Option<&'static str> {
        if self.highlights[h].primary { RED } else { BLUE }
    }

    fn file_start(&mut self, file: usize) {
        match &self.names[file] {
            Some(name) if self.several => {
                let line = self.painted(BLUE, &(self.glyphs.horizontal.repeat(2) + ">")) + " " + name;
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
        // The color of the first highlight that starts in this line.
        let (mut found, mut opened) = (false, None);
        for &column in columns {
            let Some(h) = column else {
                let line = current.filter(|_| found).map_or(opened, |h| self.color_of(h));
                self.out += &self.painted(line, if line.is_some() { g.horizontal } else { " " });
                continue;
            };
            let Highlight { start, end, ref label, .. } = self.highlights[h];
            let (mut color, starts) = (self.color_of(h), start.line == line.number);
            let vertical = if opened.is_some() { g.cross } else { g.vertical };
            let part = if current == Some(h) {
                found = true;
                (if starts { g.top_left } else { g.bottom_left }).to_owned()
            } else if let Some(current) = current {
                color = if found { self.color_of(current) } else { color };
                (if found { g.cross } else { vertical }).to_owned()
            } else if starts {
                let part = self.painted(opened, g.opens[usize::from(opened.is_some())]);
                opened = opened.or(color);
                part
            } else if end.line == line.number && end.column == width(&line.text) {
                (if label.is_none() { g.closes } else { vertical }).to_owned()
            } else {
                self.painted(opened, vertical)
            };
            self.out += &self.painted(color, &part);
        }
    }

    /// What goes below a line to show where a highlight is, starts or ends.
    fn indicator(&mut self, line: &Line, h: usize, columns: &mut Columns) {
        let Highlight { start, end, primary, ref label, .. } = self.highlights[h];
        let one_line = !self.highlights[h].multiline();
        let (starts, whole) = (start.line == line.number, end.column == width(&line.text));
        let at = columns.iter().position(|&c| c == Some(h));
        if !one_line {
            if starts && at.is_none() {
                *columns.iter_mut().find(|c| c.is_none()).unwrap() = Some(h);
            } else if starts || end.line != line.number {
                return;
            } else if whole && label.is_none() {
                columns[at.unwrap()] = None;
                return;
            }
        }
        let tabs = |to: usize| until(&line.text, to).matches('\t').count() * 3;
        let arrow = |column: usize| self.glyphs.horizontal.repeat(column + 1) + "^";
        let mark = if one_line {
            let (from, to) = (start.column + tabs(start.column), end.column + tabs(end.column));
            " ".repeat(from) + &if primary { "^" } else { self.glyphs.bold }.repeat((to - from).max(1))
        } else if starts {
            arrow(start.column + tabs(start.column))
        } else if whole {
            self.glyphs.horizontal.repeat(3)
        } else {
            let column = end.column.saturating_sub(1);
            arrow(column + tabs(column + 1))
        };
        self.margin("", self.glyphs.vertical);
        self.out.push(' ');
        self.columns(line, columns, Some(h));
        if one_line && !columns.is_empty() {
            self.out.push(' ');
        }
        self.out += &self.painted(self.color_of(h), &mark);
        if one_line || !starts {
            self.label(h, columns, mark.chars().count());
            at.into_iter().for_each(|at| columns[at] = None);
        }
        self.out.push('\n');
    }

    fn label(&mut self, h: usize, columns: &Columns, underline: usize) {
        let label = self.highlights[h].label.clone();
        for (i, text) in label.iter().flat_map(|label| label.split('\n')).enumerate() {
            if i > 0 {
                self.out.push('\n');
                self.margin("", self.glyphs.vertical);
                self.out.push(' ');
                let bar = |c: &Option<usize>| if c.is_none_or(|c| c == h) { " " } else { self.glyphs.vertical };
                self.out += &(columns.iter().map(bar).collect::<String>() + &" ".repeat(underline));
            }
            self.out += &self.painted(self.color_of(h), &format!(" {text}"));
        }
    }
}

/// What stands before a column.
fn until(text: &str, column: usize) -> &str {
    let mut left = column;
    let end = text.char_indices().find(|(_, c)| {
        let units = left;
        left = left.saturating_sub(c.len_utf16());
        units == 0
    });
    &text[..end.map_or(text.len(), |(i, _)| i)]
}
