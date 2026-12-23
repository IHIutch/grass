//! What Dart Sass warns about because a later version will not do it. This
//! holds the kinds, and what built-in functions say about their arguments.
//! They leave it in `Values::said` for the engine, which knows who called.

use super::number::*;
use super::base::*;
use super::sass_modules;
use super::text::{identifier, resolved};
use super::value::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Deprecation {
    AbsPercent,
    AdjacentCompounds,
    BogusCombinators,
    CallString,
    ColorFunctions,
    ColorModuleCompat,
    ColorOpacity,
    DuplicateVarFlags,
    Elseif,
    FeatureExists,
    FunctionUnits,
    GlobalBuiltin,
    IfFunction,
    Import,
    MetaEscape,
    MisplacedRest,
    MozDocument,
    FunctionName,
    NewGlobal,
    SlashDiv,
    StrictUnary,
    WithPrivate,
}

impl Deprecation {
    pub const COUNT: usize = Deprecation::WithPrivate as usize + 1;

    pub fn name(self) -> &'static str {
        match self {
            Deprecation::AbsPercent => "abs-percent",
            Deprecation::AdjacentCompounds => "adjacent-compounds",
            Deprecation::BogusCombinators => "bogus-combinators",
            Deprecation::CallString => "call-string",
            Deprecation::ColorFunctions => "color-functions",
            Deprecation::ColorModuleCompat => "color-module-compat",
            Deprecation::ColorOpacity => "color-opacity",
            Deprecation::DuplicateVarFlags => "duplicate-var-flags",
            Deprecation::Elseif => "elseif",
            Deprecation::FeatureExists => "feature-exists",
            Deprecation::FunctionUnits => "function-units",
            Deprecation::GlobalBuiltin => "global-builtin",
            Deprecation::IfFunction => "if-function",
            Deprecation::Import => "import",
            Deprecation::MetaEscape => "meta-escape",
            Deprecation::MisplacedRest => "misplaced-rest",
            Deprecation::MozDocument => "moz-document",
            Deprecation::FunctionName => "function-name",
            Deprecation::NewGlobal => "new-global",
            Deprecation::SlashDiv => "slash-div",
            Deprecation::StrictUnary => "strict-unary",
            Deprecation::WithPrivate => "with-private",
        }
    }
}

/// Where the global function of that name lives now, if every call of it is
/// deprecated: the module and the name there.
pub fn successor(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        // These warn only about some arguments, by themselves or not at all.
        "abs" | "alpha" | "grayscale" | "invert" | "opacity" | "saturate" | "ie-hex-str" => None,
        "adjust-hue" | "lighten" | "darken" | "desaturate" | "opacify" | "fade-in" | "transparentize" | "fade-out" => {
            Some(("color", "adjust"))
        }
        "min" => Some(("math", "min")),
        "max" => Some(("math", "max")),
        "round" => Some(("math", "round")),
        _ => sass_modules::member_like(name),
    }
}

pub fn use_instead(module: &str, name: &str) -> String {
    format!(
        "Global built-in functions are deprecated and will be removed in Dart Sass 3.0.0.\nUse {module}.{name} \
         instead.\n\nMore info and automated migrator: https://sass-lang.com/d/import"
    )
}

/// Two selectors have no white space between them. `apart` has it.
pub fn adjacent_compounds(apart: &str) -> (Option<Deprecation>, String) {
    let text = format!(
        "Adjacent compound selectors must be separated by whitespace. This will be an error in Dart Sass 2.0.0. \
         Suggestion:\n\n{apart}\n\nMore info: https://sass-lang.com/d/adjacent-compounds"
    );
    (Some(Deprecation::AdjacentCompounds), text)
}

fn css_number(n: f64) -> String {
    let mut out = Vec::new();
    write_f64(&mut out, n);
    String::from_utf8(out).unwrap()
}

