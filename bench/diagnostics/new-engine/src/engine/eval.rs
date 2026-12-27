//! Runs statements and expressions. Local variables live in slots of one
//! stack.

use super::call::{ArgList, MOST_PLACES, misfit, place, simple_places};
use super::errors::ClashPlaces;
use super::hosted::Hosted;
use super::loops::Loops;
use super::messages::Said;
use super::origins::{Origins, Track};
use super::watch::Watch;
use crate::files::{FileTree, Files};
use crate::host::{Host, Syntax};
use crate::program::*;
use crate::report::Style;
use crate::sheet::{Map, Sheet};
use crate::values::builtins::{self, BUILTINS, Builtin, Does};
use crate::values::calc::{CalcKind, calc_symbol};
use crate::values::sass_modules::{behaves_as, builtin_mixin, builtin_mixin_name, builtin_module};
use crate::values::signatures::{too_many, unknown_names};
use crate::values::*;
use crate::vars::{Config, Current, Forward, Given, Keeper, Member as Kind, NsRef, Used, Vars};
use crate::{Options, Output, url};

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
    /// A function or mixin of `sass:meta`.
    Meta(&'static str),
}

/// What a template is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum As {
    Css,
    /// Strings stay as they are instead of folding newlines.
    Raw,
    Name,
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
    /// All that ran, some of them more than once.
    pub loaded: Vec<u32>,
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
    /// Whether calculations stay as they are written, as in `@supports`.
    pub keep_calculations: bool,
}

/// A style rule for warnings about its selector.
#[derive(Clone, Copy)]
pub(super) struct OpenRule {
    pub node: u32,
    /// The statement, its selector and what that gave.
    pub stmt: u32,
    pub sel: Tpl,
    pub text: u32,
    /// The frame that it runs in, and the one around that.
    pub base: usize,
    pub outer: u32,
}

/// A file that was parsed in an environment.
#[derive(Clone, Copy)]
pub(super) struct Parsed {
    pub path: u32,
    pub env: u32,
    /// See `File::quiet`.
    pub quiet: bool,
    pub block: Block,
    pub slots: u32,
    /// Set if it is imported and uses modules.
    pub own: Option<Own>,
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
    /// Set in a run that has to find the places of a clash.
    pub(super) clash: Option<ClashPlaces>,
    /// Set if another compile may follow.
    pub(super) watch: Option<Box<Watch<'a>>>,
}

/// The value of a variable, unless it has none.
fn defined(v: V) -> R<V> {
    if v.is_undef() { error("Undefined variable.") } else { Ok(v) }
}

/// The global built-in function whose name is this text: a tagged id for
/// `V::Func`.
pub(super) fn global_function(name: u32) -> Option<u32> {
    let at = name.wrapping_sub(FIRST_NAME);
    BUILTINS.get(at as usize).filter(|b| !b.name.contains('.')).map(|_| BUILTIN | at)
}

const MAX_DEPTH: usize = 400;

