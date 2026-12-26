//! Calls functions of the host: turns values of the engine into those that the
//! host sees and back.

use super::call::ArgList;
use super::eval::*;
use crate::files::File;
use crate::host::{Arguments, Color as HostColor, Host, Number, Reference, Referent, Separator, Syntax, Value};
use crate::program::*;
use crate::values::calc::CalcKind;
use crate::values::*;

/// The functions of the host in a run.
pub(super) struct Hosted<'a> {
    host: &'a Host<'a>,
    /// Their names. They are the first callables, in the same order.
    names: Vec<u32>,
    /// How many calls there were.
    pub calls: usize,
}

impl<'a> Hosted<'a> {
    pub fn new(host: &'a Host<'a>) -> Self {
        Hosted { host, names: Vec::new(), calls: 0 }
    }

    /// The function with this name: a callable.
    pub fn find(&self, name: u32) -> Option<u32> {
        // The last one counts.
        self.names.iter().rposition(|&n| n == name).map(|i| i as u32)
    }

    pub fn has(&self, callable: u32) -> bool {
        (callable as usize) < self.names.len()
    }
}

impl<'a> Engine<'a> {
    pub(super) fn add_host_functions(&mut self) -> R<()> {
        let env = self.vars.current.env;
        // An earlier compile may have them already.
        for (signature, _) in &self.hosted.host.functions[self.hosted.names.len()..] {
            // The path of a file that has none.
            let path = self.v.intern("");
            let base = self.files.sources.add(path, signature);
            let file = File { path, text: signature, base, syntax: Syntax::Scss, quiet: false };
            let parser = Parser::new(&mut self.v, &mut self.ast, &mut self.vars, &mut self.files, file, env, false);
            let callable = parser.signature().map_err(|mut e| {
                if !e.unsupported {
                    e.message = format!("Invalid signature \"{signature}\": {}", e.message);
                }
                e
            })?;
            self.hosted.names.push(callable.name);
            self.v.name_callable(callable.name);
            self.ast.callables.push(callable);
        }
        Ok(())
    }

    /// Calls the function `f` of the host.
    pub(super) fn call_host(&mut self, f: u32, list: ArgList, at: Span) -> R<V> {
        // It may count calls or read a file.
        self.vars.varies();
        let base = self.run.stack.len();
        let (_, count) = self.bind_list(f, base, list, at)?;
        let old_base = std::mem::replace(&mut self.run.base, base);
        self.defaults(f, 0, at)?;
        let (keywords, before) = self.keywords(f, base);
        self.run.base = old_base;
        let values = self.run.stack[base..base + count].to_vec();
        self.run.stack.truncate(base);
        self.hosted.host.lists.take();
        let arguments = values.into_iter().map(|v| self.to_host(v)).collect::<R<Vec<_>>>()?;
        let number = self.hosted.calls;
        self.hosted.calls += 1;
        let Some((result, read)) = self.hosted.host.call(number, f as usize, &arguments) else {
            return unsupported("a function of the host that another run did not call");
        };
        self.v.keywords_read.extend(read);
        let result = match result {
            Ok(result) => self.sass_value(&result),
            Err(message) => error(message),
        };
        let v = result.map_err(|e| located(e, at))?;
        self.check_keywords((keywords, before), at, f)?;
        Ok(self.v.unslash(v))
    }

    fn to_host(&self, v: V) -> R<Value> {
        let all = |items: &[V]| items.iter().map(|&v| self.to_host(v)).collect::<R<Vec<_>>>();
        Ok(match v.k() {
            K::Undef | K::Null => Value::Null,
            K::Bool(b) => Value::Bool(b),
            K::Num(..) | K::Slash(_) => Value::Number(self.number(v)),
            K::Str(quoted, id) => Value::String { text: self.v.text(id).to_owned(), quoted },
            K::Color(c) => {
                let c = self.v.color_at(c);
                Value::Color(HostColor {
                    space: c.space,
                    channels: [0, 1, 2].map(|i| (!c.is_missing(i)).then_some(c.ch[i])),
                    alpha: (!c.alpha_missing()).then_some(c.alpha),
                    format: (c.format < color::FORMAT_FN).then(|| self.v.text(c.format).to_owned()),
                    as_function: c.format == color::FORMAT_FN,
                })
            }
            K::List(l) => {
                let l = self.v.list_at(l);
                let separator = match l.sep {
                    Sep::Undecided => Separator::Undecided,
                    Sep::Space => Separator::Space,
                    Sep::Comma => Separator::Comma,
                    Sep::Slash => Separator::Slash,
                };
                let items = all(l.items())?;
                if !l.is_args() {
                    return Ok(Value::List { items, separator, brackets: l.brackets });
                }
                let mut keywords = Vec::new();
                if l.keywords != NO_KEYWORDS {
                    for e in self.v.map_at(l.keywords).entries() {
                        let K::Str(_, name) = e.key.k() else { continue };
                        keywords.push((self.v.text(name).to_owned(), self.to_host(e.value)?));
                    }
                }
                let lists = self.hosted.host.lists.borrow().clone();
                let number = lists.borrow().len();
                lists.borrow_mut().push((l.keywords, false));
                Value::Arguments(Arguments { number, lists, ..Arguments::new(items, separator, keywords) })
            }
            K::Map(m) => {
                let entries = self.v.map_at(m).entries().iter();
                Value::Map(entries.map(|e| Ok((self.to_host(e.key)?, self.to_host(e.value)?))).collect::<R<_>>()?)
            }
            K::Calc(c) => {
                let (name, arguments) = self.v.calc_at(c);
                Value::Calculation { name: name.to_owned(), arguments: all(arguments)? }
            }
            K::CalcOp(c) => {
                let CalcOp { op, left, right } = self.v.calc_op_at(c);
                Value::Operation(op as char, Box::new(self.to_host(left)?), Box::new(self.to_host(right)?))
            }
            K::Func(id) => self.reference(id, Referent::Function),
            K::Mixin(id) => self.reference(id, Referent::Mixin),
            K::Module(name, id) => self.reference(id, Referent::Module(name)),
        })
    }

