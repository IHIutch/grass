//! Runs statements and expressions. Local variables live in slots of one
//! stack.

use super::call::{misfit, place, simple_places, ArgList};
use super::hosted::Hosted;
use super::loops::Loops;
use super::messages::Said;
use super::origins::{Origins, Track};
use crate::files::{FileTree, Files, Syntax};
use crate::host::Host;
use crate::program::*;
use crate::report::Style;
use crate::sheet::{Map, Sheet};
use crate::values::builtins::{self, calc_only, string, Ask, Builtin, Does, BUILTINS};
use crate::values::calc::CalcKind;
use crate::values::signatures::{too_many, unknown_names};
use crate::values::sass_modules::{behaves_as, builtin_function, builtin_mixin, builtin_mixin_name, builtin_module, builtin_variable};
use crate::values::*;
use crate::vars::{Config, Current, Forward, Given, Member as Kind, NsRef, Used, Vars};
use crate::{Messages, Options};

/// A content block with the frame it was written in.
#[derive(Clone, Copy)]
pub(super) struct Content {
    block: u32,
    base: usize,
    outer: u32,
    sees: Current,
    /// See `Run::outer`.
    around: u32,
}

/// What a call or a load runs. A callable goes by its name.
#[derive(Clone, Copy)]
pub(super) enum Member {
    Callable(u32),
    Content,
    Use,
    Forward,
    Import,
    LoadCss,
}

/// What a template is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum As {
    Css,
    /// Strings stay as they are instead of folding newlines.
    Raw,
    Name,
}

/// Whether the text of a string without quotes may be a part of a calculation:
/// it is no `!important`, `#name`, `U+123` or `url()`.
fn is_word(text: &str) -> bool {
    let at = |i: usize| text.as_bytes().get(i).copied();
    !matches!(at(0), Some(b'!' | b'#')) && at(1) != Some(b'+') && at(3) != Some(b'(')
}

/// A call or load that has not ended, for the trace of a message.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub at: Span,
    pub runs: Member,
}

/// The point the program has reached.
pub(super) struct Run {
    pub stack: Vec<V>,
    pub base: usize,
    /// Where the frame starts in which the running callable was defined. Only
    /// one that a block defines looks there.
    pub outer: u32,
    pub ret: V,
    pub contents: Vec<Content>,
    pub content: u32,
    /// Of the names of nested declarations.
    pub prefix: String,
    pub file: u32,
    /// Outermost first. After an error it stays as it was.
    pub frames: Vec<Frame>,
    /// The files that are loading, and what loads each, if known.
    pub loading: Vec<(u32, Option<Span>)>,
    /// The modules that were loaded, and what did it first.
    pub loads: Vec<(u32, Span)>,
    /// The call of the built-in function now running.
    pub caller: u32,
    pub parsed: Vec<Parsed>,
    /// What to warn about in the file that is about to run.
    pub notices: Vec<Notice>,
    /// Where the frames of files start that a function or mixin value needs.
    pub kept: Vec<usize>,
    /// The open style rules, if messages are wanted.
    pub rules: Vec<OpenRule>,
}

/// A style rule for warnings about its selector.
#[derive(Clone, Copy)]
pub(super) struct OpenRule {
    pub node: u32,
    /// The statement, its selector and what that gave.
    pub stmt: u32,
    pub sel: Tpl,
    pub text: u32,
    /// The frame that it runs in.
    pub base: usize,
}

/// A file that was parsed in an environment.
#[derive(Clone, Copy)]
pub(super) struct Parsed {
    path: u32,
    env: u32,
    block: Block,
    slots: u32,
    /// Set if it is imported and uses modules.
    own: Option<Own>,
}

pub struct Engine<'a> {
    pub(super) files: Files<'a>,
    pub(super) v: Values<'a>,
    pub(super) vars: Vars,
    pub(super) ast: Ast,
    /// How the values of declarations are written.
    form: Form,
    pub(super) sheet: Sheet,
    pub(super) loops: Loops,
    pub(super) run: Run,
    pub(super) style: &'a Style,
    pub(super) said: Said,
    pub(super) origins: Origins,
    pub(super) hosted: Hosted<'a>,
}

/// The value of a variable, unless it has none.
#[inline(always)]
fn defined(v: V) -> R<V> {
    if v.is_undef() { error("Undefined variable.") } else { Ok(v) }
}

/// The global built-in function whose name is this text: a tagged id for
/// `V::Func`.
fn global_function(name: u32) -> Option<u32> {
    let at = name.wrapping_sub(FIRST_NAME);
    BUILTINS.get(at as usize).filter(|b| !b.name.contains('.')).map(|_| BUILTIN | at)
}

const MAX_DEPTH: usize = 400;

impl<'a> Engine<'a> {
    /// `remembered` lists what earlier runs found in `forgotten`.
    pub fn new(tree: &'a FileTree, options: &'a Options<'a>, host: &'a Host<'a>, run: u32, track: Track, remembered: &[(u32, String)], bump: &'a Bump) -> Self {
        let mut v = Values::new(bump, BUILTINS.iter().map(|b| b.name));
        v.tell = options.messages != Messages::None;
        let mut vars = Vars::new();
        vars.remembered = remembered.iter().map(|(module, name)| (*module, v.intern(name))).collect();
        Engine {
            files: Files::new(tree, options.load_paths, host),
            v,
            vars,
            ast: Ast::new(),
            form: if options.compressed { Form::Short } else { Form::Css },
            sheet: Sheet::new(options.source_map, options.compressed),
            loops: Loops::default(),
            run: Run {
                stack: Vec::with_capacity(4096),
                base: 0,
                outer: NONE,
                ret: V::Null,
                contents: Vec::with_capacity(64),
                content: NONE,
                prefix: String::new(),
                file: NONE,
                frames: Vec::with_capacity(64),
                loading: Vec::new(),
                loads: Vec::new(),
                caller: 0,
                parsed: Vec::new(),
                notices: Vec::new(),
                kept: Vec::new(),
                rules: Vec::new(),
            },
            style: &options.style,
            said: Said::new(options.messages),
            origins: Origins::new(track),
            hosted: Hosted::new(host, run),
        }
    }

    // ---- files ----------------------------------------------------------

    /// Compiles `entry`. `clash` is the error of an earlier run, if it needs
    /// this one to find its places.
    pub fn compile(&mut self, entry: &str, clash: Option<Box<Error>>) -> R<(String, Option<Map>)> {
        let Some((e, clash, at)) = clash.and_then(|e| e.clash.and_then(|c| Some((e, c, c.at?)))) else {
            return self.run(entry).map_err(|e| {
                // Something else may have been wrong before.
                let e = if e.unsupported { e } else { self.sheet.clash(&mut self.v).unwrap_or(e) };
                match e.clash {
                    Some(clash) if clash.at.is_none() => self.place_clash(e, clash),
                    _ => e,
                }
            });
        };
        self.sheet.stop = Some(at);
        match self.run(entry) {
            Err(stopped) if !stopped.unsupported => Err(self.place_clash(e, clash)),
            _ => unsupported(e.message),
        }
    }

    /// Finds the places of a clash between an `@extend` and what it extends.
    #[cold]
    fn place_clash(&self, mut e: Box<Error>, clash: Clash) -> Box<Error> {
        e.clash = None;
        e.marks = self.clash_marks(clash);
        if e.marks.is_none() {
            e.unsupported = true;
            e.message = "the places of an error about @extend and @media".to_owned();
        }
        e
    }

    fn clash_marks(&self, clash: Clash) -> Option<Marks> {
        let place = |step| self.sheet.place_of(step);
        let (about, media) = place(Step::Extend(clash.about));
        let media = self.last_query(media?)?;
        let (label, others) = match clash.against {
            Against::Extend(first) => {
                let (first, its_media) = place(Step::Extend(first));
                let its_media = self.last_query(its_media?)?;
                let others = [(media, "second extension @media"), (first, "first extension"), (its_media, "first extension @media")];
                ("second extension", others.to_vec())
            }
            Against::Rule(node, known) => {
                let (block, mut around) = place(Step::Rule(node));
                let selector = self.extended(block, known.map(|k| k.0), self.sheet.target(&self.v, clash.about))?;
                let mut others = vec![(media, "extension @media"), (selector, "extended selector")];
                if let Some((part, by)) = known {
                    around = place(Step::Extend(by)).1;
                    let (start, text) = self.before_block(block)?;
                    let (from, to, _) = selector_part(text, part as usize);
                    others.push((Span(start + from as u32, start + to as u32), "target selector"));
                }
                if let Some(around) = around {
                    others.push((self.last_query(around)?, "extended selector @media"));
                }
                ("extension", others)
            }
        };
        let others = others.into_iter().map(|(span, label)| (Place::Source(span), label.to_owned())).collect();
        Some(Marks::with(about, label, others))
    }

    /// Where the statement with this block starts, and its text up to there.
    /// None if that has comments or interpolation, which hide places.
    fn before_block(&self, block: Span) -> Option<(u32, &str)> {
        let has = |s: &Stmt| matches!(s, Stmt::Rule(_, _, b) | Stmt::AtRoot(_, _, b) | Stmt::Media(_, _, b) if *b == block);
        let i = self.ast.stmts.iter().position(has)?;
        let start = self.ast.stmt_spans[i].0;
        let shorter = self.ast.collapsed.iter().find(|c| c.0 == block.0);
        let text = self.files.sources.text(Span(start, block.0 - shorter.map_or(0, |c| c.1)));
        let skip = match self.ast.stmts[i] {
            Stmt::Rule(..) => 0,
            Stmt::AtRoot(..) => "@at-root".len(),
            _ => "@media".len(),
        };
        let plain = !["#{", "/*", "//"].iter().any(|s| text.contains(s));
        plain.then(|| (start + skip as u32, &text[skip..]))
    }

    /// Where the last query is of the `@media` with this block.
    fn last_query(&self, block: Span) -> Option<Span> {
        let (start, text) = self.before_block(block)?;
        let mut depth = 0;
        let mut queries = text.rsplit(|c| {
            depth += i32::from(c == ')') - i32::from(c == '(');
            c == ',' && depth == 0
        });
        let last = queries.next()?.trim();
        let from = start + (last.as_ptr() as usize - text.as_ptr() as usize) as u32;
        Some(Span(from, from + last.len() as u32))
    }

    /// Where the compound selector is, in the rule with this block, that an
    /// `@extend` of `target` changes. `part` says which selector in the list it
    /// is in, if that is known.
    fn extended(&self, block: Span, part: Option<u32>, target: &str) -> Option<Span> {
        let (mut start, mut text) = self.before_block(block)?;
        if let Some(part) = part {
            let (from, to, _) = selector_part(text, part as usize);
            (start, text) = (start + from as u32, &text[from..to]);
        }
        let mut depth = 0;
        let compounds = text.split(|c: char| {
            depth += i32::from(matches!(c, '(' | '[')) - i32::from(matches!(c, ')' | ']'));
            depth == 0 && matches!(c, ' ' | '\t' | '\n' | '\r' | ',' | '>' | '+' | '~')
        });
        let compounds: Vec<&str> = compounds.filter(|c| !c.is_empty()).collect();
        let has = |c: &&&str| c.match_indices(target).any(|(i, _)| !c[i + target.len()..].bytes().next().is_some_and(is_name));
        let found = if let [only] = compounds[..] { only } else { compounds.iter().find(has)? };
        let from = start + (found.as_ptr() as usize - text.as_ptr() as usize) as u32;
        Some(Span(from, from + found.len() as u32))
    }

    /// A variable that must be among `remembered`, so the compile has to start
    /// again.
    pub fn forgotten(&self) -> Option<(u32, String)> {
        self.vars.forgotten.map(|(module, sym)| (module, self.v.text(sym).to_owned()))
    }

    fn run(&mut self, entry: &str) -> R<(String, Option<Map>)> {
        if !self.files.has(entry) {
            return error(format!("no such file: {entry}"));
        }
        let path = self.v.intern(entry);
        self.vars.enter_module(path, Config::default());
        self.add_host_functions()?;
        self.run.loading.push((path, None));
        self.run_file(path, false)?;
        self.sheet.finish(&mut self.v, &self.files.sources)
    }

    /// Notes that a file starts to load, unless it is loading already.
    fn starts_loading(&mut self, id: u32, message: &str) -> R<()> {
        if let Some(&(_, before)) = self.run.loading.iter().find(|l| l.0 == id) {
            let others = before.map(|span| (Place::Source(span), "original load".to_owned()));
            return error(message).map_err(|e| self.at_loads(e, others.into_iter().collect()));
        }
        self.run.loading.push((id, self.run.frames.last().map(|f| f.at)));
        Ok(())
    }

    fn run_file(&mut self, id: u32, imported: bool) -> R<()> {
        let env = self.vars.env();
        let known = self.run.parsed.iter().find(|p| p.path == id && p.env == env).copied();
        let parsed = match known {
            Some(parsed) => parsed,
            None => {
                let file = self.files.open(&mut self.v, id)?;
                let parser = Parser::new(&mut self.v, &mut self.ast, &mut self.vars, &mut self.files, file, env, imported);
                let (block, slots, notices, own) = parser.file().map_err(|mut e| {
                    if e.unsupported {
                        e.message = format!("{}: {}", self.v.text(id), e.message);
                    }
                    e
                })?;
                let parsed = Parsed { path: id, env, block, slots, own };
                self.run.parsed.push(parsed);
                self.run.notices = notices;
                parsed
            }
        };
        if !self.run.notices.is_empty() {
            let notices = std::mem::take(&mut self.run.notices);
            self.say_notices(notices);
        }
        let file = self.switch_file(id);
        let base = self.run.base;
        let new_base = self.run.stack.len();
        self.run.stack.resize(new_base + parsed.slots as usize, V::Undef);
        self.run.base = new_base;
        match parsed.own {
            Some(own) => self.import_with_modules(parsed.block, own, None)?,
            None => _ = self.exec(parsed.block)?,
        }
        if !self.run.kept.iter().any(|&kept| kept >= new_base) {
            self.run.stack.truncate(new_base);
        } else if self.run.frames.iter().any(|f| matches!(f.runs, Member::Callable(_) | Member::Content)) {
            return unsupported("a reference to a callable of a block in a file that a mixin loads");
        }
        self.run.base = base;
        self.switch_file(file);
        Ok(())
    }