impl<'a> Engine<'a> {
    pub fn new(tree: &'a FileTree, options: &'a Options<'a>, host: &'a Host<'a>, track: Track, bump: &'a Bump) -> Self {
        let said = Said::new(options);
        let mut v = Values::new(bump, BUILTINS.iter().map(|b| b.name));
        v.tell = said.tells();
        Engine {
            files: Files::new(tree, options, host),
            v,
            vars: Vars::new(),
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
                loaded: Vec::new(),
                loads: Vec::new(),
                caller: 0,
                parsed: Vec::new(),
                notices: Vec::new(),
                kept: Vec::new(),
                rules: Vec::new(),
                keep_calculations: false,
            },
            style: &options.style,
            said,
            origins: Origins::new(track),
            hosted: Hosted::new(host),
            clash: None,
            watch: None,
        }
    }

    // ---- files ----------------------------------------------------------

    /// Compiles `entry`. `clash` is the error of an earlier run, if it needs
    /// this one to find its places.
    pub fn compile(&mut self, entry: &str, clash: Option<Box<Error>>) -> R<(String, Option<Map>)> {
        let Some((e, clash)) = clash.and_then(|e| e.clash.map(|clash| (e, clash))) else {
            // Something else may have been wrong before.
            return self
                .run(entry)
                .map_err(|e| if e.unsupported { e } else { self.sheet.clash(&mut self.v).unwrap_or(e) });
        };
        self.sheet.stop = clash.at;
        self.clash = Some(ClashPlaces::of(clash));
        match self.run(entry) {
            Err(stopped) if !stopped.unsupported => Err(self.place_clash(e)),
            _ => unsupported(e.message),
        }
    }

    /// The result of a compile that is done.
    pub fn output(&mut self, (css, map): (String, Option<Map>)) -> Output {
        let (paths, mut seen) = (&self.run.loaded, Table::default());
        let mut new = || {
            let first = paths.iter().filter(|&&path| seen.insert(path, ()).is_none());
            first.filter_map(|&path| url::of_file(self.v.text(path))).collect()
        };
        let loaded = match &mut self.watch {
            Some(watch) => {
                if watch.loaded.0 != *paths {
                    watch.loaded = (paths.clone(), new());
                }
                watch.loaded.1.clone()
            }
            None => new(),
        };
        Output { css, map: map.map(|map| self.source_map(map)), messages: self.messages(true), loaded }
    }

    pub(super) fn run(&mut self, entry: &str) -> R<(String, Option<Map>)> {
        self.files.host.again_after(0);
        let path = self.files.entry(&mut self.v, entry)?;
        self.vars.enter_module(path, Config::default());
        self.add_host_functions()?;
        self.starts_loading(path, "")?;
        self.run_file(path, false, false)?;
        self.sheet.finish(&mut self.v, &self.files.sources)
    }

    /// Before the program runs again. An error may have stopped it anywhere.
    pub(super) fn start_run(&mut self) {
        let run = &mut self.run;
        run.stack.clear();
        run.contents.clear();
        run.prefix.clear();
        run.frames.clear();
        run.loading.clear();
        run.loaded.clear();
        run.loads.clear();
        run.kept.clear();
        run.rules.clear();
        (run.base, run.outer, run.content, run.file) = (0, NONE, NONE, NONE);
        run.keep_calculations = false;
        self.hosted.calls = 0;
        self.v.cut_draft(0);
        self.v.said.clear();
        self.v.tell = self.said.tells();
        self.origins.on = self.origins.track != Track::None;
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

    fn run_file(&mut self, id: u32, quiet: bool, imported: bool) -> R<()> {
        self.run.loaded.push(id);
        let env = self.vars.current.env;
        let known = || self.run.parsed.iter().position(|p| (p.path, p.env, p.quiet) == (id, env, quiet));
        let number = if self.watch.is_some() {
            self.parsed_again(id, quiet, imported)?
        } else if let Some(number) = known() {
            number
        } else {
            let file = self.files.open(&mut self.v, id, quiet)?;
            let parser = Parser::new(&mut self.v, &mut self.ast, &mut self.vars, &mut self.files, file, env, imported);
            let Whole { block, slots, own, notices, .. } = parser.file()?;
            self.run.parsed.push(Parsed { path: id, env, quiet, block, slots, own });
            self.run.notices = notices;
            self.run.parsed.len() - 1
        };
        let parsed = self.run.parsed[number];
        let notices = std::mem::take(&mut self.run.notices);
        self.say_notices(&notices)?;
        let file = self.switch_file(id);
        let base = self.run.base;
        let new_base = self.run.stack.len();
        self.run.stack.resize(new_base + parsed.slots as usize, V::Undef);
        self.run.base = new_base;
        match parsed.own {
            Some(own) => self.import_with_modules(number, parsed.block, own, None)?,
            None => self.statements_of(number, parsed.block)?,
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

    /// Runs those of a file that is `parsed`.
    fn statements_of(&mut self, number: usize, block: Block) -> R<()> {
        if self.watch.is_some() { self.play(number) } else { self.exec(block).map(drop) }
    }

    /// Says which file runs now. Returns the one that did.
    pub(super) fn switch_file(&mut self, id: u32) -> u32 {
        self.sheet.plain = id != NONE && self.files.syntax(&self.v, id) == Syntax::Css;
        std::mem::replace(&mut self.run.file, id)
    }

    /// Runs an imported file that uses modules. `inline` is the `@import` if
    /// that is in a block. Otherwise the file has a number in `Run::parsed`.
    fn import_with_modules(&mut self, number: usize, block: Block, own: Own, inline: Option<u32>) -> R<()> {
        let settled = self.vars.links.settled;
        if inline.is_some() {
            // Nobody finds its names again after an edit, so nothing keeps them.
            self.vars.recorder.record.vague = true;
            self.vars.links.settled = false;
        }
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
            config = Some(self.vars.implicit_config(locals)?);
        }
        let before = self.vars.start_import(own.env, config);
        if own.user {
            self.sheet.start_part();
        }
        match inline {
            Some(_) => _ = self.exec(block)?,
            None => self.statements_of(number, block)?,
        }
        let part = own.user.then(|| self.sheet.end_part());
        self.vars.links.settled = settled;
        let forwarded = self.vars.end_import(&mut self.v, own.env, before, inline.is_some());
        if let (Some((count, names)), Some(id)) = (forwarded, inline) {
            let Inline { here, callables_here, visible, before, again, .. } = self.ast.inlines[id as usize];
            let callables = self.ast.parts(callables_here).chunks(2).any(|c| {
                let member = if c[0] & MIXIN != 0 { Kind::Mixin } else { Kind::Function };
                names.contains(&(member, c[0] & !MIXIN)) && !self.local(c[1]).is_undef()
            });
            if callables {
                return unsupported("@import of a file that forwards a function or mixin that the block has too");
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
                let global = self.vars.slot(self.vars.now, Kind::Var, sym);
                if again || outside || !self.vars.read(global).is_undef() {
                    // Which one Dart Sass finds depends on what it looked at last.
                    return unsupported("@import of a file that forwards a variable of the block and one around it");
                }
            }
        }
        match part {
            Some(part) => {
                // In a statement this belongs to what that prints.
                let alone = self.watch.as_ref().is_some_and(|watch| !watch.inside);
                let done = self.sheet.print_part(&mut self.v, part, !self.run.prefix.is_empty(), alone);
                done.map_err(|e| self.at_print(e))
            }
            None => Ok(()),
        }
    }

    /// Finds the file for the last load, which is in the file `from`, and whether
    /// nobody wants warnings about it.
    fn resolve(&mut self, from: u32, url: u32, import: bool) -> R<(u32, bool)> {
        let found = self.files.find(&mut self.v, from, url, import);
        let (path, quiet) = found.map_err(|e| self.at_load(e))?;
        self.warn_about_directory(from, path)?;
        let by = self.run.frames[self.run.frames.len() - 1].at;
        Ok((path, quiet || self.said.quiet_deps && self.files.sources.is_quiet(by.0)))
    }

    /// Runs the file of an `@import` in a block, which is a part of that.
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
        self.warn_about_directory(self.run.file, path)?;
        let notices = std::mem::take(&mut self.ast.inlines[id as usize].notices);
        let said = self.say_notices(&notices);
        if self.watch.is_some() {
            // Another run has to say them too.
            self.ast.inlines[id as usize].notices = notices;
        }
        said?;
        self.run.loaded.push(path);
        let file = self.switch_file(path);
        match own {
            Some(own) => self.import_with_modules(0, body, own, Some(id))?,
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
            if u.name != NONE {
                self.vars.use_built_in(u.name, name);
                return Ok(());
            }
            let module = self.built_in(name)?;
            return self.vars.use_module(&self.v, u.name, module, at);
        }
        let mut config = Config::default();
        if u.with_len > 0 {
            let mut values = Vec::new();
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
        let config = passed.take_config();
        if let Some(name) = self.v.text(u.url).strip_prefix("sass:").and_then(builtin_module) {
            if u.with_len > 0 {
                return error_at("Built-in modules can't be configured.", Marks::at(at));
            }
            let module = self.built_in(name)?;
            return self.vars.forward(&mut self.v, rule, module, &passed, config);
        }
        self.enter(at, Member::Forward)?;
        let (module, left, first) = self.load(self.run.file, u.url, config, false)?;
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

    /// A built-in module as one like any other. The parser needs none for its
    /// members with a namespace.
    pub(super) fn built_in(&mut self, name: &'static str) -> R<u32> {
        let path = self.v.intern_static(name);
        if let Some(module) = self.vars.loaded(path, &Config::default())? {
            return Ok(module);
        }
        self.vars.enter_module(path, Config::default());
        let module = self.vars.now;
        self.sheet.enter_module(module);
        self.vars.fill_built_in(&mut self.v, name);
        self.ast.own_calculation = true;
        self.sheet.leave_module();
        self.vars.leave_module(&mut self.v);
        Ok(module)
    }

    /// Evaluates what `extra[at..]` says that a `with` gives.
    fn given(&mut self, at: u32) -> R<Given> {
        let [sym, e, _, start, end] = self.ast.extra[at as usize..][..WITH as usize] else { unreachable!() };
        let value = self.stored(e)?;
        let origin = self.origin_if_on(e);
        Ok(Given { sym, value, at: Span(start, end), origin })
    }

    /// Runs the module unless it ran before. Returns it, the configuration
    /// that nothing used and whether it ran now. `named` is whether messages
    /// name the module.
    pub(super) fn load(&mut self, from: u32, url: u32, config: Config, named: bool) -> R<(u32, Config, bool)> {
        let (id, quiet) = self.resolve(from, url, false)?;
        let what = |engine: &Self| {
            if named { engine.style.path(engine.v.text(id)) } else { "this module".to_owned() }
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
        let module = self.vars.now;
        self.sheet.enter_module(module);
        self.run_file(id, quiet, false)?;
        self.sheet.leave_module();
        self.run.loading.pop();
        self.run.loads.push((id, self.run.frames[self.run.frames.len() - 1].at));
        Ok((module, self.vars.leave_module(&mut self.v), true))
    }

    // ---- statements -----------------------------------------------------

    /// Runs statements. True when `@return` ended them.
    pub(super) fn exec(&mut self, block: Block) -> R<bool> {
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
                let v = self.stored(e)?;
                self.note_local(slot, e);
                self.set_local(slot, v);
            }
            Stmt::DefaultLocal(slot, e) => {
                if self.local(slot).is_unset() {
                    let v = self.stored(e)?;
                    self.note_local(slot, e);
                    self.set_local(slot, v);
                }
            }
            Stmt::SetGlobal(slot, e) => self.set_global(slot, e)?,
            Stmt::DefaultGlobal(slot, e, top) => {
                if let Some((v, origin)) = top.then(|| self.vars.take_configured(slot)).flatten() {
                    let slot = self.vars.assigned(&self.v, slot)?;
                    self.note_global_origin(slot, origin);
                    self.vars.set(slot, v);
                    return Ok(false);
                }
                let holder = self.vars.holder(&self.v, slot);
                if self.vars.read(holder).is_unset() {
                    self.set_global(slot, e)?;
                }
            }
            Stmt::SetSight(id) => self.set_sight(id)?,
            Stmt::NewGlobal(slot, sight, top) => {
                let at = self.ast.stmt_spans[i as usize + 1];
                let set = sight != NONE && !self.look(sight).map_err(|e| located(e, at))?.is_unset()
                    || matches!(self.ast.stmts[i as usize + 1], Stmt::DefaultGlobal(_, _, true))
                        && self.vars.is_configured(slot);
                if !set && matches!(self.vars.variable(&self.v, slot), Ok(v) if v.is_undef()) {
                    let source = self.files.sources.text(at);
                    let name = &source[..1 + source[1..].bytes().position(|c| !is_name(c)).unwrap_or(0)];
                    self.say_new_global(name, top, at)?;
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
                self.run.ret = self.stored(e)?;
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
                self.not_in_declaration("Supports rules")?;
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
                let (id, quiet) = self.resolve(self.run.file, url, true)?;
                self.starts_loading(id, "This file is already being loaded.")?;
                self.run_file(id, quiet, true)?;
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
                self.extender(span)?;
                let target = self.name_of(text)?;
                if !self.run.prefix.is_empty() {
                    return error("@extend may only be used within style rules.");
                }
                let done = self.sheet.extend(&mut self.v, target, optional, span);
                done.map_err(|e| self.in_template(e, text, i))?;
            }
            Stmt::Warn(e) | Stmt::Debug(e) => {
                let v = self.operand(e)?;
                if !matches!(v.k(), K::Str(..)) && matches!(self.ast.stmts[i as usize], Stmt::Warn(_)) {
                    let mut text = String::new();
                    let written = self.v.write(&mut text, v, Form::Css, true);
                    written.map_err(|error| located(error, self.ast.outer_span(e)))?;
                }
                self.vars.impure();
                if self.v.tell && self.said.wanted {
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
            Stmt::DefineMixin(slot, id) => self.vars.define(Kind::Mixin, slot, id, false)?,
            Stmt::DefineFunction(slot, id) => {
                let built_in = self.ast.callables[id as usize].name < FIRST_NAME + BUILTINS.len() as u32;
                self.vars.define(Kind::Function, slot, id, built_in)?;
            }
            Stmt::DefineLocal(slot, id) => self.define_local(slot, id)?,
            Stmt::SetNs(r, e, default) => {
                let name = self.ast.ns_refs[r as usize];
                // Nobody notes what the name stands for.
                self.vars.recorder.record.vague = true;
                if default && !matches!(self.vars.read(self.vars.named(&self.v, name, Kind::Var)?).k(), K::Null) {
                    return Ok(false);
                }
                // Even if there is no such variable.
                let v = self.operand(e)?;
                let slot = self.vars.named_assigned(&self.v, name)?;
                let v = self.plain(v, e)?;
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
    fn define_local(&mut self, slot: u32, id: u32) -> R<()> {
        let base = self.run.base as u32;
        let callable = &mut self.ast.callables[id as usize];
        if callable.taken || !matches!(callable.outer, NONE) && callable.outer != base {
            return unsupported("a callable of a block that runs again, which something refers to or in another place");
        }
        callable.outer = base;
        self.vars.recorder.lost = Some("a function or mixin in a block");
        self.vars.capture()?;
        self.set_local(slot, V::Func(id));
        Ok(())
    }

    fn set_global(&mut self, slot: u32, e: u32) -> R<()> {
        let v = self.stored(e)?;
        let slot = self.vars.assigned(&self.v, slot)?;
        self.note_global(slot, e);
        self.vars.set(slot, v);
        Ok(())
    }

    fn local(&self, slot: u32) -> V {
        self.run.stack[self.run.base + slot as usize]
    }
    fn set_local(&mut self, slot: u32, v: V) {
        self.run.stack[self.run.base + slot as usize] = v;
    }

    /// Where a slot is on the stack that may be marked `OUTER`.
    pub(super) fn place_of(&self, slot: u32) -> usize {
        let base = if slot & OUTER == 0 { self.run.base } else { self.run.outer as usize };
        base + (slot & !OUTER) as usize
    }

    // ---- variables that may not exist -----------------------------------

    /// The first local variable of a sight that exists.
    fn local_in_sight(&self, sight: Sight) -> Option<u32> {
        let slots = sight.slots as usize..(sight.slots + sight.len) as usize;
        self.ast.extra[slots].iter().copied().find(|&slot| !self.run.stack[self.place_of(slot)].is_undef())
    }

    /// The local or the global slot of a sight that has the variable now. See
    /// `place_of`.
    pub(super) fn found_in_sight(&mut self, sight: u32) -> (u32, u32) {
        let sight = self.ast.sights[sight as usize];
        (self.local_in_sight(sight).unwrap_or(NONE), sight.global)
    }

    /// The value of the variable in sight, or Undef.
    #[cold]
    pub(super) fn look(&mut self, sight: u32) -> R<V> {
        let sight = self.ast.sights[sight as usize];
        match self.local_in_sight(sight) {
            Some(slot) => Ok(self.run.stack[self.place_of(slot)]),
            None if sight.global == NONE => Ok(V::Undef),
            None => self.variable(sight.global),
        }
    }

    #[cold]
    fn set_sight(&mut self, id: u32) -> R<()> {
        let set = self.ast.set_sights[id as usize];
        if set.default && !self.look(set.sight)?.is_unset() {
            return Ok(());
        }
        if set.global {
            return self.set_global(set.own, set.value);
        }
        let v = self.stored(set.value)?;
        let sight = self.ast.sights[set.sight as usize];
        let mut slot = self.local_in_sight(sight);
        if slot.is_none() && sight.global != NONE && self.vars.read(sight.global).is_undef() {
            let sym = self.vars.name_of(sight.global);
            if let Some(slot) = self.vars.assigned_in_blocks(sym)? {
                self.note_global(slot, set.value);
                self.vars.set(slot, v);
                return Ok(());
            }
        }
        // Flow control at the top level sets globals that exist already.
        if slot.is_none() && set.flow && sight.global != NONE && self.vars.is_global(&self.v, sight.global)? {
            self.note_global(sight.global, set.value);
            self.vars.set(sight.global, v);
            return Ok(());
        }
        let at = self.place_of(*slot.get_or_insert(set.own));
        if self.origins.on {
            let origin = self.origin_of(set.value);
            self.origins.note(at, origin);
        } else if at < self.run.base && self.origins.track == Track::Rules {
            self.origins.missed = true;
        }
        self.run.stack[at] = v;
        Ok(())
    }

    // ---- loops ----------------------------------------------------------

    fn each(&mut self, id: u32) -> R<bool> {
        let each = self.ast.eaches[id as usize];
        let v = self.expr(each.list)?;
        // The body can change the variable that holds the list.
        let origin = self.origin_if_on(each.list);
        let slot = |e: &Self, i: u32| e.ast.extra[(each.vars + i) as usize];
        if let (K::Map(m), 2) = (v.k(), each.vars_len) {
            for entry in self.v.map_at(m).entries() {
                let (a, b) = (slot(self, 0), slot(self, 1));
                self.set_item(a, entry.key, each.list, origin)?;
                self.set_item(b, entry.value, each.list, origin)?;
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
                self.set_item(s, item, each.list, origin)?;
            } else {
                let parts = self.v.as_list(item);
                for i in 0..each.vars_len {
                    let v = parts.items().get(i as usize).copied().unwrap_or(V::Null);
                    let s = slot(self, i);
                    self.set_item(s, v, each.list, origin)?;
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
    fn set_item(&mut self, slot: u32, mut v: V, e: u32, origin: u32) -> R<()> {
        if let K::Slash(_) = v.k() {
            let at = self.written_at(e);
            v = self.say_slash(v, at, self.ast.expr_spans[e as usize])?;
        }
        if self.origins.on {
            self.origins.note(self.run.base + slot as usize, origin);
        }
        self.set_local(slot, v);
        Ok(())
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
        if unit != 0 && to_unit != 0 {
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
        let origin = self.origin_if_on(f.from);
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
        match self.ast.extra[t.start as usize..(t.start + t.len) as usize] {
            [] => return Ok(0),
            [only] if only & EXPR == 0 => return Ok(only),
            _ => {}
        }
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
                    K::Color(_) if what == As::Name => {
                        self.say_color(v, part & !EXPR)?;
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
        let mark = self.v.draft();
        let at = self.ast.expr_spans[e as usize];
        match self.ast.exprs[e as usize] {
            Expr::Text(false, t) => {
                self.append_template(t, As::Raw)?;
                self.v.draft_as_unquoted(mark, form);
                Ok(Some(self.v.draft() == mark))
            }
            Expr::List(l) => {
                let l = self.ast.lists[l as usize];
                let sep = match l.sep {
                    Sep::Space => " ",
                    Sep::Comma if form == Form::Short => ",",
                    Sep::Comma => ", ",
                    _ => return Ok(None),
                };
                if l.brackets || l.len == 0 {
                    return Ok(None);
                }
                let mut blank = true;
                for i in 0..l.len {
                    let at = self.v.draft();
                    if !blank {
                        self.v.draft_str(sep);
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
                let own = BUILTINS.len() as u32 + FIRST_NAME;
                if call.whose != Whose::Global
                    || call.slot == NONE
                    || call.sym < own
                    || self.callee(Kind::Function, &call).map_err(|e| located(e, at))? != NONE
                    || self.hosted.find(call.sym).is_some()
                    || self.v.text(call.name).bytes().any(|b| b.is_ascii_uppercase())
                {
                    return Ok(None);
                }
                self.append_call(call.name, &call.args).map_err(|e| not_plain(e, at))?;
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
        let done = match self.append_direct(d.value, form) {
            Ok(None) => {
                let v = self.expr(d.value)?;
                let blank = self.v.is_blank(v);
                self.v.draft_value(v, form, true).map(|()| blank)
            }
            Ok(Some(blank)) => Ok(blank),
            Err(e) => Err(e),
        };
        match done {
            Ok(true) if !self.prints_blank(mark) => self.v.cut_draft(mark),
            Ok(_) => {
                self.declaration_from(d.value, i);
                self.print_declaration(mark, name_end, ": ", d.span);
            }
            Err(e) => return self.unprintable(e, d, mark, name_end),
        }
        Ok(())
    }

    /// Whether the declaration whose name sits in the scratch text after `mark`
    /// is printed without a value. Only custom properties are.
    fn prints_blank(&self, mark: usize) -> bool {
        self.v.drafted(mark..).starts_with("--")
    }

    /// Says where the declaration `i` and its value `e` come from.
    fn declaration_from(&mut self, e: u32, i: u32) {
        self.says_from(i, |engine, _| engine.written_at(e).0);
    }

    /// Prints the name and value that sit in the scratch text after `mark`.
    pub(super) fn print_declaration(&mut self, mark: usize, name_end: usize, colon: &str, span: Span) {
        let text = self.v.drafted(mark..);
        let (name, value) = text.split_at(name_end - mark);
        self.sheet.declaration([&self.run.prefix, name], colon, value, span);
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
        if text.as_bytes().contains(&b'\n') {
            let text = if self.form == Form::Short {
                fold(text)
            } else {
                let start = self.ast.stmt_spans[i as usize].0;
                unindent(text, self.files.sources.place(start).2.column)
            };
            self.v.cut_draft(name_end);
            self.v.draft_str(&text);
        }
        self.declaration_from(d.value, i);
        self.print_declaration(mark, name_end, ":", d.span);
        Ok(())
    }

    fn comment(&mut self, id: u32) -> R<()> {
        if self.vars.in_function() {
            return Ok(());
        }
        let c = self.ast.comments[id as usize];
        let text = self.text_of(c.text)?;
        let s = self.v.text(text);
        // Dart Sass prints only the line for these.
        let hidden = s.starts_with("/*# sourceMappingURL=") || s.starts_with("/*# sourceURL=");
        self.sheet.comment(if hidden { "" } else { s }, c.column as usize, c.span);
        Ok(())
    }

    /// Runs a rule, which is the statement `i`.
    fn style_rule(&mut self, sel: Tpl, body: Block, span: Span, i: u32) -> R<()> {
        self.not_in_declaration("Style rules")?;
        self.vars.impure();
        let text = self.name_of(sel)?;
        self.says_from(i, |_, _| 0);
        if matches!(self.ast.stmts[i as usize], Stmt::AtRoot(..)) {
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
        let opened = self.sheet.open_rule(&mut self.v, text, span);
        if self.clash.is_some() {
            self.note_compounds(text, sel, i);
        }
        self.say_adjacent(text, sel, i)?;
        opened.map_err(|e| self.in_selector(e, text, sel, i))?;
        let (node, base) = (self.sheet.rule_node(), self.run.base);
        let done = self.watched_rule(sel, text, body, i);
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
        self.run.rules.push(OpenRule { node, stmt: i, sel, text, base: self.run.base, outer: self.run.outer });
        let bogus = self.sheet.bogus_rule();
        if let Some(rule) = bogus {
            self.keep_places(rule);
        }
        self.exec(body)?;
        if bogus.is_some() || self.sheet.bogus_extender() {
            self.say_bogus(bogus.unwrap_or(node))?;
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
        self.vars.impure();
        let text = self.name_of(query)?;
        self.says_from(i, |_, at| at);
        if self.clash.is_some() {
            self.note_query(text, query, span, i);
        }
        if self.sheet.open_media(&mut self.v, text, span).map_err(|e| self.in_template(e, query, i))? {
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
        self.not_in_declaration("At-rules")?;
        self.says_from(i, |engine, at| engine.after_name(at));
        let Some(body) = body else {
            self.sheet.statement(text, span);
            return Ok(());
        };
        let name = self.text_of(name)?;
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
            let v = self.stored(e)?;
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
            let v = self.stored(e)?;
            list.pos.push(v);
            list.origins.push(self.origin_if_on(e));
        }
        for i in 0..args.named_len {
            let at = (args.named + i * 2) as usize;
            let e = self.ast.extra[at + 1];
            let v = self.stored(e)?;
            let origin = self.origin_if_on(e);
            list.named.push((self.ast.extra[at], v, origin));
        }
        self.spread_rest(&mut list, args)?;
        Ok(list)
    }

    /// Adds the values of `$rest...` and `$keywords...`.
    fn spread_rest(&mut self, list: &mut ArgList, args: &Args) -> R<()> {
        if args.rest != NONE {
            let rest = self.expr(args.rest)?;
            self.say_slashes(rest, args.rest)?;
            let origin = self.origin_if_on(args.rest);
            let span = self.ast.outer_span(args.rest);
            list.spread(&mut self.v, rest, origin).map_err(|e| located(e, span))?;
            self.pass_on(span)?;
            if args.keyword_rest != NONE {
                let map = self.expr(args.keyword_rest)?;
                let span = self.ast.outer_span(args.keyword_rest);
                self.say_slashes(map, args.keyword_rest)?;
                let origin = self.origin_if_on(args.keyword_rest);
                match self.v.as_map(map) {
                    Some(m) => list.spread_map(&mut self.v, m, map, origin).map_err(|e| located(e, span))?,
                    None => {
                        let message = format!("Variable keyword arguments must be a map (was {}).", self.v.show(map));
                        return error_at(message, Marks::at(span));
                    }
                }
            }
        }
        Ok(())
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
        let mut before = "if(";
        for (condition, v) in left {
            self.v.draft_str(before);
            self.v.draft_value(condition, Form::Css, false)?;
            self.v.draft_str(": ");
            self.v.draft_value(v, Form::Css, true)?;
            before = "; ";
        }
        self.v.draft_str(")");
        Ok(V::Str(false, self.v.intern_draft(mark)))
    }

    /// A boolean if it depends on nothing in the browser. Otherwise text.
    fn condition(&mut self, kind: Condition, of: Tpl) -> R<V> {
        if kind == Condition::Text {
            return Ok(V::Str(false, self.text_as(of, As::Css)?));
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
    pub(super) fn keywords(&self, id: u32, base: usize) -> (u32, usize) {
        let decl = &self.ast.callables[id as usize];
        match decl.rest.then(|| self.run.stack[base + decl.params_len as usize].k()) {
            Some(K::List(l)) => (self.v.list_at(l).keywords, self.v.keywords_read.len()),
            _ => (NO_KEYWORDS, 0),
        }
    }

    /// Fails if a call that ends now did not look at them.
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

    /// Fills in defaults for the parameters, which are the slots since `first`.
    pub(super) fn defaults(&mut self, id: u32, first: u32, at: Span) -> R<()> {
        let decl = self.ast.callables[id as usize];
        for i in 0..decl.params_len {
            if self.local(first + i).is_undef() {
                let p = self.ast.params[(decl.params + i) as usize];
                if p.default == NONE {
                    return self.misfit(format!("Missing argument ${}.", self.parameter_name(id, p.sym)), at, id);
                }
                let v = self.stored(p.default)?;
                self.note_local(first + i, p.default);
                self.set_local(first + i, v);
            }
        }
        Ok(())
    }

    /// Runs a callable that was entered, whose parameters are the slots since
    /// `first`. `frame` says what `Run` has as `base`, `outer` and `content` for
    /// it, and `sees` what can be seen again after it.
    #[inline(always)]
    fn run_callable(&mut self, id: u32, at: Span, frame: (usize, u32, u32), first: u32, sees: Current) -> R<()> {
        let decl = self.ast.callables[id as usize];
        let before = (self.run.base, self.run.outer, self.run.content);
        (self.run.base, self.run.outer, self.run.content) = frame;
        let end = self.run.stack.len().max(frame.0 + decl.slots as usize);
        self.run.stack.resize(end, V::Undef);
        self.defaults(id, first, at)?;
        let keywords = self.keywords(id, frame.0 + first as usize);
        match self.exec(decl.body) {
            Ok(false) if decl.returns => {
                return error_at("Function finished without @return.", Marks::at(decl.span));
            }
            Ok(_) => {}
            // It has no name if it is a content block.
            Err(e) => return Err(if decl.name == 0 { e } else { self.thrown_by(e, at) }),
        }
        self.check_keywords(keywords, at, id)?;
        (self.run.base, self.run.outer, self.run.content) = before;
        self.vars.current = sees;
        self.run.frames.pop();
        Ok(())
    }

    fn include(&mut self, call: u32) -> R<()> {
        let at = call as usize;
        let mut call = self.ast.calls[at];
        if call.whose == Whose::Namespace {
            // Only looked up once: a defined member stays where it is.
            let NsRef { env, ns, .. } = self.ast.ns_refs[call.slot as usize];
            if let Used::BuiltIn(_) = self.vars.used_as(&self.v, env, ns)? {
                return self.include_built_in(&call, builtin_mixin(self.v.text(call.sym)));
            }
            call.slot = self.named(Keeper::Call(at as u32), call.slot, Kind::Mixin)?;
            call.whose = Whose::Global;
        }
        let id = self.callee(Kind::Mixin, &call)?;
        if id & MEMBER != 0 {
            return self.include_built_in(&call, (id != NONE).then_some(id & !MEMBER));
        }
        if call.content != NONE && !self.ast.callables[id as usize].has_content {
            return self.misfit("Mixin doesn't accept a content block.", call.span, id);
        }
        let runs = Member::Callable(self.ast.callables[id as usize].name);
        let (base, _) = self.bind(id, &call.args, call.span, runs)?;
        let Callable { params_len, rest, has_content, outer, .. } = self.ast.callables[id as usize];
        if params_len == 0 && !rest && !has_content && outer == NONE && self.origins.track != Track::All {
            return self.include_alone(id, base, call.span);
        }
        let mark = self.run.contents.len();
        let content = self.pass_content(call.content);
        self.run_mixin(id, base, content, call.span)?;
        self.run.contents.truncate(mark);
        Ok(())
    }

    /// Runs a mixin that gets nothing, or repeats what it printed before. Many
    /// themes are such mixins.
    fn include_alone(&mut self, id: u32, base: usize, at: Span) -> R<()> {
        if !self.run.prefix.is_empty() || self.sheet.watched() {
            return self.run_mixin(id, base, NONE, at);
        }
        match self.vars.enter_mixin(id) {
            // An error is about where the first one was written.
            Ok(printed) if !printed.is_empty() && !self.sheet.takes_declarations() => {
                self.run_mixin(id, base, NONE, at)?;
            }
            Ok(printed) => {
                self.sheet.repeat(printed);
                self.run.frames.pop();
            }
            Err(None) => self.run_mixin(id, base, NONE, at)?,
            Err(Some(call)) => {
                let before = self.sheet.lines();
                self.run_mixin(id, base, NONE, at)?;
                let printed = self.sheet.lines_since(before);
                self.vars.leave_mixin(call, printed);
            }
        }
        Ok(())
    }

    /// Makes a content block ready for the mixin that gets it. Returns its
    /// index in `Run::contents`.
    pub(super) fn pass_content(&mut self, block: u32) -> u32 {
        if block == NONE {
            return NONE;
        }
        let Run { base, content, outer, .. } = self.run;
        store(&mut self.run.contents, Content { block, base, outer: content, sees: self.vars.current, around: outer })
    }

    /// Runs a mixin that was entered, whose arguments sit at `base`.
    fn run_mixin(&mut self, id: u32, base: usize, content: u32, at: Span) -> R<()> {
        let Callable { env, outer, .. } = self.ast.callables[id as usize];
        let sees = self.vars.go_to(env);
        self.run_callable(id, at, (base, outer, content), 0, sees)?;
        self.run.stack.truncate(base);
        Ok(())
    }

    /// Runs the mixin of a reference with collected arguments.
    pub(super) fn apply(&mut self, mixin: u32, mut list: ArgList, content: u32, at: Span) -> R<()> {
        list.come_from(self.origins.of_place(at));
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
        let first = c.base + decl.slots as usize;
        self.run.stack.copy_within(base..base + count, first);
        if self.origins.on {
            self.origins.copy(base, first, count);
        }
        self.run.stack.truncate(base);
        let sees = std::mem::replace(&mut self.vars.current, c.sees);
        self.run_callable(c.block, span, (c.base, c.around, c.outer), decl.slots, sees)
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
        let sees = self.vars.go_to(env);
        self.run_callable(id, at, (base, outer, self.run.content), 0, sees)?;
        self.run.stack.truncate(base);
        self.vars.leave_function(call, self.run.ret);
        Ok(self.run.ret)
    }

    /// Evaluates the expression `e`, which is the call `id`.
    fn call(&mut self, id: u32, e: u32) -> R<V> {
        let call = &self.ast.calls[id as usize];
        let quick = call.quick;
        if quick != Quick::No && self.vars.callable(&self.v, Kind::Function, call.sym, call.slot)? == NONE {
            let at = call.args.start as usize;
            let v = self.stored(self.ast.extra[at])?;
            if quick == Quick::TypeOf {
                return Ok(V::Str(false, self.v.type_name(v)));
            }
            let key = self.stored(self.ast.extra[at + 1])?;
            let map = builtins::the_map(&self.v, v, "map")?;
            let last = &mut self.ast.last_keys[id as usize];
            if last.0 != [v, key] {
                *last = ([v, key], self.v.map_find(map, key));
            }
            let found = last.1;
            if quick == Quick::MapHasKey {
                return Ok(V::Bool(found.is_some()));
            }
            return found.map_or(Ok(V::Null), |i| self.returned(map.entries()[i].value, e));
        }
        let mut call = self.ast.calls[id as usize];
        if call.whose == Whose::Namespace {
            call.slot = self.named(Keeper::Call(id), call.slot, Kind::Function)?;
            call.whose = Whose::Global;
        }
        if call.slot == NONE {
            let name = self.text_of(call.dynamic_name)?;
            return self.plain_call(name, &call.args, e);
        }
        let f = self.callee(Kind::Function, &call)?;
        if f & (BUILTIN | PLAIN | MEMBER) == 0 {
            let at = self.ast.expr_spans[e as usize];
            let runs = Member::Callable(self.ast.callables[f as usize].name);
            let on = self.origins.enter_function();
            let (base, args) = self.bind(f, &call.args, at, runs)?;
            let result = self.run_function(f, base, args, at);
            self.origins.on = on;
            return result;
        }
        if f != NONE {
            // One of a built-in module.
            call.global = false;
            call.fresh = false;
            let index = self.index_of(f);
            let v = self.call_builtin(index, &call, id, e)?;
            return self.returned(v, e);
        }
        // Calculations and built-in functions, unless the name was defined.
        let index = call.sym.wrapping_sub(FIRST_NAME);
        let builtin = BUILTINS.get(index as usize);
        if builtin.is_none() {
            let in_block = call.whose == Whose::Block;
            let slot = if in_block { self.ast.chains[call.slot as usize].global } else { call.slot };
            self.vars.asked_in_vain(Kind::Function, slot);
        }
        let name = self.v.text(call.name);
        let calc = match builtin {
            Some(b) => b.calc,
            None if name.bytes().any(|b| b.is_ascii_uppercase()) => {
                let lower = name.to_ascii_lowercase();
                BUILTINS.iter().find(|b| b.name == lower).and_then(|b| b.calc)
            }
            None => None,
        };
        if let Some(kind) = calc {
            let v = self.calculate(kind, call.name, &call.args);
            self.pass_on(self.ast.expr_spans[e as usize])?;
            if let Some(v) = v? {
                return Ok(v);
            }
            if call.dynamic_name.len > 0 {
                // Not one of the functions of Sass.
                let name = self.text_of(call.dynamic_name)?;
                return self.plain_call(name, &call.args, e);
            }
        }
        if builtin.is_some() {
            let v = self.call_builtin(index, &call, id, e)?;
            return self.returned(v, e);
        }
        if let Some(f) = self.hosted.find(call.sym) {
            let list = self.arg_list_of(&call.args)?;
            return self.call_host(f, list, self.ast.expr_spans[e as usize]);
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
    pub(super) fn defined_in_block(&mut self, member: Kind, chain: u32, global: u32) -> R<Option<u32>> {
        let slots = self.ast.parts(self.ast.chains[chain as usize].slots);
        let mut found = slots.iter().filter_map(|&slot| match self.run.stack[self.place_of(slot & !FOREIGN)].k() {
            K::Func(id) => Some((id, slot)),
            _ => None,
        });
        let Some((id, slot)) = found.next() else { return Ok(None) };
        if slot & FOREIGN != 0 && (found.any(|f| f.1 != slot) || self.vars.defined(member, global)) {
            return unsupported("a function or mixin that an import in a block defines again");
        }
        Ok(Some(id))
    }

    /// Whether an expression calls a function of the stylesheet.
    fn is_own_call(&mut self, e: u32) -> R<bool> {
        let Expr::Call(call) = self.ast.exprs[e as usize] else { return Ok(false) };
        let call = self.ast.calls[call as usize];
        Ok(self.callee(Kind::Function, &call)? != NONE)
    }

    /// The slot of `ns.name`, which has this number. `by` may keep it.
    fn named(&mut self, by: Keeper, number: u32, member: Kind) -> R<u32> {
        let name = self.ast.ns_refs[number as usize];
        let slot = self.vars.named(&self.v, name, member)?;
        if self.vars.keeps(by, number, name, member, slot) {
            match by {
                Keeper::Expr(e) => self.ast.exprs[e as usize] = Expr::Global(slot),
                Keeper::Call(id) => {
                    let call = &mut self.ast.calls[id as usize];
                    (call.whose, call.slot) = (Whose::Global, slot);
                }
            }
        }
        Ok(slot)
    }

    // ---- built-in functions ---------------------------------------------

    #[inline(always)]
    fn run_builtin(&mut self, b: &Builtin, values: &[V], at: Span) -> R<V> {
        match b.does {
            Does::Compute(f) => f(&mut self.v, values),
            Does::Vary(f) => {
                self.vars.varies();
                f(&mut self.v, values)
            }
            Does::Ask(ask) => self.answer(ask, values, at),
            Does::Nothing => unsupported(format!("{}()", b.name)),
        }
    }

    /// Calls a built-in function. The expression `e` is the call `id`.
    fn call_builtin(&mut self, index: u32, call: &Call, id: u32, e: u32) -> R<V> {
        let b = &BUILTINS[index as usize];
        let args = &call.args;
        let count = args.len as usize;
        let at = self.ast.expr_spans[e as usize];
        let named = (args.named as usize..(args.named + args.named_len * 2) as usize).step_by(2);
        let Some(places) = simple_places(b, args, named.clone().map(|i| self.v.text(self.ast.extra[i]))) else {
            let list = self.arg_list_of(args)?;
            self.run.caller = id;
            return self.call_builtin_list(index, list, at, call.global, call.fresh);
        };
        let mut values = [V::Undef; MOST_PLACES];
        for i in 0..count {
            values[i] = self.stored(self.ast.extra[args.start as usize + i])?;
        }
        for (i, place) in named.clone().zip(places) {
            values[place] = self.stored(self.ast.extra[i + 1])?;
        }
        let result = if count > b.params.len() && !b.rest || count < b.min {
            misfit(b)
        } else {
            self.run.caller = id;
            self.v.global = call.global;
            if call.fresh {
                let names: Vec<u32> = named.clone().map(|i| self.ast.extra[i]).collect();
                self.first_call(id, b, count, &names, at)?;
            }
            let result = self.run_builtin(b, &values[..b.params.len().max(count)], at);
            self.pass_on(at)?;
            result
        };
        result.map_err(|error| {
            let names: Vec<u32> = named.map(|i| self.ast.extra[i]).collect();
            self.builtin_failed(error, b, count, &names, at)
        })
    }

    /// The same with collected arguments. `global` if it goes by its global
    /// name, and `fresh` if that may not have been warned about.
    fn call_builtin_list(&mut self, index: u32, list: ArgList, at: Span, global: bool, fresh: bool) -> R<V> {
        let b = &BUILTINS[index as usize];
        if b.name == "call" {
            return self.call_by_reference(b, list, at, fresh);
        }
        let count = list.pos.len();
        let names: Vec<u32> = list.named.iter().map(|n| n.0).collect();
        let result = place(&self.v, b, list).and_then(|values| {
            self.v.global = global;
            if fresh {
                self.say_global(b, count, &names, at)?;
            }
            self.run_builtin(b, &values, at)
        });
        self.pass_on(at)?;
        // Dart Sass runs the function before it looks at names it has no use for.
        let result = match result {
            Ok(_) if b.rest && self.has_leftover(b, count, &names) => misfit(b),
            result => result,
        };
        result.map_err(|e| self.builtin_failed(e, b, count, &names, at))
    }

    /// A function Sass does not know, passed through as CSS.
    fn plain_call(&mut self, name: u32, args: &Args, e: u32) -> R<V> {
        let mark = self.v.draft();
        self.append_call(name, args).map_err(|error| not_plain(error, self.ast.expr_spans[e as usize]))?;
        Ok(V::Str(false, self.v.intern_draft(mark)))
    }

    fn append_call(&mut self, name: u32, args: &Args) -> R<()> {
        if args.named_len > 0 || args.keyword_rest != NONE {
            return error("Plain CSS functions don't support keyword arguments.");
        }
        self.v.draft_text(name);
        self.v.draft_str("(");
        for i in 0..args.len {
            if i > 0 {
                self.v.draft_str(", ");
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
                self.v.draft_str(", ");
            }
            self.print(rest, true, args.rest)?;
        }
        self.v.draft_str(")");
        Ok(())
    }

    /// The place in `BUILTINS` of a global function or one of a built-in module.
    fn index_of(&mut self, f: u32) -> u32 {
        if f & BUILTIN != 0 { f & !BUILTIN } else { self.v.intern_static(behaves_as(f & !MEMBER)) - FIRST_NAME }
    }

    /// Calls a function value with collected arguments.
    pub(super) fn call_value(&mut self, f: u32, list: ArgList, at: Span) -> R<V> {
        if f & BUILTIN != 0 || f & (PLAIN | MEMBER) == MEMBER {
            let (index, global) = (self.index_of(f), f & BUILTIN != 0);
            let v = self.call_builtin_list(index, list, at, global, global)?;
            return self.plain_at(v, at);
        }
        if f & PLAIN != 0 {
            if !list.named.is_empty() {
                return error("Plain CSS functions don't support keyword arguments.");
            }
            let mut buf = self.v.text(f & !PLAIN).to_owned() + "(";
            // Dart Sass writes the arguments as a single list.
            let all = self.v.arg_list(&list.pos, list.sep.unwrap_or(Sep::Comma), false, NO_KEYWORDS);
            self.v.write(&mut buf, all, Form::Css, true).map_err(|e| not_plain(e, at))?;
            return Ok(self.v.str(false, &(buf + ")")));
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

    /// The value of a global, which `as *` may supply. Undef if none does.
    fn variable(&mut self, slot: u32) -> R<V> {
        self.vars.variable(&self.v, slot)
    }

    // ---- calculations ---------------------------------------------------

    /// Evaluates the call of a calculation, or returns `None` if the Sass
    /// function of the same name applies instead.
    fn calculate(&mut self, kind: CalcKind, name: u32, args: &Args) -> R<Option<V>> {
        let simple = args.named_len == 0 && args.rest == NONE;
        if kind == CalcKind::Abs && simple && args.len == 1 && !self.run.keep_calculations {
            // A number in a variable, by far the commonest argument.
            if let Expr::Local(slot) = self.ast.exprs[self.ast.extra[args.start as usize] as usize] {
                if let K::Num(unit, n) = self.local(slot).k() {
                    if unit != PERCENT {
                        return Ok(Some(V::Num(unit, n.abs())));
                    }
                }
            }
        }
        if kind.legacy() {
            let safe =
                simple && (args.start..args.start + args.len).all(|i| self.calc_safe(self.ast.extra[i as usize]));
            if !safe {
                return Ok(None);
            }
        } else if !simple {
            let what = if args.named_len > 0 { "Keyword" } else { "Rest" };
            return error(format!("{what} arguments can't be used with calculations."));
        }
        kind.check_count(args.len as usize)?;
        let legacy = if kind.legacy() { name } else { NONE };
        let mut values = Vec::with_capacity(args.len as usize);
        for i in 0..args.len {
            let v = self.calc_operand(self.ast.extra[(args.start + i) as usize], legacy)?;
            let whole = kind == CalcKind::Pow || self.run.keep_calculations;
            values.push(if whole { v } else { self.v.calc_simplify(v)? });
        }
        if self.run.keep_calculations {
            return Ok(Some(self.v.new_calc(name, &values)));
        }
        self.v.calculate(kind, name, &values).map(Some).map_err(|e| self.calculation_failed(e, args, &values))
    }

    /// Whether an expression could be part of a calculation.
    fn calc_safe(&self, e: u32) -> bool {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => match self.ast.lits[l as usize].k() {
                K::Str(quoted, _) => !quoted,
                k => matches!(k, K::Num(..)),
            },
            Expr::Text(quoted, _) => !quoted,
            Expr::Local(_)
            | Expr::Sight(_)
            | Expr::Global(_)
            | Expr::NsVar(_)
            | Expr::Call(_)
            | Expr::If(_)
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
        let at = self.ast.expr_spans[e as usize];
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
            Expr::Bin(Op::Add | Op::Sub | Op::Mul | Op::Div, a, b) | Expr::Div(a, b) | Expr::Slash(a, b) => {
                if self.ast.tight.contains(&e) {
                    let message = "\"+\" and \"-\" must be surrounded by whitespace in calculations.";
                    return error_at(message, Marks::at(self.operator_of(e)));
                }
                let op = if let Expr::Bin(op, ..) = self.ast.exprs[e as usize] { op } else { Op::Div };
                let a = self.calc_operand(a, legacy)?;
                let b = self.calc_operand(b, legacy)?;
                if self.run.keep_calculations {
                    return Ok(self.v.calc_operation(calc_symbol(op), a, b));
                }
                let result = self.v.calc_operate(op, a, b, legacy);
                self.pass_on(at)?;
                return result.map_err(|error| located(error, at));
            }
            Expr::Lit(l) => match self.ast.lits[l as usize].k() {
                K::Str(false, id) => match self.v.text(id).to_ascii_lowercase().as_str() {
                    "pi" => V::Num(0, std::f64::consts::PI),
                    "e" => V::Num(0, std::f64::consts::E),
                    "infinity" => V::Num(0, f64::INFINITY),
                    "-infinity" => V::Num(0, f64::NEG_INFINITY),
                    "nan" => V::Num(0, f64::NAN),
                    _ => V::Str(false, id),
                },
                K::Num(..) => return Ok(self.ast.lits[l as usize]),
                _ => return error_at("This expression can't be used in a calculation.", Marks::at(at)),
            },
            Expr::Local(_)
            | Expr::Sight(_)
            | Expr::Global(_)
            | Expr::NsVar(_)
            | Expr::Call(_)
            | Expr::If(_)
            | Expr::Text(false, _) => self.expr(e)?,
            Expr::List(l)
                if matches!(self.ast.lists[l as usize], ListExpr { sep: Sep::Space, brackets: false, .. }) =>
            {
                return self.calc_list(l, legacy);
            }
            Expr::Bin(..) => {
                // At the operator.
                return error_at("This operation can't be used in a calculation.", Marks::at(self.operator_of(e)));
            }
            _ => return error_at("This expression can't be used in a calculation.", Marks::at(at)),
        };
        let v = self.v.unslash(v);
        match v.k() {
            K::Num(..) | K::Calc(_) | K::Str(false, _) | K::CalcOp(_) => Ok(v),
            _ => error_at(format!("Value {} can't be used in a calculation.", self.v.show(v)), Marks::at(at)),
        }
    }

    /// Values next to each other, which must be text or be next to text.
    fn calc_list(&mut self, l: u32, legacy: u32) -> R<V> {
        let l = self.ast.lists[l as usize];
        let items = self.ast.extra[l.start as usize..][..l.len as usize].to_vec();
        let values = items.iter().map(|&e| self.calc_operand(e, legacy)).collect::<R<Vec<V>>>()?;
        let is_text = |v: V| matches!(v.k(), K::Str(..));
        if let Some(i) = (1..values.len()).find(|&i| !is_text(values[i - 1]) && !is_text(values[i])) {
            let at = self.ast.outer_span(items[i]);
            if matches!(self.ast.exprs[items[i] as usize], Expr::Lit(l) if matches!(self.ast.lits[l as usize].k(), K::Num(_, n) if n < 0.0))
            {
                let message = "\"+\" and \"-\" must be surrounded by whitespace in calculations.";
                return error_at(message, Marks::at(Span(at.0, at.0)));
            }
            return error_at("Missing math operator.", Marks::at(Span(self.ast.outer_span(items[i - 1]).0, at.1)));
        }
        let mut text = String::new();
        for (i, (&v, &e)) in values.iter().zip(&items).enumerate() {
            if i > 0 {
                text.push(' ');
            }
            let parens = matches!(v.k(), K::CalcOp(_)) && matches!(self.ast.exprs[e as usize], Expr::Paren(_));
            self.v.write_parens(&mut text, v, parens, Form::Inspect)?;
        }
        Ok(self.v.str(false, &text))
    }

    fn not_css(&self, e: u32) -> R<V> {
        if let Expr::Paren(_) = self.ast.exprs[e as usize] {
            return error_at("Parentheses aren't allowed in plain CSS.", Marks::at(self.ast.expr_spans[e as usize]));
        }
        error_at("Operators aren't allowed in plain CSS.", Marks::at(self.operator_of(e)))
    }

    /// Where the operator of a binary operation is.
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
            Expr::Local(slot) => Ok(self.local(slot)),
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
            Expr::Local(slot) => defined(self.local(slot)),
            Expr::Global(slot) => {
                let v = self.variable(slot)?;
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
                self.stored(e)
            }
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
            Expr::Text(quoted, t) => {
                let keep = std::mem::replace(&mut self.run.keep_calculations, false);
                let text = self.text_as(t, As::Raw);
                self.run.keep_calculations = keep;
                Ok(V::Str(quoted, text?))
            }
            Expr::List(l) => {
                let l = self.ast.lists[l as usize];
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
            Expr::Div(a, b) | Expr::Slash(a, b) => {
                let left = self.operand(a)?;
                let right = self.operand(b)?;
                let v = self.v.binary(Op::Div, left, right)?;
                let (K::Num(..), K::Num(..), K::Num(unit, n)) =
                    (self.v.unslash(left).k(), self.v.unslash(right).k(), v.k())
                else {
                    return Ok(v);
                };
                let divides = matches!(self.ast.exprs[e as usize], Expr::Div(..))
                    || self.ast.own_calculation && (self.is_own_call(a)? || self.is_own_call(b)?);
                if divides {
                    self.ast.exprs[e as usize] = Expr::Div(a, b);
                    self.say_division(e)?;
                    return Ok(v);
                }
                Ok(self.v.slash(SlashNum { unit, n, left, right }))
            }
            Expr::Paren(a) => self.operand(a),
            Expr::NotCss(a) => self.not_css(a),
            Expr::Sign(sign, a) => {
                let v = self.expr(a)?;
                let v = self.v.unslash(v);
                match (sign, v.k()) {
                    (b'-', K::Num(u, n)) => Ok(V::Num(u, -n)),
                    (b'+', K::Num(..)) => Ok(v),
                    _ => self.v.prefixed(sign, v),
                }
            }
            Expr::Parent => {
                self.vars.impure();
                Ok(self.sheet.parent_selector(&mut self.v))
            }
            Expr::Css(a) => {
                let v = self.supports_value(a)?;
                let mark = self.v.draft();
                self.v.draft_value(v, Form::Css, true)?;
                Ok(V::Str(false, self.v.intern_draft(mark)))
            }
            Expr::NsVar(r) => {
                let slot = self.named(Keeper::Expr(e), r, Kind::Var)?;
                Ok(self.vars.read(slot))
            }
        }
    }

    /// A part of the condition of `@supports`.
    fn supports_value(&mut self, e: u32) -> R<V> {
        if let Expr::Lit(l) = self.ast.exprs[e as usize] {
            return Ok(self.ast.lits[l as usize]);
        }
        self.run.keep_calculations = true;
        self.vars.forget_results();
        let v = self.expr(e);
        self.vars.forget_results();
        self.run.keep_calculations = false;
        v
    }

    /// The value of an expression that is stored or passed on.
    #[inline(always)]
    fn stored(&mut self, e: u32) -> R<V> {
        let v = self.operand(e)?;
        self.plain(v, e)
    }

    /// A value that is stored or passed on, which ends any slash that still
    /// separates two numbers. It is that of the expression `e`.
    #[inline(always)]
    fn plain(&mut self, v: V, e: u32) -> R<V> {
        if let K::Slash(_) = v.k() { self.end_slash(v, e) } else { Ok(v) }
    }

    #[cold]
    fn end_slash(&mut self, slash: V, e: u32) -> R<V> {
        let at = self.ast.outer_span(e);
        self.say_slash(slash, at, at)
    }

    /// The same for what the call `e` returns.
    #[inline(always)]
    fn returned(&mut self, v: V, e: u32) -> R<V> {
        self.plain_at(v, self.ast.expr_spans[e as usize])
    }

    fn plain_at(&mut self, v: V, at: Span) -> R<V> {
        if let K::Slash(_) = v.k() { self.say_slash(v, at, at) } else { Ok(v) }
    }
}

/// Labels an error about an argument of a function Sass does not know, which was
/// called at `span`.
fn not_plain(mut error: Box<Error>, span: Span) -> Box<Error> {
    if !error.message.ends_with("isn't a valid CSS value.") {
        return located(error, span);
    }
    let marks = error.marks.get_or_insert_with(|| Marks::at(span));
    marks.label = Some("value".to_owned());
    marks.others = vec![(Place::Source(span), "unknown function treated as plain CSS".to_owned())];
    error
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
        return format!("{} ", lines[0].trim_end_matches([' ', '\t', '\r', '\x0c']));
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
