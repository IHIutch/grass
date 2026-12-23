//! The mixins of `sass:meta`.

use super::call::ArgList;
use super::eval::*;
use crate::program::*;
use crate::values::builtins::{string, the_map};
use crate::values::deprecated::Deprecation;
use crate::values::sass_modules::{builtin_mixin, builtin_module};
use crate::values::signatures;
use crate::values::*;
use crate::vars::{Config, Given};

impl<'a> Engine<'a> {
    /// Runs the `@include` of a mixin that is not the stylesheet's own.
    /// `module` is the built-in one that its namespace stands for, if it has
    /// one.
    #[cold]
    #[inline(never)]
    pub(super) fn include_built_in(&mut self, call: &Call, module: Option<&'static str>) -> R<()> {
        let name = self.v.text(call.sym);
        let known = match module {
            Some(module) => builtin_mixin(module, name).is_some(),
            None => self.vars.star_built_in(call.env, |m| builtin_mixin(m, name)).is_some(),
        };
        if !known {
            return error("Undefined mixin.");
        }
        let list = self.arg_list_of(&call.args)?;
        let mark = self.run.contents.len();
        let content = self.pass_content(call.content);
        self.run_built_in_mixin(name, list, content, call.span)?;
        self.run.contents.truncate(mark);
        Ok(())
    }

    /// Runs `load-css()` or `apply()` with collected arguments.
    pub(super) fn run_built_in_mixin(&mut self, name: &str, mut list: ArgList, content: u32, at: Span) -> R<()> {
        if name == "css" {
            return unsupported("meta.css()");
        }
        let names: Vec<&str> = list.named.iter().map(|n| self.v.text(n.0)).collect();
        let (whole, misfit) = signatures::mixin_misfit(name, list.pos.len(), &names);
        let declaration = || {
            let text = format!("@mixin {whole} {{");
            let place = Place::Text { name: Some("sass:meta"), text, start: 7, end: 7 + whole.len() };
            Marks::with(at, "invocation", vec![(place, "declaration".to_owned())])
        };
        if content != NONE && name != "apply" {
            return error_at("Mixin doesn't accept a content block.", declaration());
        }
        if let Some(misfit) = misfit {
            return error_at(misfit.message, if misfit.declaration.is_some() { declaration() } else { Marks::at(at) });
        }
        if name == "apply" {
            let mixin = if list.pos.is_empty() {
                let at = list.named.iter().position(|n| self.v.text(n.0) == "mixin");
                list.named.remove(at.expect("it is given")).1
            } else {
                list.origins.remove(0);
                list.pos.remove(0)
            };
            let K::Mixin(mixin) = mixin.k() else {
                return error(format!("$mixin: {} is not a mixin reference.", self.v.show(mixin)));
            };
            return self.apply(mixin, list, content, at);
        }
        let of = |i: usize, name: &str| {
            let named = || list.named.iter().find(|n| self.v.text(n.0) == name).map(|n| n.1);
            list.pos.get(i).copied().or_else(named)
        };
        let (url, with) = (of(0, "url").unwrap_or(V::Null), of(1, "with").unwrap_or(V::Null));
        self.load_css(url, with, at)
    }

    fn load_css(&mut self, url: V, with: V, at: Span) -> R<()> {
        let (_, url) = string(&self.v, url, "url")?;
        let configured = !matches!(with.k(), K::Null);
        let mut values: Vec<Given> = Vec::new();
        if configured {
            let origin = if self.origins.on { self.origins.of_place(at) } else { NONE };
            for entry in the_map(&self.v, with, "with")?.entries() {
                let (_, key) = string(&self.v, entry.key, "with key")?;
                let sym = self.v.meta_name(entry.key, "load-css", "meta.load-css(..., $with: (%s: ...))");
                self.pass_on(at);
                let name = self.v.text(key);
                let Some(sym) = sym else {
                    return error(format!("${name} was not declared with !default in the @used module."));
                };
                if values.iter().any(|given| given.sym == sym) {
                    return error(format!("The variable ${name} was configured twice."));
                }
                if name.starts_with(['-', '_']) && !values.iter().any(|given| self.v.text(given.sym).starts_with('-')) {
                    let text = format!(
                        "Configuring private variables (such as ${name}) is deprecated.\nThis will be an error in \
                         Dart Sass 2.0.0."
                    );
                    self.v.said.push((Some(Deprecation::WithPrivate), text));
                    self.pass_on(at);
                }
                let value = self.v.unslash(entry.value);
                values.push(Given { sym, value, at, origin });
            }
        }
        let text = self.v.text(url);
        if text.strip_prefix("sass:").and_then(builtin_module).is_some() {
            if configured {
                return error(format!("Built-in module {text} can't be configured."));
            }
            return Ok(());
        }
        let config = if configured { self.vars.configure(values, at) } else { Config::default() };
        self.enter(at, Member::LoadCss)?;
        // The module knows nothing about where it is loaded.
        let from = self.files.sources.find(at.0).0;
        let prefix = std::mem::take(&mut self.run.prefix);
        let content = std::mem::replace(&mut self.run.content, NONE);
        let (module, left, _) = self.load(from, url, config, true)?;
        (self.run.prefix, self.run.content) = (prefix, content);
        if !self.run.prefix.is_empty() && !self.sheet.is_empty_module(module) {
            return unsupported("load-css() within nested declarations");
        }
        self.sheet.print_module(&mut self.v, module).map_err(|e| self.at_load(e))?;
        self.run.frames.pop();
        match left.unused() {
            Some(sym) => error(format!("${} was not declared with !default in the @used module.", self.v.text(sym))),
            None => Ok(()),
        }
    }
}