    /// Says which file runs now. Returns the one that did.
    fn switch_file(&mut self, id: u32) -> u32 {
        self.sheet.plain = id != NONE && self.files.syntax(&self.v, id) == Syntax::Css;
        std::mem::replace(&mut self.run.file, id)
    }

    /// Runs an imported file that uses modules. `inline` is the `@import` if
    /// that is in a block.
    #[cold]
    #[inline(never)]
    fn import_with_modules(&mut self, block: Block, own: Own, inline: Option<u32>) -> R<()> {
        let mut config = None;
        if own.forwards {
            let mut locals = Vec::new();
            if let Some(id) = inline {
                let visible = self.ast.inlines[id as usize].visible;
                for i in (visible.start..visible.start + visible.len).step_by(2) {
                    let (sym, sight) = (self.ast.extra[i as usize], self.ast.extra[i as usize + 1]);
                    let (slot, _) = self.found_in_sight(sight);
                    if slot != NONE {
                        let value = self.local(slot);
                        let origin = self.origins.of_local(self.run.base + slot as usize);
                        locals.push(Given { sym, value, at: Span(0, 0), origin });
                    }
                }
            }
            let origins = &self.origins;
            config = Some(self.vars.implicit_config(&self.v, locals, |slot| origins.of_global(slot))?);
        }
        let before = self.vars.start_import(own.env, config);
        if own.user {
            self.sheet.start_part();
        }
        self.exec(block)?;
        let part = own.user.then(|| self.sheet.end_part());
        let forwarded = self.vars.end_import(own.env, before, inline.is_some());
        if let (Some((count, names)), Some(id)) = (forwarded, inline) {
            let Inline { here, callables_here, visible, before, .. } = self.ast.inlines[id as usize];
            for i in (callables_here.start as usize..(callables_here.start + callables_here.len) as usize).step_by(2) {
                let (name, slot) = (self.ast.extra[i], self.ast.extra[i + 1]);
                let member = if name & MIXIN != 0 { Kind::Mixin } else { Kind::Function };
                if names.contains(&(member, name & !MIXIN)) {
                    self.set_local(slot, V::Undef);
                }
            }
            if self.local(before).is_undef() {
                self.set_local(before, V::Num(0, count as f64));
            }
            for i in (here.start as usize..(here.start + here.len) as usize).step_by(2) {
                let (sym, slot) = (self.ast.extra[i], self.ast.extra[i + 1]);
                if !names.contains(&(Kind::Var, sym)) || self.local(slot).is_undef() {
                    continue;
                }
                self.set_local(slot, V::Undef);
                let outside = self.ast.parts(visible).chunks(2).find(|n| n[0] == sym).map(|n| n[1]);
                let outside = outside.is_some_and(|sight| self.found_in_sight(sight).0 != NONE);
                let global = self.vars.slot(self.vars.module(), Kind::Var, sym);
                if outside || !self.vars.read(global).is_undef() {
                    // Which one Dart Sass finds depends on what it looked at last.
                    return unsupported("@import of a file that forwards a variable of the block and one around it");
                }
            }
        }
        match part {
            Some(part) => self.sheet.print_part(&mut self.v, part).map_err(|e| self.at_load(e)),
            None => Ok(()),
        }
    }

    /// Finds the file for the last load, which is in the file `from`.
    fn resolve(&mut self, from: u32, url: u32, import: bool) -> R<u32> {
        let found = self.files.find(&mut self.v, from, url, import);
        found.map_err(|e| self.at_load(e))
    }

    /// Runs the file of an `@import` in a block, which is a part of that.
    #[cold]
    #[inline(never)]
    fn inline(&mut self, id: u32, at: Span) -> R<()> {
        self.enter(at, Member::Import)?;
        let file = &mut self.ast.inlines[id as usize];
        let (path, body, own, failed) = (file.path, file.body, file.own, file.failed.clone());
        if path != NONE {
            self.starts_loading(path, "This file is already being loaded.")?;
        }
        if let Some(e) = failed {
            return Err(self.at_load(e));
        }
        let notices = std::mem::take(&mut self.ast.inlines[id as usize].notices);
        self.say_notices(notices);
        let file = self.switch_file(path);
        match own {
            Some(own) => self.import_with_modules(body, own, Some(id))?,
            None => _ = self.exec(body)?,
        }
        self.switch_file(file);
        self.run.loading.pop();
        self.run.frames.pop();
        Ok(())
    }

    // ---- modules --------------------------------------------------------

    fn use_module(&mut self, id: u32, at: Span) -> R<()> {
        let u = self.ast.uses[id as usize];
        if let Some(name) = self.v.text(u.url).strip_prefix("sass:").and_then(builtin_module) {
            return self.vars.use_built_in(&mut self.v, u.name, name);
        }
        let mut config = Config::default();
        if u.with_len > 0 {
            let mut values = Vec::with_capacity(u.with_len as usize);
            for i in 0..u.with_len {
                values.push(self.given(u.with + i * WITH)?);
            }
            config = self.vars.configure(values, at);
        }
        self.enter(at, Member::Use)?;
        let (module, left, first) = self.load(self.run.file, u.url, config, false)?;
        self.sheet.uses(module, first);
        self.vars.use_module(&self.v, u.name, module, at).map_err(|e| self.at_load(e))?;
        self.run.frames.pop();
        left.check_used()
    }

    fn forward_module(&mut self, id: u32, at: Span) -> R<()> {
        let u = self.ast.uses[id as usize];
        let names = self.ast.extra[u.names as usize..(u.names + u.names_len) as usize].to_vec();
        let rule = Forward { prefix: u.name, names: &names, show: u.show, hide: u.hide, at };
        let mut passed = self.vars.pass_config(&mut self.v, rule);
        for i in 0..u.with_len {
            let at = (u.with + i * WITH) as usize;
            let (sym, default) = (self.ast.extra[at], self.ast.extra[at + 2] != 0);
            if self.vars.needs_value(&mut passed, sym, default, rule.at) {
                passed.set(self.given(at as u32)?);
            }
        }
        self.enter(at, Member::Forward)?;
        let (module, left, first) = self.load(self.run.file, u.url, passed.take_config(), false)?;
        if let Err(e) = self.vars.forward(&mut self.v, rule, module, &passed, left) {
            if e.marks.is_some() || e.message.starts_with("This variable was not declared") {
                // It is not about what was loaded.
                self.run.frames.pop();
            }
            return Err(self.at_load(e));
        }
        self.run.frames.pop();
        self.sheet.uses(module, first);
        Ok(())
    }

    /// Evaluates what `extra[at..]` says that a `with` gives.
    fn given(&mut self, at: u32) -> R<Given> {
        let [sym, e, _, start, end] = self.ast.extra[at as usize..][..WITH as usize] else { unreachable!() };
        let v = self.expr(e)?;
        let value = self.plain(v, e);
        let origin = if self.origins.on { self.origin_of(e) } else { NONE };
        Ok(Given { sym, value, at: Span(start, end), origin })
    }

    /// Runs the module unless it ran before. Returns it, the configuration
    /// that nothing used and whether it ran now. `named` is whether messages
    /// name the module.
    pub(super) fn load(&mut self, from: u32, url: u32, config: Config, named: bool) -> R<(u32, Config, bool)> {
        let id = self.resolve(from, url, false)?;
        let what = |engine: &Self| {
            if named {
                engine.style.path(engine.v.text(id))
            } else {
                "this module".to_owned()
            }
        };
        self.starts_loading(id, &format!("Module loop: {} is already being loaded.", what(self)))?;
        let loaded = self.vars.loaded(id, &config).map_err(|mut e| {
            if named {
                e.message = e.message.replace("This module", &what(self));
            }
            let first = self.run.loads.iter().find(|l| l.0 == id);
            let first = first.map(|l| (Place::Source(l.1), "original load".to_owned()));
            let from = config.passed_from.map(|at| (Place::Source(at), "configuration".to_owned()));
            self.at_loads(e, first.into_iter().chain(from).collect())
        })?;
        if let Some(module) = loaded {
            self.run.loading.pop();
            return Ok((module, config, false));
        }
        self.vars.enter_module(id, config);
        self.sheet.enter_module();
        let module = self.vars.module();
        self.run_file(id, false)?;
        self.sheet.leave_module();
        self.run.loading.pop();
        self.run.loads.push((id, self.run.frames[self.run.frames.len() - 1].at));
        Ok((module, self.vars.leave_module(&mut self.v), true))
    }

    // ---- statements -----------------------------------------------------

    /// Runs statements. True when `@return` ended them.
    fn exec(&mut self, block: Block) -> R<bool> {
        for i in block.start..block.start + block.len {
            match self.statement(i) {
                Ok(false) => {}
                Ok(true) => return Ok(true),
                Err(e) => return Err(located(e, self.ast.stmt_spans[i as usize])),
            }
        }
        Ok(false)
    }

    /// Runs one statement. True if it was or held `@return`.
    #[inline(always)]
    fn statement(&mut self, i: u32) -> R<bool> {
        match self.ast.stmts[i as usize] {
            Stmt::Decl(d) => self.declaration(d, i)?,
            Stmt::SetLocal(slot, e) => {
                let v = self.operand(e)?;
                let v = self.plain(v, e);
                self.note_local(slot, e);
                self.set_local(slot, v);
            }
            Stmt::DefaultLocal(slot, e) => {
                if self.local(slot).is_unset() {
                    let v = self.operand(e)?;
                    let v = self.plain(v, e);
                    self.note_local(slot, e);
                    self.set_local(slot, v);
                }
            }
            Stmt::SetGlobal(mut slot, e) => {
                let v = self.operand(e)?;
                let v = self.plain(v, e);
                slot = self.vars.assigned(&self.v, slot)?;
                self.note_global(slot, e);
                self.vars.set(slot, v);
            }
            Stmt::DefaultGlobal(mut slot, e, top) => {
                if let Some((v, origin)) = top.then(|| self.vars.take_configured(slot)).flatten() {
                    let slot = self.vars.assigned(&self.v, slot)?;
                    self.note_global_origin(slot, origin);
                    self.vars.set(slot, v);
                    return Ok(false);
                }
                slot = self.vars.assigned(&self.v, slot)?;
                if self.vars.read(slot).is_unset() {
                    let v = self.operand(e)?;
                    let v = self.plain(v, e);
                    self.note_global(slot, e);
                    self.vars.set(slot, v);
                }
            }
            Stmt::SetMaybe(id) => self.set_maybe(id)?,
            Stmt::SetSight(id) => self.set_sight(id)?,
            stmt @ (Stmt::Remember(..) | Stmt::RememberDefault(..) | Stmt::Forget(..)) => self.keep_up(stmt)?,
            Stmt::NewGlobal(slot, sight, top) => {
                let mut at = self.ast.stmt_spans[i as usize + 1];
                if at == Span(0, 0) {
                    at = self.ast.stmt_spans[i as usize + 2];
                }
                let set = sight != NONE && !self.peek(sight).map_err(|e| located(e, at))?.is_unset()
                    || matches!(self.ast.stmts[i as usize + 1], Stmt::DefaultGlobal(_, _, true) | Stmt::RememberDefault(..))
                        && self.vars.is_configured(slot);
                if !set && matches!(self.vars.variable(&self.v, slot), Ok(v) if v.is_undef()) {
                    let source = self.files.sources.text(at);
                    let name = &source[..1 + source[1..].bytes().position(|c| !is_name(c)).unwrap_or(0)];
                    self.say_new_global(name, top, at);
                }
            }
            Stmt::DropForwards(slot) => {
                if let K::Num(_, before) = self.local(slot).k() {
                    self.vars.drop_forwards(before as usize);
                }
            }
            Stmt::Clear(slot) => self.set_local(slot, V::Undef),
            Stmt::Rule(sel, body, span) => self.style_rule(sel, body, span, i)?,
            Stmt::If(start, count) => {
                for c in 0..count {
                    let at = (start + c * 3) as usize;
                    let cond = self.ast.extra[at];
                    if cond == NONE || truthy(self.expr(cond)?) {
                        let body = Block { start: self.ast.extra[at + 1], len: self.ast.extra[at + 2] };
                        if self.exec(body)? {
                            return Ok(true);
                        }
                        break;
                    }
                }
            }
            Stmt::Include(call) => self.include(call)?,
            Stmt::Return(e) => {
                let v = self.operand(e)?;
                self.run.ret = self.plain(v, e);
                return Ok(true);
            }
            Stmt::Each(id) => {
                if self.each(id)? {
                    return Ok(true);
                }
            }
            Stmt::For(id) => {
                if self.for_loop(id)? {
                    return Ok(true);
                }
            }
            Stmt::While(cond, body) => {
                if !self.origins.on && self.loops.run(&self.ast, &mut self.run.stack[self.run.base..], cond, body) {
                    return Ok(false);
                }
                while truthy(self.expr(cond)?) {
                    if self.exec(body)? {
                        return Ok(true);
                    }
                }
            }
            Stmt::Content(call) => self.content(call)?,
            Stmt::Media(query, body, span) => self.media_rule(query, body, span, i)?,
            Stmt::Supports(cond, body, span) => {
                let text = self.text_of(cond)?;
                self.not_in_declaration("At-rules")?;
                self.says_from(i, |engine, at| engine.after_name(at));
                self.sheet.open_supports(&mut self.v, text, span)?;
                self.inside(body)?;
            }
            Stmt::At(id) => self.at_rule(id, i)?,
            Stmt::AtRoot(sel, body, span) => {
                let opened = self.sheet.open_root(&self.v, None)?;
                if sel.len == 0 {
                    self.exec(body)?;
                } else {
                    self.style_rule(sel, body, span, i)?;
                }
                if opened {
                    self.sheet.close();
                }
            }
            Stmt::AtRootQuery(query, body) => {
                let query = self.name_of(query)?;
                if self.sheet.open_root(&self.v, Some(query))? {
                    self.inside(body)?;
                } else {
                    self.exec(body)?;
                }
            }
            Stmt::Import(url) => {
                self.enter(self.ast.stmt_spans[i as usize], Member::Import)?;
                let id = self.resolve(self.run.file, url, true)?;
                self.starts_loading(id, "This file is already being loaded.")?;
                self.run_file(id, true)?;
                self.run.loading.pop();
                self.run.frames.pop();
            }
            Stmt::Inline(id) => self.inline(id, self.ast.stmt_spans[i as usize])?,
            Stmt::CssImport(text, span) => {
                let text = self.text_of(text)?;
                let text = format!("@import {}", self.v.text(text));
                let text = self.v.intern(&text);
                self.sheet.comes_from(span.0, span.0);
                self.sheet.import(text, span);
            }
            Stmt::CustomDecl(d) => self.custom_declaration(d, i)?,
            Stmt::NestedDecl(d, body) => {
                if self.ast.decls[d as usize].value != NONE {
                    self.declaration(d, i)?;
                }
                self.check_declaration()?;
                let name = self.name_of(self.ast.decls[d as usize].name)?;
                let old = self.run.prefix.clone();
                self.run.prefix = format!("{old}{}-", self.v.text(name));
                self.exec(body)?;
                self.run.prefix = old;
            }
            Stmt::Comment(id) => self.comment(id)?,
            Stmt::Extend(text, optional) => {
                let span = self.ast.stmt_spans[i as usize];
                if self.v.tell {
                    self.extender(span)?;
                }
                let target = self.name_of(text)?;
                self.sheet
                    .extend(&mut self.v, target, optional, span)
                    .map_err(|e| self.in_template(e, text, i))?;
            }
            Stmt::Warn(e) | Stmt::Debug(e) => {
                let v = self.operand(e)?;
                if !matches!(v.k(), K::Str(..)) && matches!(self.ast.stmts[i as usize], Stmt::Warn(_)) {
                    let mut text = Vec::new();
                    let written = self.v.write(&mut text, v, Form::Css, true);
                    written.map_err(|error| located(error, self.ast.outer_span(e)))?;
                }
                self.vars.impure();
                if self.v.tell {
                    let at = self.ast.stmt_spans[i as usize];
                    match self.ast.stmts[i as usize] {
                        Stmt::Warn(_) => self.warn(v, at),
                        _ => self.debug(v, at),
                    }
                }
            }
            Stmt::Error(e) => {
                let v = self.operand(e)?;
                return error(self.v.show(v)).map_err(|mut e| {
                    e.thrown = true;
                    e
                });
            }
            Stmt::DefineMixin(slot, id) => self.vars.define(Kind::Mixin, slot, id),
            Stmt::DefineFunction(slot, id) => self.vars.define(Kind::Function, slot, id),
            Stmt::DefineLocal(slot, id) => self.define_local(slot, id)?,
            Stmt::SetNs(r, e, default) => {
                let name = self.ast.ns_refs[r as usize];
                if default && !matches!(self.vars.read(self.vars.named_assigned(&self.v, name)?).k(), K::Null) {
                    return Ok(false);
                }
                // Even if there is no such variable.
                let v = self.operand(e)?;
                let slot = self.vars.named_assigned(&self.v, name)?;
                let v = self.plain(v, e);
                self.note_global(slot, e);
                self.vars.set(slot, v);
            }
            Stmt::SetBuiltIn(e, default) => {
                if !default {
                    self.operand(e)?;
                    return error("Cannot modify built-in variable.");
                }
            }
            Stmt::Use(id) => self.use_module(id, self.ast.stmt_spans[i as usize])?,
            Stmt::Forward(id) => self.forward_module(id, self.ast.stmt_spans[i as usize])?,
        }
        Ok(false)
    }

