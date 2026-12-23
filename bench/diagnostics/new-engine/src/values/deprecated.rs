//! What Dart Sass warns about because a later version will not do it. This
//! holds the kinds, and what built-in functions say about their arguments.
//! They leave it in `Values::said` for the engine, which knows who called.

use super::number::*;
use super::sass_modules;
use super::value::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Deprecation {
    AbsPercent,
    BogusCombinators,
    ColorFunctions,
    DuplicateVarFlags,
    Elseif,
    FunctionUnits,
    GlobalBuiltin,
    IfFunction,
    Import,
    MisplacedRest,
    MozDocument,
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
            Deprecation::BogusCombinators => "bogus-combinators",
            Deprecation::ColorFunctions => "color-functions",
            Deprecation::DuplicateVarFlags => "duplicate-var-flags",
            Deprecation::Elseif => "elseif",
            Deprecation::FunctionUnits => "function-units",
            Deprecation::GlobalBuiltin => "global-builtin",
            Deprecation::IfFunction => "if-function",
            Deprecation::Import => "import",
            Deprecation::MisplacedRest => "misplaced-rest",
            Deprecation::MozDocument => "moz-document",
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

fn css_number(n: f64) -> String {
    let mut out = Vec::new();
    write_f64(&mut out, n);
    String::from_utf8(out).unwrap()
}

impl Values<'_> {
    fn say(&mut self, kind: Deprecation, text: String) {
        self.said.push((kind, text));
    }

    /// A built-in function whose global form is deprecated for some arguments
    /// got such arguments.
    pub fn say_global(&mut self, module: &str, name: &str) {
        if self.tell && self.global {
            self.say(Deprecation::GlobalBuiltin, use_instead(module, name));
        }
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