impl Values<'_> {
    fn say(&mut self, kind: impl Into<Option<Deprecation>>, text: String) {
        self.said.push((kind.into(), text));
    }

    /// A built-in function whose global form is deprecated for some arguments
    /// got such arguments.
    pub fn say_global(&mut self, module: &str, name: &str) {
        if self.tell && self.global {
            self.say(Deprecation::GlobalBuiltin, use_instead(module, name));
        }
    }

    pub fn say_feature_exists(&mut self) {
        if self.tell {
            let text = "The feature-exists() function is deprecated.\n\nMore info: https://sass-lang.com/d/feature-exists";
            self.say(Deprecation::FeatureExists, text.to_owned());
        }
    }

    /// `call()` got the name `v`.
    pub fn say_call_string(&mut self, v: V) {
        if self.tell {
            let text = format!(
                "Passing a string to call() is deprecated and will be illegal in Dart Sass 2.0.0.\n\nRecommendation: \
                 call(get-function({}))",
                self.show(v)
            );
            self.say(Deprecation::CallString, text);
        }
    }

    /// `math.div()` got something other than numbers.
    pub fn say_no_numbers(&mut self) {
        if self.tell {
            let text = "math.div() will only support number arguments in a future release.\nUse list.slash() instead \
                        for a slash separator.";
            self.say(None, text.to_owned());
        }
    }

    /// `random()` got a number with this unit, which it leaves out.
    pub fn say_random_unit(&mut self, limit: V, unit: u32) {
        let (limit, unit) = (self.show(limit), self.unit_string(unit));
        let scalar = format!("math.random(math.div($limit, 1{unit}))");
        let text = format!(
            "math.random() will no longer ignore $limit units ({limit}) in a future release.\n\nRecommendation: \
             {scalar} * 1{unit}\n\nTo preserve current behavior: {scalar}\n\nMore info: \
             https://sass-lang.com/d/function-units"
        );
        self.say(Deprecation::FunctionUnits, text);
    }

    /// A selector passed as `$name` has combinators in wrong places.
    pub fn say_bogus_argument(&mut self, name: &str, selector: &str) {
        if !self.tell {
            return;
        }
        let text = format!(
            "${name}: {selector} is not valid CSS.\nThis will be an error in Dart Sass 2.0.0.\n\nMore info: \
             https://sass-lang.com/d/bogus-combinators"
        );
        self.say(Deprecation::BogusCombinators, text);
    }

    /// What to write to keep how a number was understood, whatever its unit.
    fn unit_suggestion(&self, unit: u32, name: &str, becomes: &str) -> String {
        let ComplexUnit { num: over, den: under } = self.unit_parts(unit);
        let mut out = format!("${name}");
        under.iter().for_each(|u| out.push_str(&format!(" * 1{}", self.text(*u))));
        over.iter().for_each(|u| out.push_str(&format!(" / 1{}", self.text(*u))));
        out.push_str(becomes);
        if over.is_empty() { out } else { format!("calc({out})") }
    }

    fn say_units(&mut self, v: V, name: &str, problem: String, becomes: &str, more: &str) {
        let K::Num(unit, _) = self.unslash(v).k() else { return };
        let instead = self.unit_suggestion(unit, name, becomes);
        let text = format!(
            "${name}: Passing {problem} is deprecated.\n\nTo preserve current behavior: {instead}\n\n{more} \
             https://sass-lang.com/d/function-units"
        );
        self.say(Deprecation::FunctionUnits, text);
    }

    /// The name that the text `id` writes the way every name can be written.
    pub fn usual_name(&mut self, id: u32) -> Option<u32> {
        let text = self.text(id);
        let name = resolved(text)?;
        (identifier(&name)? == text).then(|| self.symbol_of(id))
    }

    /// The name that `v` stands for in a function of `sass:meta`, or None if it
    /// is not written the way every name can be. `call` shows what to write
    /// instead, with `%s` for the name.
    pub fn meta_name(&mut self, v: V, function: &str, call: &str) -> Option<u32> {
        let K::Str(quoted, id) = v.k() else { return None };
        let text = self.text(id);
        if text.bytes().all(is_name) && text.is_ascii() && text.bytes().next().is_some_and(is_name_start) {
            return Some(self.symbol_of(id));
        }
        let name = resolved(text);
        let usual = name.as_deref().and_then(identifier);
        let same = usual.as_deref() == Some(text);
        let shown = self.show(v);
        let more = "More info: https://sass-lang.com/d/meta-escape";
        let warning = if quoted && name.is_some() && !text.contains('\\') || !quoted && same {
            None
        } else if quoted {
            Some(match identifier(text) {
                Some(name) => format!(
                    "meta.{function}() will interpret the\nquoted string {shown} as the semantic value of an \
                     identifier\nin Dart Sass 3.0.0. For forwards-compatibility, use an unquoted string \
                     instead:\n\nSuggestion: {})\n\n{more}",
                    call.replace("%s", &name)
                ),
                None => format!(
                    "meta.{function}() will throw an error for\nthe string {shown} in Dart Sass 3.0.0 because it \
                     can't represent\nthe value of a valid CSS identifier.\n\n{more}"
                ),
            })
        } else {
            Some(match &usual {
                Some(name) => format!(
                    "meta.{function}() will interpret the\nunquoted string `{shown}` as its value with escapes \
                     resolved in Dart Sass 3.0.0. For forwards-compatibility, use an unquoted string in canonical \
                     form instead:\n\nSuggestion: {}\n\n{more}",
                    call.replace("%s", name)
                ),
                None => format!(
                    "meta.{function}() will throw an error or\nthe unquoted string `{shown}` in Dart Sass 3.0.0 \
                     because it\nisn't a valid CSS identifier.\n\n{more}"
                ),
            })
        };
        if let Some(warning) = warning.filter(|_| self.tell) {
            self.say(Deprecation::MetaEscape, warning);
        }
        same.then(|| self.symbol_of(id))
    }

    /// A key of a map that is passed as keyword arguments.
    pub fn say_keyword(&mut self, v: V) {
        let (true, K::Str(quoted, id)) = (self.tell, v.k()) else { return };
        let text = self.text(id);
        let (name, shown) = (resolved(text), self.show(v));
        let text = if quoted {
            if name.is_some() && !text.contains('\\') {
                return;
            }
            let Some(name) = identifier(text) else { return };
            format!(
                "Function calls will interpret the quoted\nstring {shown} as the semantic value of an argument name in \
                 Dart\nSass 3.0.0. For forwards-compatibility, use an unquoted string instead:\n\nSuggestion: {name}: ..."
            )
        } else {
            let Some(name) = name.as_deref().and_then(identifier).filter(|name| name != text) else { return };
            format!(
                "Function calls will interpret the unquoted\nstring `{shown}` as its value with escapes resolved in \
                 Dart Sass\n3.0.0. For forwards-compatibility, use an unquoted string in canonical \
                 form\ninstead:\n\nSuggestion: {name}: ..."
            )
        };
        self.say(Deprecation::MetaEscape, text + "\n\nMore info: https://sass-lang.com/d/meta-escape");
    }

    /// A number that should have no unit.
    pub fn say_unitless(&mut self, v: V, name: &str) {
        if let (true, K::Num(unit @ 1.., _)) = (self.tell, self.unslash(v).k()) {
            let unit = self.unit_string(unit);
            self.say_units(v, name, format!("a number with unit {unit}"), "", "More info:");
        }
    }

    /// A number that should be a percentage.
    pub fn say_percent(&mut self, v: V, name: &str) {
        if self.tell && !matches!(self.unslash(v).k(), K::Num(PERCENT, _)) {
            self.say_units(v, name, format!("a number without unit % ({})", self.show(v)), " * 1%", "More info:");
        }
    }

    /// A number whose unit should be `wanted`.
    pub fn say_unit(&mut self, v: V, name: &str, wanted: &str) {
        if self.tell {
            self.say_units(v, name, format!("a unit other than {wanted} ({})", self.show(v)), "", "See");
        }
    }

    /// `abs()` of a percentage.
    pub fn say_abs_percent(&mut self, v: V) {
        if self.tell {
            let v = self.show(v);
            let text = format!(
                "Passing percentage units to the global abs() function is deprecated.\nIn the future, this will emit a \
                 CSS abs() function to be resolved by the browser.\nTo preserve current behavior: math.abs({v})\nTo \
                 emit a CSS abs() now: abs(#{{{v}}})\nMore info: https://sass-lang.com/d/abs-percent"
            );
            self.say(Deprecation::AbsPercent, text);
        }
    }

    /// A function that CSS has too will be the one of CSS.
    pub fn say_becomes_css(&mut self, name: &str, article: &str, problem: &str) {
        if self.tell {
            let text = format!(
                "In future versions of Sass, {name}() will be interpreted as {article} CSS {name}() calculation. This \
                 {problem}. If you want to use the Sass function, call math.{name}() instead.\n\nSee \
                 https://sass-lang.com/d/import"
            );
            self.say(Deprecation::GlobalBuiltin, text);
        }
    }

    /// A function that returns a channel of a color.
    pub fn say_channel(&mut self, name: &str, space: &str) {
        if self.tell {
            let module = if self.global { "" } else { "color." };
            let text = format!(
                "{module}{name}() is deprecated. Suggestion:\n\ncolor.channel($color, \"{name}\", $space: \
                 {space})\n\nMore info: https://sass-lang.com/d/color-functions"
            );
            self.say(Deprecation::ColorFunctions, text);
        }
    }

    /// `alpha()` or `opacity()`, called as `function`.
    pub fn say_opacity(&mut self, function: &str) {
        if self.tell {
            let text = format!(
                "{function}() is deprecated. Suggestion:\n\ncolor.channel($color, \"alpha\")\n\nMore info: \
                 https://sass-lang.com/d/color-opacity"
            );
            self.say(Deprecation::ColorOpacity, text);
        }
    }

    /// A function of `sass:color` whose result is a filter of CSS.
    pub fn say_filter(&mut self, passing: &str, result: V) {
        if self.tell {
            let text = format!("{passing} is deprecated.\n\nRecommendation: {}", self.show(result));
            self.say(Deprecation::ColorModuleCompat, text);
        }
    }

    /// `adjust-hue()`.
    pub fn say_adjust_hue(&mut self, degrees: f64) {
        if self.tell {
            let text = format!(
                "adjust-hue() is deprecated. Suggestion:\n\ncolor.adjust($color, $hue: {}deg)\n\nMore info: \
                 https://sass-lang.com/d/color-functions",
                css_number(degrees)
            );
            self.say(Deprecation::ColorFunctions, text);
        }
    }

    /// A function that adds `change` to a channel that was `old` and can be at
    /// most `max`.
    pub fn say_adjusts(&mut self, function: &str, channel: &str, old: f64, change: f64, max: f64) {
        if !self.tell {
            return;
        }
        let new = old + change;
        let scale = if change == 0.0 {
            ":\n\n".to_owned()
        } else {
            let factor = if new > max {
                1.0
            } else if new < 0.0 {
                -1.0
            } else if change > 0.0 {
                change / (max - old)
            } else {
                (new - old) / old
            };
            format!("s:\n\ncolor.scale($color, ${channel}: {}%)\n", css_number(factor * 100.0))
        };
        let unit = if channel == "alpha" { "" } else { "%" };
        let text = format!(
            "{function}() is deprecated. Suggestion{scale}color.adjust($color, ${channel}: {}{unit})\n\nMore info: \
             https://sass-lang.com/d/color-functions",
            css_number(change)
        );
        self.say(Deprecation::ColorFunctions, text);
    }
}