    /// Defines a function or mixin in a block.
    #[cold]
    #[inline(never)]
    fn define_local(&mut self, slot: u32, mut id: u32) -> R<()> {
        let base = self.run.base as u32;
        let mut callable = self.ast.callables[id as usize];
        if callable.outer == base && callable.taken {
            return unsupported("a reference to a callable of a block that runs again");
        }
        if callable.outer == NONE {
            self.ast.callables[id as usize].outer = base;
        } else if callable.outer != base {
            (callable.outer, callable.taken) = (base, false);
            id = self.ast.callables.len() as u32;
            self.v.name_callable(callable.name);
            self.ast.callables.push(callable);
        }
        self.vars.capture(id);
        self.set_local(slot, V::Func(id));
        Ok(())
    }

    #[inline]
    fn local(&self, slot: u32) -> V {
        self.run.stack[self.run.base + slot as usize]
    }
    #[inline]
    fn set_local(&mut self, slot: u32, v: V) {
        self.run.stack[self.run.base + slot as usize] = v;
    }

    /// Where a slot is on the stack that may be marked `OUTER`.
    pub(super) fn place_of(&self, slot: u32) -> usize {
        let base = if slot & OUTER == 0 { self.run.base } else { self.run.outer as usize };
        base + (slot & !OUTER) as usize
    }

    fn set_maybe(&mut self, id: u32) -> R<()> {
        let m = self.ast.maybes[id as usize];
        let local = self.local(m.slot);
        if m.default {
            let now = if local.is_undef() { self.variable(m.global)? } else { local };
            if !now.is_unset() {
                return Ok(());
            }
        }
        let v = self.expr(m.value)?;
        let v = self.plain(v, m.value);
        // Flow control at the top level sets globals that exist already.
        let existed = m.flow && !self.vars.read(m.global).is_undef();
        if m.flow && !existed && !matches!(self.vars.variable(&self.v, m.global), Ok(v) if v.is_undef()) {
            // It comes from a module used with `as *`. Dart Sass makes a local
            // or a global one, depending on what ran.
            return self.vars.must_remember_slot(m.global);
        }
        if existed && local.is_undef() {
            self.note_global(m.global, m.value);
            self.vars.set(m.global, v);
        } else {
            self.note_local(m.slot, m.value);
            self.set_local(m.slot, v);
        }
        Ok(())
    }

    // ---- variables that may not exist -----------------------------------

    /// What Dart Sass remembers about a name: nothing, or whether it found the
    /// global one.
    #[cold]
    #[inline(never)]
    fn remembered(&mut self, state: u32) -> V {
        if state & REMEMBERED != 0 { self.vars.read(state & !REMEMBERED) } else { self.local(state) }
    }

    #[cold]
    #[inline(never)]
    fn remember(&mut self, state: u32, what: V) {
        if state & REMEMBERED != 0 {
            self.vars.set(state & !REMEMBERED, what);
        } else {
            self.set_local(state, what);
        }
    }

