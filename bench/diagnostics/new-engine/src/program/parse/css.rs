//! What is different in plain CSS (`.css`): most of Sass is an error there, and
//! a name never means anything of Sass.

use super::Parser;
use super::expr::{Text, Within};
use crate::program::ast::*;
use crate::values::builtins::BUILTINS;
use crate::values::*;

impl<'a> Parser<'_, 'a> {
    /// An operation or parentheses, which are only allowed in calculations.
    pub(super) fn not_css(&mut self, e: u32) -> u32 {
        let span = self.ast.expr_spans[e as usize];
        let e = self.push(Expr::NotCss(e));
        self.ast.expr_spans[e as usize] = span;
        e
    }

    pub(super) fn css_parentheses(&mut self) -> R<u32> {
        let start = self.at;
        self.at += 1;
        self.ws()?;
        let inside = self.space_expression()?;
        self.ws()?;
        self.expect(b')')?;
        let e = self.push(Expr::Paren(inside));
        self.is_at(e, start, self.at);
        Ok(self.not_css(e))
    }

    /// A word or a call.
    pub(super) fn css_word(&mut self) -> R<u32> {
        let start = self.at;
        let name = self.interp_ident(true)?;
        let id = self.ast.parts(name)[0];
        let text = self.v.text(id);
        let lower = text.to_ascii_lowercase();
        if self.peek() == b':' && unvendor(&lower) == "progid" {
            return self.raw_function(&lower, start);
        }
        if self.peek() == b'.' {
            self.namespaced(id, start)?;
            return self.err_from("Module namespaces aren't allowed in plain CSS.", start);
        }
        if self.peek() != b'(' {
            if text == "\u{fffd}" {
                return Ok(self.zero(start));
            }
            return Ok(self.lit(V::Str(false, id)));
        }
        if let Some(e) = self.special_function(&lower, start)? {
            return Ok(e);
        }
        if lower == "if" {
            return self.if_branches();
        }
        let calculation = BUILTINS.iter().find(|b| b.calc.is_some() && b.name == lower);
        let was_calc = std::mem::replace(&mut self.in_calc, calculation.is_some());
        let args = self.css_arguments(lower == "var")?;
        self.in_calc = was_calc;
        if is_forbidden(text) {
            return self.err_from("This function isn't allowed in plain CSS.", start);
        }
        Ok(match calculation {
            Some(b) => {
                let sym = self.v.intern_static(b.name);
                let slot = self.no_function();
                let call = self.push_call(Call { dynamic_name: name, ..self.call_to(id, sym, slot, args) });
                self.push(Expr::Call(call))
            }
            None => self.css_call(name, args),
        })
    }

    fn css_arguments(&mut self, var: bool) -> R<Args> {
        self.at += 1;
        let mut items = self.vec();
        while items.is_empty() && self.peek() != b')' || !items.is_empty() && self.peek() == b',' {
            self.at += usize::from(!items.is_empty());
            self.ws()?;
            if var && items.len() == 1 && self.peek() == b')' {
                items.push(self.word_literal(""));
                break;
            }
            items.push(self.space_list(Within::Argument)?);
            self.ws()?;
        }
        self.expect(b')')?;
        let t = self.tpl_of(items);
        Ok(Args { start: t.start, len: t.len, ..NO_ARGS })
    }

    /// Fails on at-rules of Sass. Reads `@import`, and all others that mean
    /// nothing here. Returns whether it did.
    pub(super) fn css_at_rule(&mut self, name: &str, rule: usize) -> R<bool> {
        self.ws()?;
        match name {
            "at-root" | "content" | "debug" | "each" | "error" | "extend" | "for" | "function" | "if" | "include"
            | "mixin" | "return" | "warn" | "while"
                if name != "function" || !self.s[self.at..].starts_with(b"--") =>
            {
                self.raw_text(Text::Any)?;
                self.err_from("This at-rule isn't allowed in plain CSS.", rule)
            }
            "import" => self.css_import().map(|_| true),
            "media" | "supports" | "-moz-document" | "charset" => Ok(false),
            _ => {
                let text = self.v.intern(&format!("@{name}"));
                let text = self.tpl(&[text]);
                self.unknown_at_rule(text, rule).map(|_| true)
            }
        }
    }

    fn css_import(&mut self) -> R<()> {
        let start = self.at;
        let url = if self.letter_at(0, "u") {
            let url = self.url()?;
            let string = |e: u32| matches!(self.ast.exprs[e as usize], Expr::Lit(l) if matches!(self.ast.lits[l as usize].k(), K::Str(..)));
            if let Expr::Call(call) = self.ast.exprs[(url & !EXPR) as usize] {
                let args = self.ast.calls[call as usize].args;
                if args.len != 1
                    || args.named_len > 0
                    || args.rest != NONE
                    || !string(self.ast.extra[args.start as usize])
                {
                    return self.err_from("Unsupported plain CSS import.", start);
                }
            }
            url
        } else if matches!(self.peek(), b'"' | b'\'') {
            let string = self.string()?;
            self.push(Expr::Css(string)) | EXPR
        } else {
            return self.err("Expected string.");
        };
        let mut parts = self.vec();
        parts.push(url);
        self.ws()?;
        self.import_modifiers(&mut parts)?;
        let text = self.tpl_of(parts);
        self.add(Stmt::CssImport(text, self.span(start, self.at)), start);
        self.end_of("@import rule")
    }

    /// The slot of a function that no stylesheet can define.
    pub(super) fn no_function(&mut self) -> u32 {
        self.vars.slot(0, crate::vars::Member::Function, PERCENT)
    }
}

/// Whether a function of this name is one of Sass that CSS has not.
fn is_forbidden(name: &str) -> bool {
    let of_css = matches!(
        name,
        "alpha"
            | "color"
            | "grayscale"
            | "hsl"
            | "hsla"
            | "hwb"
            | "invert"
            | "lab"
            | "lch"
            | "oklab"
            | "oklch"
            | "opacity"
            | "rgb"
            | "rgba"
            | "saturate"
    );
    // Dart Sass overlooks those that ask about the program.
    let overlooked = matches!(name, "call" | "get-function" | "get-mixin")
        || name.starts_with("module-")
        || name.ends_with("-exists") && name != "feature-exists";
    !of_css && !overlooked && BUILTINS.iter().any(|b| b.calc.is_none() && b.name == name)
}