    fn number(&self, v: V) -> Number {
        let K::Num(unit, value) = self.v.unslash(v).k() else { unreachable!() };
        let slash = match v.k() {
            K::Slash(id) => {
                let (left, right) = self.v.slash_parts(id);
                Some(Box::new([self.number(left), self.number(right)]))
            }
            _ => None,
        };
        let unit = self.v.unit_parts(unit);
        let names = |ids: &[u32]| ids.iter().map(|&id| self.v.text(id).to_owned()).collect();
        Number { value, numerators: names(&unit.num), denominators: names(&unit.den), slash }
    }

    fn reference(&self, id: u32, of: Referent) -> Value {
        Value::Reference(Reference { id, of, compile: self.hosted.host.compile.get() })
    }

    fn sass_number(&mut self, n: &Number) -> V {
        let mut ids = |names: &[String]| names.iter().map(|name| self.v.intern(name)).collect();
        let unit = ComplexUnit { num: ids(&n.numerators), den: ids(&n.denominators) };
        let unit = self.v.unit_from(unit);
        let Some(parts) = &n.slash else { return V::Num(unit, n.value) };
        let [left, right] = [0, 1].map(|i| self.sass_number(&parts[i]));
        self.v.slash(SlashNum { unit, n: n.value, left, right })
    }

    fn sass_value(&mut self, value: &Value) -> R<V> {
        Ok(match value {
            Value::Null => V::Null,
            &Value::Bool(b) => V::Bool(b),
            Value::Number(n) => self.sass_number(n),
            Value::String { text, quoted } => self.v.str(*quoted, text),
            Value::Color(c) => {
                let format = match &c.format {
                    Some(text) => self.v.intern(text),
                    None if c.as_function => color::FORMAT_FN,
                    None => NONE,
                };
                let [x, y, z, alpha] = [c.channels[0], c.channels[1], c.channels[2], c.alpha];
                let missing = (0..4).filter(|&i| [x, y, z, alpha][i].is_none()).map(|i| 1 << i).sum();
                let [x, y, z, alpha] = [x, y, z, alpha].map(Option::unwrap_or_default);
                self.v.color(Color { format, ..Color::new(c.space, [x, y, z], missing, alpha) })
            }
            Value::List { items, separator, brackets } => {
                let items = self.sass_values(items)?;
                if items.len() > 1 && *separator == Separator::Undecided {
                    return error("A list with more than one element must have an explicit separator.");
                }
                self.v.list(&items, from_separator(*separator), *brackets)
            }
            Value::Arguments(arguments) => {
                let items = self.sass_values(&arguments.items)?;
                let mut entries = Vec::new();
                for (name, value) in arguments.known() {
                    let (key, value) = (self.v.str(false, name), self.sass_value(value)?);
                    entries.push(self.v.entry(key, value));
                }
                let keywords = match self.v.map(&entries).k() {
                    K::Map(m) if !entries.is_empty() => m,
                    _ => NO_KEYWORDS,
                };
                self.v.arg_list(&items, from_separator(arguments.separator), false, keywords)
            }
            Value::Map(entries) => {
                let entries = entries.iter().map(|(key, value)| {
                    let (key, value) = (self.sass_value(key)?, self.sass_value(value)?);
                    Ok(self.v.entry(key, value))
                });
                let entries = entries.collect::<R<Vec<_>>>()?;
                self.v.map(&entries)
            }
            Value::Calculation { name, arguments } => {
                let kind = match &name[..] {
                    "calc" => CalcKind::Calc,
                    "clamp" => CalcKind::Clamp,
                    "min" => CalcKind::Min,
                    "max" => CalcKind::Max,
                    _ => return error(format!("\"{name}\" is not a recognized calculation type.")),
                };
                let arguments = self.sass_values(arguments)?;
                if arguments.is_empty() {
                    return error(format!("{name}() must have at least one argument."));
                }
                let arguments = arguments.iter().map(|&v| self.v.calc_simplify(v)).collect::<R<Vec<_>>>()?;
                kind.check_count(arguments.len())?;
                let name = self.v.intern(name);
                self.v.calculate(kind, name, &arguments)?
            }
            Value::Operation(op, left, right) => {
                let op = match op {
                    '+' => Op::Add,
                    '-' => Op::Sub,
                    '*' => Op::Mul,
                    '/' => Op::Div,
                    _ => return error(format!("\"{op}\" is not an operator of calculations.")),
                };
                let (left, right) = (self.sass_value(left)?, self.sass_value(right)?);
                self.v.calc_operate(op, left, right, NONE)?
            }
            Value::Reference(r) if r.compile != self.hosted.host.compile.get() => {
                return error("A function or mixin that the host kept does not belong to current compilation.");
            }
            Value::Reference(r) => match r.of {
                Referent::Function => V::Func(r.id),
                Referent::Mixin => V::Mixin(r.id),
                Referent::Module(name) => V::Module(name, r.id),
            },
        })
    }

    fn sass_values(&mut self, values: &[Value]) -> R<Vec<V>> {
        values.iter().map(|v| self.sass_value(v)).collect()
    }
}

fn from_separator(separator: Separator) -> Sep {
    match separator {
        Separator::Undecided => Sep::Undecided,
        Separator::Space => Sep::Space,
        Separator::Comma => Sep::Comma,
        Separator::Slash => Sep::Slash,
    }
}