    /// Runs one of the statements about what Dart Sass remembers.
    #[cold]
    #[inline(never)]
    fn keep_up(&mut self, stmt: Stmt) -> R<()> {
        match stmt {
            Stmt::Remember(state, global) => {
                if !global || self.remembered(state).is_undef() {
                    self.remember(state, V::Bool(global));
                }
            }
            Stmt::RememberDefault(state, slot) => {
                let elsewhere = self.vars.read(slot).is_undef() && !self.vars.is_configured(slot);
                if !elsewhere || self.vars.variable(&self.v, slot)?.is_unset() {
                    self.remember(state, V::Bool(true));
                }
            }
            Stmt::Forget(state, slot) => {
                if slot == NONE || !self.local(slot).is_undef() {
                    self.remember(state, V::Undef);
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    /// The first local variable of a sight that exists. None if there is none,
    /// or if Dart Sass goes to the global one because it remembers that.
    fn local_in_sight(&mut self, sight: Sight) -> Option<u32> {
        if sight.state != NONE && matches!(self.remembered(sight.state).k(), K::Bool(true)) {
            return None;
        }
        let slots = sight.slots as usize..(sight.slots + sight.len) as usize;
        self.ast.extra[slots].iter().copied().find(|&slot| !self.run.stack[self.place_of(slot)].is_undef())
    }

    /// The local or the global slot of a sight that has the variable now. See
    /// `place_of`.
    #[cold]
    #[inline(never)]
    pub(super) fn found_in_sight(&mut self, sight: u32) -> (u32, u32) {
        let sight = self.ast.sights[sight as usize];
        (self.local_in_sight(sight).unwrap_or(NONE), sight.global)
    }

    /// The value of the variable in sight, or Undef.
    #[cold]
    #[inline(never)]
    fn peek(&mut self, sight: u32) -> R<V> {
        let sight = self.ast.sights[sight as usize];
        match self.local_in_sight(sight) {
            Some(slot) => Ok(self.run.stack[self.place_of(slot)]),
            None if sight.global == NONE => Ok(V::Undef),
            None => self.variable(sight.global),
        }
    }

    /// The same, and remembers where it was.
    #[cold]
    #[inline(never)]
    fn look(&mut self, id: u32) -> R<V> {
        let v = self.peek(id)?;
        let sight = self.ast.sights[id as usize];
        if sight.state != NONE {
            if self.local_in_sight(sight).is_some() {
                self.remember(sight.state, V::Bool(false));
            } else if !self.vars.read(sight.global).is_undef() {
                self.remember(sight.state, V::Bool(true));
            }
        }
        Ok(v)
    }

    #[cold]
    #[inline(never)]
    fn set_sight(&mut self, id: u32) -> R<()> {
        let set = self.ast.set_sights[id as usize];
        if set.default && !self.look(set.sight)?.is_unset() {
            return Ok(());
        }
        let v = self.expr(set.value)?;
        let v = self.plain(v, set.value);
        let sight = self.ast.sights[set.sight as usize];
        if set.global {
            let slot = self.vars.assigned(&self.v, set.own)?;
            self.note_global(slot, set.value);
            self.vars.set(slot, v);
            if sight.state != NONE && self.remembered(sight.state).is_undef() {
                self.remember(sight.state, V::Bool(true));
            }
            return Ok(());
        }
        let mut slot = self.local_in_sight(sight);
        if slot.is_none() && sight.global != NONE && self.vars.read(sight.global).is_undef() {
            let sym = self.vars.name_of(sight.global);
            if let Some(slot) = self.vars.assigned_in_blocks(sym) {
                self.note_global(slot, set.value);
                self.vars.set(slot, v);
                return Ok(());
            }
        }
        if slot.is_none() && set.flow && sight.global != NONE {
            // Flow control at the top level sets globals that exist already.
            let remembered = sight.state != NONE && matches!(self.remembered(sight.state).k(), K::Bool(true));
            if remembered || !self.vars.read(sight.global).is_undef() {
                self.note_global(sight.global, set.value);
                self.vars.set(sight.global, v);
                if sight.state != NONE {
                    self.remember(sight.state, V::Bool(true));
                }
                return Ok(());
            }
            if sight.state == NONE && !matches!(self.vars.variable(&self.v, sight.global), Ok(v) if v.is_undef()) {
                return self.vars.must_remember_slot(sight.global);
            }
        }
        let at = self.place_of(*slot.get_or_insert(set.own));
        if self.origins.on {
            let origin = self.origin_of(set.value);
            self.origins.note(at, origin);
        } else if at < self.run.base && self.origins.track == Track::Rules {
            self.origins.missed = true;
        }
        self.run.stack[at] = v;
        if sight.state != NONE {
            self.remember(sight.state, V::Bool(false));
        }
        Ok(())
    }

    // ---- loops ----------------------------------------------------------

    fn each(&mut self, id: u32) -> R<bool> {
        let each = self.ast.eaches[id as usize];
        let v = self.expr(each.list)?;
        // The body can change the variable that holds the list.
        let origin = if self.origins.on { self.origin_of(each.list) } else { NONE };
        let slot = |e: &Self, i: u32| e.ast.extra[(each.vars + i) as usize];
        if let (K::Map(m), 2) = (v.k(), each.vars_len) {
            for entry in self.v.map_at(m).entries() {
                let (a, b) = (slot(self, 0), slot(self, 1));
                self.set_item(a, entry.key, each.list, origin);
                self.set_item(b, entry.value, each.list, origin);
                if self.exec(each.body)? {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        let list = self.v.as_list(v);
        for &item in list.items() {
            if each.vars_len == 1 {
                let s = slot(self, 0);
                self.set_item(s, item, each.list, origin);
            } else {
                let parts = self.v.as_list(item);
                for i in 0..each.vars_len {
                    let v = parts.items().get(i as usize).copied().unwrap_or(V::Null);
                    let s = slot(self, i);
                    self.set_item(s, v, each.list, origin);
                }
            }
            if self.exec(each.body)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Sets a variable of `@each` to `v`, which comes out of the list `e`. If
    /// origins are tracked, that has this one.
    #[inline(always)]
    fn set_item(&mut self, slot: u32, mut v: V, e: u32, origin: u32) {
        if let K::Slash(_) = v.k() {
            let at = if origin == NONE { self.written_at(e) } else { self.origin_place(origin) };
            v = self.say_slash(v, at);
        }
        if self.origins.on {
            self.origins.note(self.run.base + slot as usize, origin);
        }
        self.set_local(slot, v);
    }

    fn for_loop(&mut self, id: u32) -> R<bool> {
        let f = self.ast.fors[id as usize];
        let first = self.expr(f.from)?;
        let (unit, from) = self.v.number(first, "").map_err(|e| located(e, self.ast.outer_span(f.from)))?;
        let last = self.expr(f.to)?;
        let (to_unit, mut to) = self.v.number(last, "").map_err(|e| located(e, self.ast.outer_span(f.to)))?;
        let integer = |engine: &Self, v: V, n: f64, e: u32| match fuzzy_int(n) {
            Some(n) => Ok(n),
            None => {
                let message = format!("{} is not an int.", engine.v.show(v));
                error_at(message, Marks::at(engine.ast.outer_span(e)))
            }
        };
        let from = integer(self, first, from, f.from)?;
        if to_unit != unit && unit != 0 && to_unit != 0 {
            let Some(factor) = self.v.unit_factor(to_unit, unit) else {
                let failed = self.v.not_convertible(last, unit);
                return failed.map_err(|e| located(e, self.ast.outer_span(f.to)));
            };
            to *= factor;
        }
        let to = integer(self, V::Num(unit, to), to, f.to)?;
        let step = if from > to { -1 } else { 1 };
        let mut count = (to - from).abs() + i64::from(f.inclusive);
        let mut i = from;
        let origin = if self.origins.on { self.origin_of(f.from) } else { NONE };
        while count > 0 {
            if self.origins.on {
                self.origins.note(self.run.base + f.slot as usize, origin);
            }
            self.set_local(f.slot, V::Num(unit, i as f64));
            if self.exec(f.body)? {
                return Ok(true);
            }
            i += step;
            count -= 1;
        }
        Ok(false)
    }

    // ---- text -----------------------------------------------------------

    /// Evaluates a template and interns it.
    fn text_of(&mut self, t: Tpl) -> R<u32> {
        self.text_as(t, As::Css)
    }

    /// The same for a name or a selector, where colors make no sense.
    fn name_of(&mut self, t: Tpl) -> R<u32> {
        self.text_as(t, As::Name)
    }

    #[inline(always)]
    fn text_as(&mut self, t: Tpl, what: As) -> R<u32> {
        if t.len == 0 {
            return Ok(0);
        }
        let first = self.ast.extra[t.start as usize];
        if t.len == 1 && first & EXPR == 0 {
            return Ok(first);
        }
        self.template(t, what)
    }

    fn template(&mut self, t: Tpl, what: As) -> R<u32> {
        let mark = self.v.draft();
        self.append_template(t, what)?;
        Ok(self.v.intern_draft(mark))
    }

    pub(super) fn append_template(&mut self, t: Tpl, what: As) -> R<()> {
        for i in t.start..t.start + t.len {
            let part = self.ast.extra[i as usize];
            if part & EXPR == 0 {
                self.v.draft_text(part);
            } else {
                let v = self.operand(part & !EXPR)?;
                match v.k() {
                    K::Str(_, id) if what == As::Raw => self.v.draft_text(id),
                    K::Color(_) if what == As::Name && self.v.tell => {
                        self.say_color(v, part & !EXPR);
                        self.print(v, false, part & !EXPR)?;
                    }
                    _ => self.print(v, false, part & !EXPR)?,
                }
            }
        }
        Ok(())
    }

    /// Appends a value as CSS. It is that of the expression `e`.
    #[inline]
    fn print(&mut self, v: V, quoted: bool, e: u32) -> R<()> {
        self.v.draft_value(v, Form::Css, quoted).map_err(|error| located(error, self.ast.outer_span(e)))
    }

    /// Appends an item of a list. Reports whether it is blank.
    #[inline(always)]
    fn append_item(&mut self, item: u32, form: Form) -> R<bool> {
        if let Some(empty) = self.append_direct(item, form)? {
            return Ok(empty);
        }
        let v = self.operand(item)?;
        let empty = self.v.is_blank(v);
        if !empty {
            self.v.draft_value(v, form, true)?;
        }
        Ok(empty)
    }

    /// Appends an expression as CSS without making a value of it first, for
    /// the kinds that would only build a string or list to print once.
    /// Reports whether it is blank, or None if the expression is another kind
    /// and was not evaluated.
    fn append_direct(&mut self, e: u32, form: Form) -> R<Option<bool>> {
        if cfg!(feature = "no-direct-printing") {
            return Ok(None);
        }
        let mark = self.v.draft();
        match self.ast.exprs[e as usize] {
            Expr::Text(false, t) => {
                self.append_template(t, As::Raw)?;
                self.v.draft_as_unquoted(mark, form);
                Ok(Some(self.v.draft() == mark))
            }
            Expr::List(l) => {
                let l = self.ast.lists[l as usize];
                let sep: &[u8] = match l.sep {
                    Sep::Space => b" ",
                    Sep::Comma if form == Form::Short => b",",
                    Sep::Comma => b", ",
                    _ => return Ok(None),
                };
                if l.brackets || l.len == 0 {
                    return Ok(None);
                }
                let mut blank = true;
                for i in 0..l.len {
                    let at = self.v.draft();
                    if !blank {
                        self.v.draft_bytes(sep);
                    }
                    let item = self.ast.extra[(l.start + i) as usize];
                    let empty = match self.append_item(item, form) {
                        Ok(empty) => empty,
                        Err(error) => return Err(self.evaluate_rest(error, l, i + 1)),
                    };
                    if empty {
                        self.v.cut_draft(at);
                    }
                    blank &= empty;
                }
                Ok(Some(blank))
            }
            Expr::Call(c) => {
                let call = self.ast.calls[c as usize];
                let plain = call.whose == Whose::Global
                    && call.slot != NONE
                    && self.callee(Kind::Function, &call).map_err(|error| located(error, self.ast.expr_spans[e as usize]))? == NONE
                    && call.sym.wrapping_sub(FIRST_NAME) as usize >= BUILTINS.len()
                    && self.hosted.find(call.sym).is_none()
                    && !self.v.text(call.name).bytes().any(|b| b.is_ascii_uppercase());
                if !plain {
                    return Ok(None);
                }
                self.append_plain_call(call.name, &call.args, e)?;
                Ok(Some(false))
            }
            _ => Ok(None),
        }
    }

    // ---- output statements ----------------------------------------------

    fn check_declaration(&self) -> R<()> {
        if !self.sheet.takes_declarations() {
            return error("Declarations may only be used within style rules.");
        }
        Ok(())
    }

    /// Fails inside the braces of `font: { ... }`.
    fn not_in_declaration(&self, what: &str) -> R<()> {
        if !self.run.prefix.is_empty() {
            return error(format!("{what} may not be used within nested declarations."));
        }
        Ok(())
    }

    fn declaration(&mut self, id: u32, i: u32) -> R<()> {
        self.check_declaration()?;
        let d = self.ast.decls[id as usize];
        let mark = self.v.draft();
        self.append_template(d.name, As::Name)?;
        let name_end = self.v.draft();
        let form = self.form;
        let direct = match self.append_direct(d.value, form) {
            Ok(direct) => direct,
            Err(e) => return self.unprintable(e, d, mark, name_end),
        };
        if let Some(blank) = direct {
            if blank && !self.prints_blank(mark) {
                self.v.cut_draft(mark);
                return Ok(());
            }
            self.declaration_from(d.value, i);
            self.print_declaration(mark, name_end, b": ", d.span);
            return Ok(());
        }
        let v = self.expr(d.value)?;
        if self.v.is_blank(v) && self.v.as_map(v).is_none_or(|m| m.len != 0) && !self.prints_blank(mark) {
            self.v.cut_draft(mark);
            return Ok(());
        }
        if let Err(e) = self.v.draft_value(v, form, true) {
            return self.unprintable(e, d, mark, name_end);
        }
        self.declaration_from(d.value, i);
        self.print_declaration(mark, name_end, b": ", d.span);
        Ok(())
    }

    /// Whether the declaration whose name sits in the scratch text after `mark`
    /// is printed without a value. Only custom properties are.
    #[cold]
    fn prints_blank(&self, mark: usize) -> bool {
        if self.run.prefix.is_empty() {
            self.v.drafted(mark..).starts_with(b"--")
        } else {
            self.run.prefix.starts_with("--")
        }
    }

    /// Says where the declaration `i` and its value `e` come from.
    #[inline(always)]
    fn declaration_from(&mut self, e: u32, i: u32) {
        self.says_from(i, |engine, _| engine.written_at(e).0);
    }

    /// Prints the name and value that sit in the scratch text after `mark`.
    pub(super) fn print_declaration(&mut self, mark: usize, name_end: usize, colon: &[u8], span: Span) {
        let text = self.v.drafted(mark..);
        let (name, value) = text.split_at(name_end - mark);
        self.sheet.declaration([self.run.prefix.as_bytes(), name], colon, value, span);
        self.v.cut_draft(mark);
    }

    fn custom_declaration(&mut self, id: u32, i: u32) -> R<()> {
        self.check_declaration()?;
        if !self.run.prefix.is_empty() {
            return error("Declarations whose names begin with \"--\" may not be nested.");
        }
        let d = self.ast.decls[id as usize];
        let Expr::Text(_, value) = self.ast.exprs[d.value as usize] else { unreachable!() };
        let mark = self.v.draft();
        self.append_template(d.name, As::Name)?;
        let name_end = self.v.draft();
        self.append_template(value, As::Raw)?;
        let text = self.v.drafted(name_end..);
        if text.contains(&b'\n') {
            let text = std::str::from_utf8(text).unwrap();
            let text = if self.form == Form::Short {
                fold(text)
            } else {
                let start = self.ast.stmt_spans[i as usize].0;
                unindent(text, self.files.sources.place(start).2.column)
            };
            self.v.cut_draft(name_end);
            self.v.draft_bytes(text.as_bytes());
        }
        self.declaration_from(d.value, i);
        self.print_declaration(mark, name_end, b":", d.span);
        Ok(())
    }

    fn comment(&mut self, id: u32) -> R<()> {
        if self.vars.in_function() {
            return Ok(());
        }
        let c = self.ast.comments[id as usize];
        let text = self.text_of(c.text)?;
        let s = self.v.text(text);
        if s.starts_with("/*# sourceMappingURL=") || s.starts_with("/*# sourceURL=") {
            return unsupported("source map comments");
        }
        self.sheet.comment(s, c.column as usize, c.span);
        Ok(())
    }

    /// Runs a rule, which is the statement `i`.
    fn style_rule(&mut self, sel: Tpl, body: Block, span: Span, i: u32) -> R<()> {
        self.not_in_declaration("Style rules")?;
        let text = self.name_of(sel)?;
        self.says_from(i, |_, _| 0);
        if self.sheet.maps() && matches!(self.ast.stmts[i as usize], Stmt::AtRoot(..)) {
            // The rule starts after that.
            let start = self.after_name(self.ast.stmt_spans[i as usize].0);
            self.sheet.comes_from(start, start);
        }
        if self.sheet.in_keyframes() {
            self.sheet.open_keyframe(&mut self.v, text, span).map_err(|e| self.in_template(e, sel, i))?;
            return self.inside(body);
        }
        if let Some(start) = self.sheet.maps().then(|| self.start_of_value(sel)).flatten() {
            self.sheet.comes_from(start, start);
        }
        self.sheet.open_rule(&mut self.v, text, span).map_err(|e| self.in_selector(e, text, sel, i))?;
        let (node, base) = (self.sheet.rule_node(), self.run.base);
        let done = if self.v.tell { self.watched_rule(sel, text, body, i) } else { self.exec(body).map(|_| ()) };
        if let Err(e) = done {
            self.run.base = base;
            return Err(self.in_parent(e, node, text, sel, i));
        }
        self.sheet.close_rule();
        Ok(())
    }

    /// Runs the body of a rule that was opened, and warns about its selector.
    fn watched_rule(&mut self, sel: Tpl, text: u32, body: Block, i: u32) -> R<()> {
        let node = self.sheet.rule_node();
        self.run.rules.push(OpenRule { node, stmt: i, sel, text, base: self.run.base });
        let places = match self.sheet.bogus_rule() {
            Some(rule) => Some((rule, self.places_of(rule)?)),
            None => None,
        };
        self.exec(body)?;
        if let Some((rule, places)) = places {
            self.say_bogus(rule, &places)?;
        } else {
            self.sheet.no_bogus_extender(node)?;
        }
        self.run.rules.pop();
        Ok(())
    }

    /// Runs `body` in the block that was just opened, then closes it.
    fn inside(&mut self, body: Block) -> R<()> {
        self.exec(body)?;
        self.sheet.close();
        Ok(())
    }

    fn media_rule(&mut self, query: Tpl, body: Block, span: Span, i: u32) -> R<()> {
        self.not_in_declaration("Media rules")?;
        let text = self.name_of(query)?;
        self.says_from(i, |_, at| at);
        if self.sheet.open_media(&mut self.v, text, span)? {
            self.inside(body)?;
        }
        Ok(())
    }

    fn at_text(&mut self, name: Tpl, value: Tpl) -> R<u32> {
        let name = self.text_of(name)?;
        let value = self.name_of(value)?;
        let value = self.v.text(value).trim();
        if value.is_empty() {
            return Ok(name);
        }
        let text = format!("{} {value}", self.v.text(name));
        Ok(self.v.intern(&text))
    }

    fn at_rule(&mut self, id: u32, i: u32) -> R<()> {
        let AtRule { name, value, body, span } = self.ast.at_rules[id as usize];
        let text = self.at_text(name, value)?;
        self.says_from(i, |engine, at| engine.after_name(at));
        let Some(body) = body else {
            self.sheet.statement(text, span);
            return Ok(());
        };
        let name = self.text_of(name)?;
        self.not_in_declaration("At-rules")?;
        let name = &self.v.text(name)[1..];
        self.sheet.open_at_rule(&mut self.v, name, text, span)?;
        self.inside(body)
    }

    // ---- calls ----------------------------------------------------------

    /// Notes a call or load that starts. `frames.pop()` ends it.
    pub(super) fn enter(&mut self, at: Span, runs: Member) -> R<()> {
        self.run.frames.push(Frame { at, runs });
        if self.run.frames.len() > MAX_DEPTH {
            return unsupported("calls nested this deep");
        }
        Ok(())
    }

    /// Evaluates arguments into a new frame on top of the stack, and enters the
    /// call. Returns its base and how many slots the arguments fill.
    fn bind(&mut self, id: u32, args: &Args, at: Span, runs: Member) -> R<(usize, usize)> {
        let decl = self.ast.callables[id as usize];
        let base = self.run.stack.len();
        let params = decl.params_len as usize;
        if args.rest != NONE || args.named_len > 0 || args.len as usize > params {
            let list = self.arg_list_of(args)?;
            self.enter(at, runs)?;
            return self.bind_list(id, base, list, at);
        }
        for i in args.start..args.start + args.len {
            let e = self.ast.extra[i as usize];
            let v = self.operand(e)?;
            let v = self.plain(v, e);
            if self.origins.on {
                let origin = self.origin_of(e);
                self.origins.note(self.run.stack.len(), origin);
            }
            self.run.stack.push(v);
        }
        self.enter(at, runs)?;
        self.run.stack.resize(base + params, V::Undef);
        if decl.rest {
            self.note_rest(at);
            let v = self.v.arg_list(&[], Sep::Comma, false, NO_KEYWORDS);
            self.run.stack.push(v);
        }
        Ok((base, params + usize::from(decl.rest)))
    }

    /// Notes that the rest parameter, which is about to go on the stack, holds
    /// what the call at `at` passed.
    fn note_rest(&mut self, at: Span) {
        if self.origins.on {
            let origin = self.origins.of_place(at);
            self.origins.note(self.run.stack.len(), origin);
        }
    }

    pub(super) fn arg_list_of(&mut self, args: &Args) -> R<ArgList> {
        let mut list = ArgList::default();
        for i in args.start..args.start + args.len {
            let e = self.ast.extra[i as usize];
            let v = self.expr(e)?;
            list.pos.push(self.plain(v, e));
            list.origins.push(if self.origins.on { self.origin_of(e) } else { NONE });
        }
        for i in 0..args.named_len {
            let at = (args.named + i * 2) as usize;
            let e = self.ast.extra[at + 1];
            let v = self.expr(e)?;
            let v = self.plain(v, e);
            let origin = if self.origins.on { self.origin_of(e) } else { NONE };
            list.named.push((self.ast.extra[at], v, origin));
        }
        self.spread_rest(&mut list, args)?;
        Ok(list)
    }

    /// Adds the values of `$rest...` and `$keywords...`.
    fn spread_rest(&mut self, list: &mut ArgList, args: &Args) -> R<()> {
        if args.rest != NONE {
            let rest = self.expr(args.rest)?;
            if self.v.tell {
                self.say_slashes(rest, args.rest);
            }
            let origin = if self.origins.on { self.origin_of(args.rest) } else { NONE };
            let span = self.ast.outer_span(args.rest);
            list.spread(&mut self.v, rest, origin).map_err(|e| located(e, span))?;
            self.pass_on(span);
            if args.keyword_rest != NONE {
                let map = self.expr(args.keyword_rest)?;
                let span = self.ast.outer_span(args.keyword_rest);
                if self.v.tell {
                    self.say_slashes(map, args.keyword_rest);
                }
                let origin = if self.origins.on { self.origin_of(args.keyword_rest) } else { NONE };
                match self.v.as_map(map) {
                    Some(m) => list.spread_map(&mut self.v, m, map, origin).map_err(|e| located(e, span))?,
                    None => {
                        let message =
                            format!("Variable keyword arguments must be a map (was {}).", self.v.show(map));
                        return error_at(message, Marks::at(span));
                    }
                }
            }
        }
        Ok(())
    }

    /// `if()` whose arguments are not all in place. Only those it needs are
    /// evaluated.
    fn uneven_if(&mut self, call: u32, at: Span) -> R<V> {
        let args = self.ast.calls[call as usize].args;
        let mut list = ArgList::default();
        self.spread_rest(&mut list, &args)?;
        let given = args.len as usize;
        let count = given + list.pos.len();
        let named = args.named as usize..(args.named + args.named_len * 2) as usize;
        let mut names: Vec<u32> = named.clone().step_by(2).map(|i| self.ast.extra[i]).collect();
        names.extend(list.named.iter().map(|n| n.0));
        let mut different = Vec::new();
        names.retain(|name| !different.contains(name) && { different.push(*name); true });
        let b = BUILTINS.iter().find(|b| b.name == "if").unwrap();
        let shown: Vec<&str> = names.iter().map(|&name| self.v.text(name)).collect();
        if signatures::misfit("if", count, &shown).is_some() {
            return misfit(b).map_err(|e| self.builtin_failed(e, b, count, &names, at));
        }
        let mut chosen = V::Null;
        for i in 0..2 {
            let i = if i == 1 && !truthy(chosen) { 2 } else { i };
            let name = |n: u32| self.v.text(n) == b.params[i];
            let e = if i < given {
                self.ast.extra[args.start as usize + i]
            } else if i < count {
                chosen = list.pos[i - given];
                continue;
            } else if let Some(n) = list.named.iter().find(|n| name(n.0)) {
                chosen = n.1;
                continue;
            } else {
                self.ast.extra[named.clone().step_by(2).find(|&n| name(self.ast.extra[n])).unwrap() + 1]
            };
            let v = self.expr(e)?;
            chosen = self.plain(v, e);
        }
        Ok(chosen)
    }

    /// `if()` with conditions. What depends on the browser stays.
    fn branches(&mut self, branches: Tpl) -> R<V> {
        let mut left = Vec::new();
        for i in (branches.start as usize..(branches.start + branches.len) as usize).step_by(2) {
            let (condition, value) = (self.ast.extra[i], self.ast.extra[i + 1]);
            let mut holds = if condition == NONE { V::Bool(true) } else { self.expr(condition)? };
            if !truthy(holds) {
                continue;
            }
            let v = self.expr(value)?;
            if let K::Bool(_) = holds.k() {
                if left.is_empty() {
                    return Ok(v);
                }
                holds = V::Str(false, self.v.intern_static("else"));
            }
            left.push((holds, v));
        }
        if left.is_empty() {
            return Ok(V::Null);
        }
        let mark = self.v.draft();
        let mut before: &[u8] = b"if(";
        for (condition, v) in left {
            self.v.draft_bytes(before);
            self.v.draft_value(condition, Form::Css, false)?;
            self.v.draft_bytes(b": ");
            self.v.draft_value(v, Form::Css, true)?;
            before = b"; ";
        }
        self.v.draft_bytes(b")");
        Ok(V::Str(false, self.v.intern_draft(mark)))
    }

    /// A boolean if it depends on nothing in the browser. Otherwise text.
    fn condition(&mut self, kind: Condition, of: Tpl) -> R<V> {
        if kind == Condition::Text {
            return Ok(V::Str(false, self.template(of, As::Css)?));
        }
        let mut texts = Vec::new();
        for i in of.start as usize..(of.start + of.len) as usize {
            let e = self.ast.extra[i];
            let v = self.expr(e)?;
            match (kind, v.k()) {
                (Condition::Sass, _) => return Ok(V::Bool(truthy(v))),
                (_, K::Str(_, text)) => texts.push((e, self.v.text(text))),
                (Condition::Not, _) => return Ok(V::Bool(!truthy(v))),
                (Condition::Parens, _) => return Ok(v),
                _ if truthy(v) == (kind == Condition::Or) => return Ok(v),
                _ => {}
            }
        }
        let text = match (kind, &texts[..]) {
            (_, []) => return Ok(V::Bool(kind == Condition::And)),
            (Condition::Not, [(_, text)]) => format!("not {text}"),
            (Condition::Parens, [(_, text)]) => format!("({text})"),
            // It needs no parentheses if it is all that is left.
            (_, [(e, text)]) if matches!(self.ast.exprs[*e as usize], Expr::Condition(Condition::Parens, _)) => {
                text[1..text.len() - 1].to_owned()
            }
            _ => {
                let between = if kind == Condition::And { " and " } else { " or " };
                texts.iter().map(|t| t.1).collect::<Vec<_>>().join(between)
            }
        };
        Ok(self.v.str(false, &text))
    }

    /// Places arguments into the parameters of `id` at `base`, which must be
    /// the top of the stack.
    pub(super) fn bind_list(&mut self, id: u32, base: usize, mut list: ArgList, at: Span) -> R<(usize, usize)> {
        let decl = self.ast.callables[id as usize];
        let params = decl.params_len as usize;
        debug_assert_eq!(base, self.run.stack.len());
        self.run.stack.resize(base + params, V::Undef);
        let direct = list.pos.len().min(params);
        self.run.stack[base..base + direct].copy_from_slice(&list.pos[..direct]);
        if self.origins.on {
            for i in 0..direct {
                self.origins.note(base + i, list.origins[i]);
            }
        }
        let by_name = !list.named.is_empty();
        for i in 0..params {
            let Param { sym, default } = self.ast.params[decl.params as usize + i];
            if let Some(named) = list.named.iter().position(|n| n.0 == sym) {
                if i < direct {
                    let name = self.parameter_name(id, sym);
                    let message = format!("Argument ${name} was passed both by position and by name.");
                    return error_at(message, Marks::at(at));
                }
                let (_, v, origin) = list.named.remove(named);
                if self.origins.on {
                    self.origins.note(base + i, origin);
                }
                self.run.stack[base + i] = v;
            } else if i >= direct && default == NONE {
                return self.misfit(format!("Missing argument ${}.", self.parameter_name(id, sym)), at, id);
            }
        }
        if !decl.rest {
            if list.pos.len() > params {
                return self.misfit(too_many(params, list.pos.len(), by_name), at, id);
            }
            if !list.named.is_empty() {
                let names: Vec<&str> = list.named.iter().map(|n| self.v.text(n.0)).collect();
                return self.misfit(unknown_names(&names), at, id);
            }
            return Ok((base, params));
        }
        let keywords = if list.named.is_empty() {
            NO_KEYWORDS
        } else {
            let entries: Vec<MapEntry> =
                list.named.iter().map(|&(k, v, _)| self.v.entry(V::Str(false, k), v)).collect();
            let K::Map(m) = self.v.map(&entries).k() else { unreachable!() };
            m
        };
        self.note_rest(at);
        let v = self.v.arg_list(&list.pos[direct..], list.sep.unwrap_or(Sep::Comma), false, keywords);
        self.run.stack.push(v);
        Ok((base, params + 1))
    }

    /// The keyword arguments that a call collected in its rest parameter, and
    /// how many were read before.
    #[inline]
    pub(super) fn keywords(&self, id: u32, base: usize) -> (u32, usize) {
        let decl = &self.ast.callables[id as usize];
        if !decl.rest {
            return (NO_KEYWORDS, 0);
        }
        match self.run.stack[base + decl.params_len as usize].k() {
            K::List(l) => (self.v.list_at(l).keywords, self.v.keywords_read.len()),
            _ => (NO_KEYWORDS, 0),
        }
    }

    /// Fails if a call that ends now did not look at them.
    #[inline]
    pub(super) fn check_keywords(&self, (keywords, before): (u32, usize), at: Span, id: u32) -> R<()> {
        if keywords == NO_KEYWORDS || self.v.keywords_read[before..].contains(&keywords) {
            return Ok(());
        }
        let names = self.v.map_at(keywords);
        let names: Vec<&str> = names
            .entries()
            .iter()
            .filter_map(|e| match e.key.k() {
                K::Str(_, id) => Some(self.v.text(id)),
                _ => None,
            })
            .collect();
        self.misfit(unknown_names(&names), at, id)
    }

    /// Fills in defaults for the frame at `base`, which becomes current.
    pub(super) fn defaults(&mut self, id: u32, base: usize, at: Span) -> R<()> {
        let decl = self.ast.callables[id as usize];
        self.run.stack.resize(base + decl.slots as usize, V::Undef);
        for i in 0..decl.params_len {
            if self.run.stack[base + i as usize].is_undef() {
                let p = self.ast.params[(decl.params + i) as usize];
                if p.default == NONE {
                    return self.misfit(format!("Missing argument ${}.", self.parameter_name(id, p.sym)), at, id);
                }
                let v = self.operand(p.default)?;
                let v = self.plain(v, p.default);
                self.note_local(i, p.default);
                self.set_local(i, v);
            }
        }
        Ok(())
    }

    fn include(&mut self, call: u32) -> R<()> {
        let at = call as usize;
        let mut call = self.ast.calls[at];
        self.vars.price_of_a_name(call.sym);
        if call.whose == Whose::Namespace {
            // Only looked up once: a defined member stays where it is.
            let NsRef { env, ns, .. } = self.ast.ns_refs[call.slot as usize];
            if let Used::BuiltIn(module) = self.vars.used_as(&self.v, env, ns)? {
                return self.include_built_in(&call, Some(module));
            }
            call.slot = self.named(call.slot, Kind::Mixin)?;
            self.ast.calls[at].slot = call.slot;
            self.ast.calls[at].whose = Whose::Global;
            call.whose = Whose::Global;
        }
        let id = self.callee(Kind::Mixin, &call)?;
        if id == NONE {
            return self.include_built_in(&call, None);
        }
        if call.content != NONE && !self.ast.callables[id as usize].has_content {
            return self.misfit("Mixin doesn't accept a content block.", call.span, id);
        }
        let runs = Member::Callable(self.ast.callables[id as usize].name);
        let (base, _) = self.bind(id, &call.args, call.span, runs)?;
        let mark = self.run.contents.len();
        let content = self.pass_content(call.content);
        self.run_mixin(id, base, content, call.span)?;
        self.run.contents.truncate(mark);
        Ok(())
    }

    /// Makes a content block ready for the mixin that gets it. Returns its
    /// index in `Run::contents`.
    #[inline(always)]
    pub(super) fn pass_content(&mut self, block: u32) -> u32 {
        if block == NONE {
            return NONE;
        }
        let Run { base, content, outer, .. } = self.run;
        self.run.contents.push(Content { block, base, outer: content, sees: self.vars.current(), around: outer });
        self.run.contents.len() as u32 - 1
    }

    /// Runs a mixin that was entered, whose arguments sit at `base`.
    #[inline(always)]
    fn run_mixin(&mut self, id: u32, base: usize, content: u32, at: Span) -> R<()> {
        let Callable { env, outer, .. } = self.ast.callables[id as usize];
        let old_base = std::mem::replace(&mut self.run.base, base);
        let old_outer = std::mem::replace(&mut self.run.outer, outer);
        let sees = self.vars.go_to(env, id)?;
        self.defaults(id, base, at)?;
        let keywords = self.keywords(id, base);
        let old_content = std::mem::replace(&mut self.run.content, content);
        if let Err(e) = self.exec(self.ast.callables[id as usize].body) {
            return Err(self.thrown_by(e, at));
        }
        self.check_keywords(keywords, at, id)?;
        self.run.content = old_content;
        self.vars.back_to(sees);
        self.run.outer = old_outer;
        self.run.base = old_base;
        self.run.stack.truncate(base);
        self.run.frames.pop();
        Ok(())
    }

    /// Runs the mixin of a reference with collected arguments.
    pub(super) fn apply(&mut self, mixin: u32, mut list: ArgList, content: u32, at: Span) -> R<()> {
        if self.origins.on {
            // Dart Sass passes them on as one list.
            let origin = self.origins.of_place(at);
            list.origins.fill(origin);
            list.named.iter_mut().for_each(|n| n.2 = origin);
        }
        if mixin & MEMBER != 0 {
            return self.run_built_in_mixin(builtin_mixin_name(mixin & !MEMBER), list, content, at);
        }
        if content != NONE && !self.ast.callables[mixin as usize].has_content {
            return self.misfit("Mixin doesn't accept a content block.", at, mixin);
        }
        let base = self.run.stack.len();
        self.enter(at, Member::Callable(self.ast.callables[mixin as usize].name))?;
        self.bind_list(mixin, base, list, at)?;
        self.run_mixin(mixin, base, content, at)
    }

    fn content(&mut self, call: u32) -> R<()> {
        if self.run.content == NONE {
            return Ok(());
        }
        let c = self.run.contents[self.run.content as usize];
        let Call { args, span, .. } = self.ast.calls[call as usize];
        let decl = self.ast.callables[c.block as usize];
        // Its parameters are slots of the frame the block was written in.
        let (base, count) = self.bind(c.block, &args, span, Member::Content)?;
        for i in 0..count {
            let v = self.run.stack[base + i];
            self.run.stack[c.base + decl.slots as usize + i] = v;
        }
        if self.origins.on {
            self.origins.copy(base, c.base + decl.slots as usize, count);
        }
        let keywords = self.keywords(c.block, base);
        self.run.stack.truncate(base);
        let old_base = std::mem::replace(&mut self.run.base, c.base);
        let sees = self.vars.current();
        self.vars.back_to(c.sees);
        let around = std::mem::replace(&mut self.run.outer, c.around);
        for i in 0..decl.states {
            self.set_local(decl.slots - 1 - i, V::Undef);
        }
        for i in 0..decl.params_len {
            let slot = decl.slots + i;
            if self.local(slot).is_undef() {
                let p = self.ast.params[(decl.params + i) as usize];
                if p.default == NONE {
                    let name = self.parameter_name(c.block, p.sym);
                    return self.misfit(format!("Missing argument ${name}."), span, c.block);
                }
                let v = self.expr(p.default)?;
                let v = self.plain(v, p.default);
                self.note_local(slot, p.default);
                self.set_local(slot, v);
            }
        }
        let old_content = std::mem::replace(&mut self.run.content, c.outer);
        self.exec(decl.body)?;
        self.check_keywords(keywords, span, c.block)?;
        self.vars.back_to(sees);
        self.run.outer = around;
        self.run.content = old_content;
        self.run.base = old_base;
        self.run.frames.pop();
        Ok(())
    }

    /// Runs a user function that was entered, whose arguments sit at `base`.
    fn run_function(&mut self, id: u32, base: usize, args: usize, at: Span) -> R<V> {
        let given = &self.run.stack[base..base + args];
        let call = match self.vars.enter_function(id, given) {
            Ok(result) => {
                self.run.stack.truncate(base);
                self.run.frames.pop();
                return Ok(result);
            }
            Err(call) => call,
        };
        let Callable { env, outer, .. } = self.ast.callables[id as usize];
        if self.origins.on || outer != NONE {
            // What it says or returns depends on more than its arguments.
            self.vars.impure();
        }
        let old_base = std::mem::replace(&mut self.run.base, base);
        let old_outer = std::mem::replace(&mut self.run.outer, outer);
        let sees = self.vars.go_to(env, id)?;
        self.defaults(id, base, at)?;
        let keywords = self.keywords(id, base);
        let returned = match self.exec(self.ast.callables[id as usize].body) {
            Ok(returned) => returned,
            Err(e) => return Err(self.thrown_by(e, at)),
        };
        if !returned {
            let whole = self.ast.callables[id as usize].span;
            return error_at("Function finished without @return.", Marks::at(whole));
        }
        self.check_keywords(keywords, at, id)?;
        self.vars.back_to(sees);
        self.run.outer = old_outer;
        self.run.base = old_base;
        self.run.stack.truncate(base);
        self.run.frames.pop();
        self.vars.leave_function(call, self.run.ret);
        Ok(self.run.ret)
    }

    /// Evaluates the expression `e`, which is the call `id`.
    fn call(&mut self, id: u32, e: u32) -> R<V> {
        let call = &self.ast.calls[id as usize];
        self.vars.price_of_a_name(call.sym);
        let quick = call.quick;
        if quick != Quick::No
            && self.vars.callable(&self.v, Kind::Function, call.sym, call.slot)? == NONE
        {
            let at = call.args.start as usize;
            let e_first = self.ast.extra[at];
            let v = self.operand(e_first)?;
            let v = self.plain(v, e_first);
            if quick == Quick::TypeOf {
                return Ok(V::Str(false, self.v.type_name(v)));
            }
            let key = self.ast.extra[at + 1];
            if let (K::Map(m), Expr::Lit(key)) = (v.k(), self.ast.exprs[key as usize]) {
                let map = self.v.map_at(m);
                let call = &self.ast.calls[id as usize];
                let mut at = call.last_at;
                if call.last_map != m {
                    let found = self.v.map_find(map, self.ast.lits[key as usize]);
                    at = found.map_or(NONE, |i| i as u32);
                    let call = &mut self.ast.calls[id as usize];
                    (call.last_map, call.last_at) = (m, at);
                }
                return Ok(match quick {
                    Quick::MapHasKey => V::Bool(at != NONE),
                    _ if at == NONE => V::Null,
                    _ => self.returned(map.entries()[at as usize].value, e),
                });
            }
            let e_key = key;
            let key = self.operand(e_key)?;
            let key = self.plain(key, e_key);
            let map = builtins::the_map(&self.v, v, "map")?;
            let found = self.v.map_find(map, key);
            return Ok(match quick {
                Quick::MapHasKey => V::Bool(found.is_some()),
                _ => found.map_or(V::Null, |i| self.returned(map.entries()[i].value, e)),
            });
        }
        let mut call = self.ast.calls[id as usize];
        if call.whose == Whose::Namespace {
            call.slot = self.named(call.slot, Kind::Function)?;
            self.ast.calls[id as usize].slot = call.slot;
            self.ast.calls[id as usize].whose = Whose::Global;
            call.whose = Whose::Global;
        }
        if call.slot == NONE {
            let name = self.text_of(call.dynamic_name)?;
            return self.plain_call(name, &call.args, e);
        }
        let f = self.callee(Kind::Function, &call)?;
        if f & (BUILTIN | PLAIN) == 0 {
            let at = self.ast.expr_spans[e as usize];
            let runs = Member::Callable(self.ast.callables[f as usize].name);
            let on = self.origins.enter_function();
            let (base, args) = self.bind(f, &call.args, at, runs)?;
            let result = self.run_function(f, base, args, at);
            self.origins.on = on;
            return result;
        }
        // Calculations and built-in functions, unless the name was defined.
        let builtin = call.sym.wrapping_sub(FIRST_NAME);
        if let Some(b) = BUILTINS.get(builtin as usize) {
            if let Some(kind) = b.calc {
                let v = self.calculation(kind, call.name, &call.args);
                if !self.v.said.is_empty() {
                    self.pass_on(self.ast.expr_spans[e as usize]);
                }
                if let Some(v) = v? {
                    return Ok(v);
                }
                if call.dynamic_name.len > 0 {
                    // Not one of the functions of Sass.
                    let name = self.text_of(call.dynamic_name)?;
                    return self.plain_call(name, &call.args, e);
                }
            }
            let v = self.call_builtin(builtin, &call, id, e)?;
            return Ok(self.returned(v, e));
        }
        if let Some(f) = self.hosted.find(call.sym) {
            let list = self.arg_list_of(&call.args)?;
            return self.call_host(f, list, self.ast.expr_spans[e as usize]);
        }
        let name = self.v.text(call.name);
        if name.bytes().any(|b| b.is_ascii_uppercase()) {
            let lower = name.to_ascii_lowercase();
            let known = BUILTINS.iter().any(|b| b.calc.is_some() && b.name == lower);
            if known {
                return unsupported("calculations written in capitals");
            }
        }
        self.plain_call(call.name, &call.args, e)
    }

    /// The function or mixin of a stylesheet that a call names, or NONE.
    #[inline(always)]
    fn callee(&mut self, member: Kind, call: &Call) -> R<u32> {
        if call.whose == Whose::Block {
            return self.callee_in_block(member, call);
        }
        self.vars.callable(&self.v, member, call.sym, call.slot)
    }

    #[cold]
    #[inline(never)]
    fn callee_in_block(&mut self, member: Kind, call: &Call) -> R<u32> {
        match self.defined_in_block(member, call.slot, self.ast.chains[call.slot as usize].global)? {
            Some(id) => Ok(id),
            None => self.vars.callable(&self.v, member, call.sym, self.ast.chains[call.slot as usize].global),
        }
    }

    /// The first one that the blocks of a `Chain` have defined.
    fn defined_in_block(&self, member: Kind, chain: u32, global: u32) -> R<Option<u32>> {
        let slots = self.ast.parts(self.ast.chains[chain as usize].slots);
        let value = |&slot: &u32| match self.run.stack[self.place_of(slot & !FOREIGN)].k() {
            K::Func(id) => Some((id, slot)),
            _ => None,
        };
        let mut found = slots.iter().filter_map(value);
        let Some((id, slot)) = found.next() else { return Ok(None) };
        if slot & FOREIGN != 0 && (found.next().is_some() || self.vars.defined(member, global)) {
            return unsupported("a callable of a block that an @import with modules defined again");
        }
        Ok(Some(id))
    }

    /// Whether an expression calls a function of the stylesheet.
    #[cold]
    fn is_own_call(&mut self, e: u32) -> R<bool> {
        let Expr::Call(call) = self.ast.exprs[e as usize] else { return Ok(false) };
        let call = self.ast.calls[call as usize];
        Ok(self.callee(Kind::Function, &call)? != NONE)
    }

    /// The slot of `ns.name`.
    fn named(&self, r: u32, member: Kind) -> R<u32> {
        self.vars.named(&self.v, self.ast.ns_refs[r as usize], member)
    }

    // ---- built-in functions ---------------------------------------------

    #[inline(always)]
    fn run_builtin(&mut self, b: &Builtin, values: &[V]) -> R<V> {
        match b.does {
            Does::Compute(f) => f(&mut self.v, values),
            Does::Ask(ask) => self.answer(ask, values),
            Does::Nothing => unsupported(format!("{}()", b.name)),
        }
    }

    #[cold]
    #[inline(never)]
    fn answer(&mut self, ask: Ask, a: &[V]) -> R<V> {
        if let Ask::Selectors(function) = ask {
            let done = self.sheet.selector_function(&mut self.v, function, a);
            return done.map_err(|e| self.in_argument(e));
        }
        if ask == Ask::AcceptsContent {
            let K::Mixin(f) = a[0].k() else {
                return error(format!("$mixin: {} is not a mixin reference.", self.v.show(a[0])));
            };
            let accepts = match f & MEMBER {
                0 => self.ast.callables[f as usize].has_content,
                _ => builtin_mixin_name(f & !MEMBER) == "apply",
            };
            return Ok(V::Bool(accepts));
        }
        let (_, name) = string(&self.v, a[0], "name")?;
        let function = match ask {
            Ask::LocalVariable => "variable-exists",
            Ask::Variable => "global-variable-exists",
            Ask::Function => "function-exists",
            Ask::Mixin => "mixin-exists",
            Ask::GetFunction => "get-function",
            _ => "get-mixin",
        };
        let module = a.get(if ask == Ask::GetFunction { 2 } else { 1 }).filter(|v| !v.is_unset());
        let of_module = |engine: &mut Self| {
            let Some(&v) = module else { return Ok(None) };
            let K::Str(_, id) = v.k() else {
                return error(format!("$module: {} is neither a string nor a module reference.", engine.v.show(v)));
            };
            let call = format!("meta.{function}(..., $module: %s)");
            let (caller, call) = if ask == Ask::GetMixin { ("get-module", "meta.get-module(%s)") } else { (function, &call[..]) };
            match engine.v.meta_name(v, caller, call) {
                Some(_) => Ok(Some(id)),
                None => error(format!("There is no module with namespace \"{}\".", engine.v.text(id))),
            }
        };
        // In the order that Dart Sass looks at them, which it warns in.
        let mut found = if ask == Ask::GetFunction { of_module(self)? } else { None };
        let sym = self.v.meta_name(a[0], function, &format!("meta.{function}(%s)")).unwrap_or(0);
        if ask != Ask::GetFunction {
            found = of_module(self)?;
        }
        let module = found;
        if ask == Ask::GetMixin {
            return match self.find_mixin(sym, module)? {
                Some(f) => {
                    self.take(f);
                    Ok(V::Mixin(f))
                }
                None => error(format!("Mixin not found: {}", self.v.show(a[0]))),
            };
        }
        if ask == Ask::GetFunction {
            if !a[1].is_undef() && truthy(a[1]) {
                if module.is_some() {
                    return error("$css and $module may not both be passed at once.");
                }
                return Ok(V::Func(PLAIN | name));
            }
            let global = global_function(sym).or_else(|| self.hosted.find(sym)).filter(|_| module.is_none());
            return match self.find_function(sym, module)?.or(global) {
                Some(f) if calc_only(f) => unsupported("a reference to a calculation function"),
                Some(f) => {
                    self.take(f);
                    Ok(V::Func(f))
                }
                None => error(format!("Function not found: {}", self.v.show(a[0]))),
            };
        }
        self.vars.impure();
        Ok(V::Bool(match ask {
            Ask::Variable => self.variable_exists(sym, module, false)?,
            Ask::LocalVariable => self.variable_exists(sym, module, true)?,
            Ask::Function => {
                self.find_function(sym, module)?.is_some()
                    || module.is_none()
                        && (global_function(sym).is_some_and(|f| !calc_only(f)) || self.hosted.find(sym).is_some())
            }
            _ => self.find_mixin(sym, module)?.is_some(),
        }))
    }

    /// A value is about to refer to a function or mixin. If a block defined it,
    /// the variables of that must stay.
    fn take(&mut self, f: u32) {
        if f & (BUILTIN | PLAIN | MEMBER) != 0 || self.ast.callables[f as usize].outer == NONE {
            return;
        }
        // Another run may give another one.
        self.vars.impure();
        let callable = &mut self.ast.callables[f as usize];
        callable.taken = true;
        if !self.run.kept.contains(&(callable.outer as usize)) {
            self.run.kept.push(callable.outer as usize);
        }
    }

    /// Calls a built-in function. The expression `e` is the call `id`.
    fn call_builtin(&mut self, index: u32, call: &Call, id: u32, e: u32) -> R<V> {
        let b = &BUILTINS[index as usize];
        let args = &call.args;
        let count = args.len as usize;
        let at = |engine: &Self| engine.ast.expr_spans[e as usize];
        if args.named_len > 0 && args.rest == NONE && count >= 1 && count >= b.min {
            match self.call_named(b, call, id, at(self)) {
                Ok(Some(v)) => return Ok(v),
                Ok(None) => {}
                Err(error) => {
                    let named = args.named as usize;
                    let names: Vec<u32> =
                        (0..args.named_len as usize).map(|i| self.ast.extra[named + i * 2]).collect();
                    return Err(self.builtin_failed(error, b, count, &names, at(self)));
                }
            }
        }
        if args.named_len > 0 || args.rest != NONE || count > 8 || b.params.len() > 8 || matches!(b.does, Does::Nothing) {
            let list = self.arg_list_of(args)?;
            self.run.caller = id;
            if call.fresh {
                // Checks the arguments before it warns.
                self.ast.calls[id as usize].fresh = false;
            }
            return self.call_builtin_list(index, list, at(self), call.global, call.fresh);
        }
        let mut values = [V::Undef; 8];
        for i in 0..count {
            let e = self.ast.extra[args.start as usize + i];
            let v = self.operand(e)?;
            values[i] = self.plain(v, e);
        }
        if count > b.params.len() && !b.rest || count < b.min {
            return misfit(b).map_err(|error| self.builtin_failed(error, b, count, &[], at(self)));
        }
        self.run.caller = id;
        self.v.global = call.global;
        if call.fresh {
            self.first_call(id, b, count, &[], at(self));
        }
        let result = self.run_builtin(b, &values[..b.params.len().max(count)]);
        if !self.v.said.is_empty() {
            self.pass_on(at(self));
        }
        result.map_err(|error| self.builtin_failed(error, b, count, &[], at(self)))
    }

    /// Every required argument by position and others by name. None, before it
    /// evaluates anything, if it is not this simple.
    fn call_named(&mut self, b: &Builtin, call: &Call, id: u32, at: Span) -> R<Option<V>> {
        let args = &call.args;
        let named = args.named as usize;
        let count = args.len as usize;
        let names = (0..args.named_len as usize).map(|i| self.v.text(self.ast.extra[named + i * 2]));
        let Some(places) = simple_places(b, count, names) else { return Ok(None) };
        let mut values = [V::Undef; 10];
        for i in 0..count {
            let e = self.ast.extra[args.start as usize + i];
            let v = self.operand(e)?;
            values[i] = self.plain(v, e);
        }
        for i in 0..args.named_len as usize {
            let e = self.ast.extra[named + i * 2 + 1];
            let v = self.operand(e)?;
            values[places[i]] = self.plain(v, e);
            if places[i] > b.params.len() {
                values[places[i] - 1] = V::Str(false, self.ast.extra[named + i * 2]);
            }
        }
        self.run.caller = id;
        self.v.global = call.global;
        if call.fresh {
            let names: Vec<u32> = (0..args.named_len as usize).map(|i| self.ast.extra[named + i * 2]).collect();
            self.first_call(id, b, count, &names, at);
        }
        let given = b.params.len() + if b.keywords { 2 * args.named_len as usize } else { 0 };
        let result = self.run_builtin(b, &values[..given]);
        if !self.v.said.is_empty() {
            self.pass_on(at);
        }
        result.map(Some)
    }

    /// The same with collected arguments. `global` if it goes by its global
    /// name, and `fresh` if that may not have been warned about.
    fn call_builtin_list(&mut self, index: u32, mut list: ArgList, at: Span, global: bool, fresh: bool) -> R<V> {
        let b = &BUILTINS[index as usize];
        if b.name == "call" {
            if list.pos.is_empty() {
                return unsupported("call() with a named function argument");
            }
            let f = list.pos.remove(0);
            list.origins.remove(0);
            if self.origins.on {
                // Dart Sass passes them on as one list.
                let origin = self.origins.of_place(at);
                list.origins.fill(origin);
                list.named.iter_mut().for_each(|n| n.2 = origin);
            }
            if fresh {
                self.say_global(b, 1, &[], at);
            }
            return match f.k() {
                K::Func(f) => self.call_value(f, list, at),
                _ => unsupported(format!("call() with {}", self.v.show(f))),
            };
        }
        let count = list.pos.len();
        let names: Vec<u32> = list.named.iter().map(|n| n.0).collect();
        let result = place(&self.v, b, list).and_then(|values| {
            self.v.global = global;
            if fresh {
                self.say_global(b, count, &names, at);
            }
            self.run_builtin(b, &values)
        });
        if !self.v.said.is_empty() {
            self.pass_on(at);
        }
        result.map_err(|e| self.builtin_failed(e, b, count, &names, at))
    }

    /// A function Sass does not know, passed through as CSS.
    fn plain_call(&mut self, name: u32, args: &Args, e: u32) -> R<V> {
        let mark = self.v.draft();
        self.append_plain_call(name, args, e)?;
        Ok(V::Str(false, self.v.intern_draft(mark)))
    }

    /// Appends the call `e` of a function Sass does not know.
    fn append_plain_call(&mut self, name: u32, args: &Args, e: u32) -> R<()> {
        self.append_unknown_call(name, args).map_err(|mut error| {
            let span = self.ast.expr_spans[e as usize];
            match &mut error.marks {
                Some(marks) if error.message.ends_with("isn't a valid CSS value.") => {
                    marks.label = Some("value".to_owned());
                    marks.others =
                        vec![(Place::Source(span), "unknown function treated as plain CSS".to_owned())];
                }
                _ => error = located(error, span),
            }
            error
        })
    }

    fn append_unknown_call(&mut self, name: u32, args: &Args) -> R<()> {
        if args.named_len > 0 || args.keyword_rest != NONE {
            return error("Plain CSS functions don't support keyword arguments.");
        }
        self.v.draft_text(name);
        self.v.draft_bytes(b"(");
        for i in 0..args.len {
            if i > 0 {
                self.v.draft_bytes(b", ");
            }
            let arg = self.ast.extra[(args.start + i) as usize];
            let direct = self.append_direct(arg, Form::Css).map_err(|e| located(e, self.ast.outer_span(arg)))?;
            if direct.is_none() {
                let v = self.operand(arg)?;
                self.print(v, true, arg)?;
            }
        }
        if args.rest != NONE {
            let rest = self.operand(args.rest)?;
            if args.len > 0 {
                self.v.draft_bytes(b", ");
            }
            self.print(rest, true, args.rest)?;
        }
        self.v.draft_bytes(b")");
        Ok(())
    }

    /// Calls a function value with collected arguments.
    fn call_value(&mut self, f: u32, list: ArgList, at: Span) -> R<V> {
        if f & BUILTIN != 0 {
            let v = self.call_builtin_list(f & !BUILTIN, list, at, true, self.v.tell)?;
            return Ok(self.plain_at(v, at));
        }
        if f & (PLAIN | MEMBER) == MEMBER {
            let name = self.v.intern_static(behaves_as(f & !MEMBER)?);
            let v = self.call_builtin_list(name - FIRST_NAME, list, at, false, false)?;
            return Ok(self.plain_at(v, at));
        }
        if f & PLAIN != 0 {
            if !list.named.is_empty() {
                return error("Plain CSS functions don't support keyword arguments.");
            }
            let mut buf = self.v.text(f & !PLAIN).as_bytes().to_vec();
            buf.push(b'(');
            for (i, &v) in list.pos.iter().enumerate() {
                if i > 0 {
                    put(&mut buf, b", ");
                }
                self.v.write(&mut buf, v, Form::Css, true)?;
            }
            buf.push(b')');
            let text = String::from_utf8(buf).unwrap();
            return Ok(self.v.str(false, &text));
        }
        if self.hosted.has(f) {
            return self.call_host(f, list, at);
        }
        let base = self.run.stack.len();
        self.enter(at, Member::Callable(self.ast.callables[f as usize].name))?;
        let on = self.origins.enter_function();
        let (base, args) = self.bind_list(f, base, list, at)?;
        let result = self.run_function(f, base, args, at);
        self.origins.on = on;
        result
    }

    // The next three look for a member the way the built-in function that is
    // running does: through a namespace of the module that called it, or among
    // what is in sight there.

    /// The function of that name: a tagged id for `V::Func`. It is not one of
    /// the global built-in functions.
    fn find_function(&mut self, sym: u32, ns: Option<u32>) -> R<Option<u32>> {
        let own = self.find(Kind::Function, sym, ns)?;
        let name = self.v.text(sym);
        match (own, self.find_built_in(ns, |m| builtin_function(m, name))?) {
            // The only one that is the same function as the global one.
            (NONE, Some(_)) if name == "ie-hex-str" => Ok(global_function(sym)),
            (NONE, built_in) => Ok(built_in.map(|f| MEMBER | f)),
            (own, None) => Ok(Some(own)),
            _ => unsupported("a function that a built-in module used with `as *` has too"),
        }
    }

    /// The same for a mixin and `V::Mixin`.
    fn find_mixin(&mut self, sym: u32, ns: Option<u32>) -> R<Option<u32>> {
        let own = self.find(Kind::Mixin, sym, ns)?;
        let name = self.v.text(sym);
        match (own, self.find_built_in(ns, |m| builtin_mixin(m, name))?) {
            (NONE, built_in) => Ok(built_in.map(|f| MEMBER | f)),
            (own, _) => Ok(Some(own)),
        }
    }

    /// Where the caller of the built-in function that is running may have a
    /// local variable of that name.
    fn sight_of(&self, sym: u32) -> Option<u32> {
        let at = self.ast.in_sight.binary_search_by_key(&self.run.caller, |s| s.0).ok()?;
        let (_, start, len) = self.ast.in_sight[at];
        let names = &self.ast.extra[start as usize..(start + len) as usize];
        names.chunks(2).find(|n| n[0] == sym).map(|n| n[1])
    }

    /// The same for functions and mixins.
    fn chain_of(&self, member: Kind, sym: u32) -> Option<u32> {
        let at = self.ast.callables_in_sight.binary_search_by_key(&self.run.caller, |s| s.0).ok()?;
        let (_, start, len) = self.ast.callables_in_sight[at];
        let name = sym | if member == Kind::Mixin { MIXIN } else { 0 };
        self.ast.parts(Tpl { start, len }).chunks(2).find(|n| n[0] == name).map(|n| n[1])
    }

    fn global_exists(&mut self, sym: u32) -> R<bool> {
        let module = self.vars.module_of(self.caller());
        let slot = self.vars.slot(module, Kind::Var, sym);
        Ok(!self.vars.variable(&self.v, slot)?.is_undef())
    }

    /// The environment that called the built-in function now running.
    fn caller(&self) -> u32 {
        self.ast.calls[self.run.caller as usize].env
    }

    /// `local` if local variables count too.
    fn variable_exists(&mut self, sym: u32, ns: Option<u32>, local: bool) -> R<bool> {
        let own = match self.module_named(ns)? {
            Some(module) => self.vars.has_variable(&self.v, module, sym),
            None if ns.is_some() => false,
            None if local => match self.sight_of(sym) {
                Some(sight) => !self.look(sight)?.is_undef(),
                None => self.global_exists(sym)?,
            },
            None => self.global_exists(sym)?,
        };
        let name = self.v.text(sym);
        Ok(own || self.find_built_in(ns, |m| builtin_variable(m, name))?.is_some())
    }

    /// The user function or mixin, or NONE.
    fn find(&mut self, member: Kind, sym: u32, ns: Option<u32>) -> R<u32> {
        match self.module_named(ns)? {
            Some(module) => Ok(self.vars.callable_of(&self.v, module, member, sym)),
            None if ns.is_some() => Ok(NONE),
            None => {
                let module = self.vars.module_of(self.caller());
                let slot = self.vars.slot(module, member, sym);
                if let Some(chain) = self.chain_of(member, sym) {
                    if let Some(id) = self.defined_in_block(member, chain, slot)? {
                        return Ok(id);
                    }
                }
                self.vars.callable(&self.v, member, sym, slot)
            }
        }
    }

    /// The module a namespace stands for, unless it is a built-in one.
    fn module_named(&self, ns: Option<u32>) -> R<Option<u32>> {
        let Some(ns) = ns else { return Ok(None) };
        Ok(match self.vars.used_as(&self.v, self.caller(), ns)? {
            Used::Module(module) => Some(module),
            Used::BuiltIn(_) => None,
        })
    }

    /// What `has` finds in the built-in module of that namespace, or in those
    /// used with `as *`.
    fn find_built_in<T>(&self, ns: Option<u32>, has: impl Fn(&'static str) -> Option<T>) -> R<Option<T>> {
        let caller = self.caller();
        let Some(ns) = ns else {
            return Ok(self.vars.star_built_in(caller, has));
        };
        Ok(match self.vars.used_as(&self.v, caller, ns)? {
            Used::BuiltIn(name) => has(name),
            Used::Module(_) => None,
        })
    }

    /// The value of a global, which `as *` may supply. Undef if none does.
    #[inline]
    fn variable(&mut self, slot: u32) -> R<V> {
        self.vars.price_of_a_name(slot);
        self.vars.variable(&self.v, slot)
    }

    // ---- calculations ---------------------------------------------------

    /// Evaluates a calculation, or returns `None` if the Sass function of
    /// the same name applies instead.
    fn calculation(&mut self, kind: CalcKind, name: u32, args: &Args) -> R<Option<V>> {
        let simple = args.named_len == 0 && args.rest == NONE;
        if kind == CalcKind::Abs && simple && args.len == 1 {
            // A number in a variable, by far the commonest argument.
            if let Expr::Local(slot) = self.ast.exprs[self.ast.extra[args.start as usize] as usize] {
                if let K::Num(u, n) = self.local(slot).k() {
                    if u != PERCENT {
                        return Ok(Some(V::Num(u, n.abs())));
                    }
                }
            }
        }
        if kind.legacy() {
            let safe = simple
                && (args.start..args.start + args.len).all(|i| self.calc_safe(self.ast.extra[i as usize]));
            if !safe {
                return Ok(None);
            }
        } else if !simple {
            let what = if args.named_len > 0 { "Keyword" } else { "Rest" };
            return error(format!("{what} arguments can't be used with calculations."));
        }
        if args.len == 0 {
            return error("Missing argument.");
        }
        let legacy = if kind.legacy() { name } else { NONE };
        let mut values = Vec::with_capacity(args.len as usize);
        for i in 0..args.len {
            let v = self.calc_operand(self.ast.extra[(args.start + i) as usize], legacy)?;
            values.push(if kind == CalcKind::Pow { v } else { self.v.calc_simplify(v)? });
        }
        self.v.calculate(kind, name, &values).map(Some).map_err(|e| self.calculation_failed(e, args, &values))
    }

    /// Whether an expression could be part of a calculation.
    fn calc_safe(&self, e: u32) -> bool {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => match self.ast.lits[l as usize].k() {
                K::Num(..) => true,
                K::Str(false, id) => is_word(self.v.text(id)),
                _ => false,
            },
            Expr::Text(false, t) => match self.ast.parts(t) {
                [first, ..] if first & EXPR == 0 => is_word(self.v.text(*first)),
                _ => true,
            },
            Expr::Local(_)
            | Expr::Maybe(..)
            | Expr::Sight(_)
            | Expr::Global(_)
            | Expr::NsVar(_)
            | Expr::Call(_)
            | Expr::If(_)
            | Expr::UnevenIf(_)
            | Expr::Branches(_) => true,
            Expr::Paren(a) | Expr::NotCss(a) => self.calc_safe(a),
            Expr::Bin(Op::Add | Op::Sub | Op::Mul | Op::Div, a, b) | Expr::Div(a, b) | Expr::Slash(a, b) => {
                self.calc_safe(a) && self.calc_safe(b)
            }
            Expr::List(l) => {
                let l = self.ast.lists[l as usize];
                l.sep == Sep::Space
                    && !l.brackets
                    && (l.start..l.start + l.len).all(|i| self.calc_safe(self.ast.extra[i as usize]))
            }
            _ => false,
        }
    }

    fn calc_operand(&mut self, e: u32, legacy: u32) -> R<V> {
        let v = match self.ast.exprs[e as usize] {
            Expr::NotCss(inner) => return self.calc_operand(inner, legacy),
            Expr::Paren(inner) => {
                let v = self.calc_operand(inner, legacy)?;
                if let K::Str(false, id) = v.k() {
                    let text = format!("({})", self.v.text(id));
                    self.v.str(false, &text)
                } else {
                    v
                }
            }
            Expr::Bin(op @ (Op::Add | Op::Sub | Op::Mul | Op::Div), a, b) => {
                if !self.ast.tight.is_empty() && self.ast.tight.contains(&e) {
                    let message = "\"+\" and \"-\" must be surrounded by whitespace in calculations.";
                    return error_at(message, Marks::at(self.operator_of(e)));
                }
                let a = self.calc_operand(a, legacy)?;
                let b = self.calc_operand(b, legacy)?;
                let result = self.v.calc_operate(op, a, b, legacy);
                if !self.v.said.is_empty() {
                    self.pass_on(self.ast.expr_spans[e as usize]);
                }
                return result.map_err(|error| located(error, self.ast.expr_spans[e as usize]));
            }
            Expr::Div(a, b) | Expr::Slash(a, b) => {
                let a = self.calc_operand(a, legacy)?;
                let b = self.calc_operand(b, legacy)?;
                let result = self.v.calc_operate(Op::Div, a, b, legacy);
                return result.map_err(|error| located(error, self.ast.expr_spans[e as usize]));
            }
            Expr::Lit(l) => match self.ast.lits[l as usize].k() {
                K::Str(false, id) if is_word(self.v.text(id)) => match self.v.text(id).to_ascii_lowercase().as_str() {
                    "pi" => V::Num(0, std::f64::consts::PI),
                    "e" => V::Num(0, std::f64::consts::E),
                    "infinity" => V::Num(0, f64::INFINITY),
                    "-infinity" => V::Num(0, f64::NEG_INFINITY),
                    "nan" => V::Num(0, f64::NAN),
                    _ => V::Str(false, id),
                },
                K::List(_) => return unsupported("a list in a calculation"),
                K::Num(..) => return Ok(self.ast.lits[l as usize]),
                _ => return error_at("This expression can't be used in a calculation.", Marks::at(self.ast.expr_spans[e as usize])),
            },
            Expr::Local(_)
            | Expr::Maybe(..)
            | Expr::Sight(_)
            | Expr::Global(_)
            | Expr::NsVar(_)
            | Expr::Call(_)
            | Expr::If(_)
            | Expr::UnevenIf(_) => self.expr(e)?,
            Expr::Text(false, _) if self.calc_safe(e) => self.expr(e)?,
            Expr::List(_) => return unsupported("a list in a calculation"),
            Expr::Bin(..) => {
                // At the operator.
                return error_at("This operation can't be used in a calculation.", Marks::at(self.operator_of(e)));
            }
            _ => {
                let at = self.ast.expr_spans[e as usize];
                return error_at("This expression can't be used in a calculation.", Marks::at(at));
            }
        };
        let v = self.v.unslash(v);
        match v.k() {
            K::Num(..) | K::Calc(_) | K::Str(false, _) | K::CalcOp(_) => Ok(v),
            _ => {
                let at = self.ast.expr_spans[e as usize];
                error_at(format!("Value {} can't be used in a calculation.", self.v.show(v)), Marks::at(at))
            }
        }
    }

    #[cold]
    fn not_css(&self, e: u32) -> R<V> {
        if let Expr::Paren(_) = self.ast.exprs[e as usize] {
            return error_at("Parentheses aren't allowed in plain CSS.", Marks::at(self.ast.expr_spans[e as usize]));
        }
        error_at("Operators aren't allowed in plain CSS.", Marks::at(self.operator_of(e)))
    }

    /// Where the operator of a binary operation is.
    #[cold]
    fn operator_of(&self, e: u32) -> Span {
        let Expr::Bin(_, a, b) = self.ast.exprs[e as usize] else { unreachable!() };
        let between = Span(self.ast.outer_span(a).1, self.ast.outer_span(b).0);
        let text = self.files.sources.text(between);
        let start = between.0 + (text.len() - text.trim_start().len()) as u32;
        Span(start, start + text.trim().len() as u32)
    }

    // ---- expressions ----------------------------------------------------

    /// `expr`, without a call for a literal or a local variable.
    #[inline(always)]
    fn operand(&mut self, e: u32) -> R<V> {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => Ok(self.ast.lits[l as usize]),
            Expr::Local(slot) if !self.local(slot).is_undef() => {
                self.vars.price_of_a_name(slot);
                Ok(self.local(slot))
            }
            _ => self.expr(e),
        }
    }

    pub(super) fn expr(&mut self, e: u32) -> R<V> {
        self.evaluate(e).map_err(|error| located(error, self.ast.expr_spans[e as usize]))
    }

    #[inline(always)]
    fn evaluate(&mut self, e: u32) -> R<V> {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => Ok(self.ast.lits[l as usize]),
            Expr::Local(slot) => {
                self.vars.price_of_a_name(slot);
                defined(self.local(slot))
            }
            Expr::Global(slot) => {
                let v = self.variable(slot)?;
                defined(v)
            }
            Expr::Maybe(slot, global) => {
                let mut v = self.local(slot);
                if v.is_undef() {
                    v = self.variable(global)?;
                } else {
                    self.vars.price_of_a_name(slot);
                }
                defined(v)
            }
            Expr::Sight(id) => {
                let v = self.look(id)?;
                defined(v)
            }
            Expr::Call(c) => self.call(c, e),
            Expr::Bin(op, a, b) => {
                let a = self.operand(a)?;
                let b = self.operand(b)?;
                self.v.binary(op, a, b)
            }
            Expr::If(parts) => {
                let at = parts as usize;
                let cond = self.operand(self.ast.extra[at])?;
                let e = self.ast.extra[at + if truthy(cond) { 1 } else { 2 }];
                let v = self.operand(e)?;
                Ok(self.plain(v, e))
            }
            Expr::UnevenIf(call) => self.uneven_if(call, self.ast.expr_spans[e as usize]),
            Expr::Branches(branches) => self.branches(branches),
            Expr::Condition(kind, of) => self.condition(kind, of),
            Expr::And(a, b) => {
                let v = self.operand(a)?;
                if truthy(v) { self.operand(b) } else { Ok(v) }
            }
            Expr::Or(a, b) => {
                let v = self.operand(a)?;
                if truthy(v) { Ok(v) } else { self.operand(b) }
            }
            Expr::Not(a) => Ok(V::Bool(!truthy(self.operand(a)?))),
            Expr::Text(quoted, t) => Ok(V::Str(quoted, self.template(t, As::Raw)?)),
            Expr::List(l) => {
                let l = self.ast.lists[l as usize];
                let mut items = [V::Null; 8];
                if l.len <= 8 {
                    for i in 0..l.len {
                        items[i as usize] = self.operand(self.ast.extra[(l.start + i) as usize])?;
                    }
                    return Ok(self.v.list(&items[..l.len as usize], l.sep, l.brackets));
                }
                let mut items = Vec::with_capacity(l.len as usize);
                for i in 0..l.len {
                    items.push(self.operand(self.ast.extra[(l.start + i) as usize])?);
                }
                Ok(self.v.list(&items, l.sep, l.brackets))
            }
            Expr::Map(start, pairs) => {
                let mut values = Vec::with_capacity(pairs as usize * 2);
                for i in 0..pairs * 2 {
                    values.push(self.operand(self.ast.extra[(start + i) as usize])?);
                }
                self.v.map_from_pairs(&values).map_err(|e| self.duplicate_key(e, start, &values))
            }
            Expr::Div(a, b) => {
                let left = self.operand(a)?;
                let right = self.operand(b)?;
                let v = self.v.binary(Op::Div, left, right)?;
                if let (K::Num(..), K::Num(..)) = (self.v.unslash(left).k(), self.v.unslash(right).k()) {
                    self.say_division(e);
                }
                Ok(v)
            }
            Expr::Slash(a, b) => {
                let left = self.operand(a)?;
                let right = self.operand(b)?;
                let v = self.v.binary(Op::Div, left, right)?;
                if self.ast.own_calculation && (self.is_own_call(a)? || self.is_own_call(b)?) {
                    if self.v.tell && matches!((self.v.unslash(left).k(), self.v.unslash(right).k()), (K::Num(..), K::Num(..))) {
                        self.ast.exprs[e as usize] = Expr::Div(a, b);
                        self.say_division(e);
                    }
                    return Ok(v);
                }
                match (v.k(), self.v.unslash(left).k(), self.v.unslash(right).k()) {
                    (K::Num(unit, n), K::Num(..), K::Num(..)) => {
                        Ok(self.v.slash(SlashNum { unit, n, left, right }))
                    }
                    _ => Ok(v),
                }
            }
            Expr::Paren(a) => self.operand(a),
            Expr::NotCss(a) => self.not_css(a),
            Expr::Neg(a) => {
                let v = self.value_of(a)?;
                match v.k() {
                    K::Num(u, n) => Ok(V::Num(u, -n)),
                    _ => self.v.prefixed(b'-', v),
                }
            }
            Expr::Pos(a) => {
                let v = self.value_of(a)?;
                match v.k() {
                    K::Num(..) => Ok(v),
                    _ => self.v.prefixed(b'+', v),
                }
            }
            Expr::UnaryDiv(a) => {
                let v = self.value_of(a)?;
                self.v.prefixed(b'/', v)
            }
            Expr::Parent => {
                self.vars.impure();
                Ok(self.sheet.parent_selector(&mut self.v))
            }
            Expr::Css(a) => {
                let v = self.operand(a)?;
                let mark = self.v.draft();
                self.v.draft_value(v, Form::Css, true)?;
                Ok(V::Str(false, self.v.intern_draft(mark)))
            }
            Expr::NsVar(r) => {
                let slot = self.named(r, Kind::Var)?;
                self.ast.exprs[e as usize] = Expr::Global(slot);
                Ok(self.vars.read(slot))
            }
        }
    }

    /// A value that is stored or passed on, which ends any slash that still
    /// separates two numbers. It is that of the expression `e`.
    #[inline(always)]
    fn plain(&mut self, v: V, e: u32) -> V {
        if let K::Slash(_) = v.k() { self.say_slash(v, self.ast.outer_span(e)) } else { v }
    }

    /// The same for what the call `e` returns.
    #[inline(always)]
    fn returned(&mut self, v: V, e: u32) -> V {
        self.plain_at(v, self.ast.expr_spans[e as usize])
    }

    #[inline(always)]
    fn plain_at(&mut self, v: V, at: Span) -> V {
        if let K::Slash(_) = v.k() { self.say_slash(v, at) } else { v }
    }

    fn value_of(&mut self, e: u32) -> R<V> {
        let v = self.expr(e)?;
        Ok(self.v.unslash(v))
    }
}

/// The value of a custom property on one line, as compressed CSS has it.
fn fold(text: &str) -> String {
    let mut lines = text.split('\n');
    let mut folded = lines.next().unwrap().to_owned();
    let mut lines = lines.map(|line| line.trim_start_matches([' ', '\t', '\r', '\x0c'])).peekable();
    while let Some(line) = lines.next() {
        // Empty lines are white space before the next one.
        if !line.is_empty() || lines.peek().is_none() {
            folded.push(' ');
            folded.push_str(line);
        }
    }
    folded
}

/// The value of a custom property without the indentation that its lines have
/// in common, which is at most `column`. The space after its last line that
/// has any text becomes one space.
fn unindent(text: &str, column: usize) -> String {
    let blank = |line: &str| line.bytes().all(|b| matches!(b, b' ' | b'\t'));
    let (mut lines, mut ends) = (text.split('\n').collect::<Vec<_>>(), "");
    while lines.len() > 1 && blank(lines[lines.len() - 1]) {
        (lines, ends) = (lines[..lines.len() - 1].to_vec(), " ");
    }
    let indentation = |line: &&str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let least = lines[1..].iter().filter(|line| !blank(line)).map(indentation).min();
    let Some(least) = least else {
        // Dart Sass keeps a space that belongs to an escape.
        let text = lines[0].trim_end_matches([' ', '\t', '\r', '\x0c']);
        let escaped = text.ends_with('\\') && text.len() < lines[0].len();
        return format!("{} ", &lines[0][..text.len() + usize::from(escaped)]);
    };
    let mut out = lines[0].to_owned();
    for line in &lines[1..] {
        out.push('\n');
        if !blank(line) {
            out.push_str(&line[least.min(column)..]);
        }
    }
    out + ends
}
