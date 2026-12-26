//! Names at the top level of modules: the slot of each, and what it holds now.

use crate::values::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Member {
    Var,
    Function,
    Mixin,
}

impl Member {
    /// What messages call it.
    pub fn name(self) -> &'static str {
        ["variable", "function", "mixin"][self as usize]
    }

    /// The label of a place that uses one.
    pub fn used(self) -> &'static str {
        ["variable use", "function use", "mixin use"][self as usize]
    }
}

struct Global {
    value: V,
    /// Whether it ever had one.
    held: bool,
    /// Where the value was written, for `engine::origins`.
    origin: u32,
    module: u32,
    name: u32,
}

fn key(module: u32, member: Member, name: u32) -> u64 {
    u64::from(module) << 34 | (member as u64) << 32 | u64::from(name)
}

#[derive(Default)]
pub struct Slots {
    /// By `key`.
    names: Table<u64, u32>,
    imported: Table<u64, u32>,
    globals: Vec<Global>,
    functions: Vec<u32>,
    mixins: Vec<u32>,
    /// What each module names itself.
    members: Vec<Vec<(Member, u32, u32)>>,
    /// Every slot in the order in which they first held something.
    order: Vec<(Member, u32)>,
}

impl Slots {
    pub fn new() -> Self {
        let names = Table::with_capacity_and_hasher(1 << 12, Default::default());
        Slots { names, globals: room(), order: room(), ..Slots::default() }
    }

    /// Empties all of them.
    pub fn start_over(&mut self) {
        for global in &mut self.globals {
            (global.value, global.held, global.origin) = (V::Undef, false, NONE);
        }
        self.functions.fill(NONE);
        self.mixins.fill(NONE);
        self.order.clear();
        self.imported.clear();
    }

    // ---- names ----------------------------------------------------------

    /// The slot of a name. A new name gets a new slot.
    pub fn of(&mut self, module: u32, member: Member, name: u32) -> u32 {
        *self.names.entry(key(module, member, name)).or_insert_with(|| {
            let callables = match member {
                Member::Function => &mut self.functions,
                _ => &mut self.mixins,
            };
            let slot = match member {
                Member::Var => self.globals.len(),
                _ => callables.len(),
            } as u32;
            match member {
                Member::Var => self.globals.push(Global { value: V::Undef, held: false, origin: NONE, module, name }),
                _ => callables.push(NONE),
            }
            if self.members.len() <= module as usize {
                self.members.resize(module as usize + 1, Vec::new());
            }
            self.members[module as usize].push((member, name, slot));
            slot
        })
    }

    pub fn known(&self, module: u32, member: Member, name: u32) -> Option<u32> {
        self.names.get(&key(module, member, name)).copied()
    }

    /// Gives a module the member of another one that a file which it imports
    /// forwards.
    pub fn import(&mut self, module: u32, member: Member, name: u32, slot: u32) {
        self.imported.insert(key(module, member, name), slot);
    }

    pub fn imported(&self, module: u32, member: Member, name: u32) -> Option<u32> {
        self.imported.get(&key(module, member, name)).copied()
    }

    /// The names and slots of the variables of a module.
    pub fn variables_of(&self, module: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.members_of(module).iter().filter(|m| m.0 == Member::Var).map(|m| (m.1, m.2))
    }

    pub fn members_of(&self, module: u32) -> &[(Member, u32, u32)] {
        self.members.get(module as usize).map_or(&[], |m| m)
    }

    /// The names and slots of those of one kind that hold something, in the
    /// order in which they first did.
    pub fn in_order(&self, module: u32, member: Member) -> Vec<(u32, u32)> {
        let all = self.members_of(module).iter().filter(|m| m.0 == member && self.defined(member, m.2));
        let mut names: Table<u32, u32> = all.map(|m| (m.2, m.1)).collect();
        let order = self.order.iter().filter(|o| o.0 == member);
        order.filter_map(|o| names.remove(&o.1).map(|name| (name, o.1))).collect()
    }

    /// Module and name of a variable.
    pub fn variable_name(&self, slot: u32) -> (u32, u32) {
        let global = &self.globals[slot as usize];
        (global.module, global.name)
    }

    // ---- what they hold -------------------------------------------------

    /// Whether a slot holds something now.
    pub fn defined(&self, member: Member, slot: u32) -> bool {
        match member {
            Member::Var => !self.globals[slot as usize].value.is_undef(),
            _ => self.callable(member, slot) != NONE,
        }
    }

    /// The id of a function or mixin, or NONE.
    pub fn callable(&self, member: Member, slot: u32) -> u32 {
        match member {
            Member::Var => unreachable!(),
            Member::Function => self.functions[slot as usize],
            Member::Mixin => self.mixins[slot as usize],
        }
    }
    pub fn define(&mut self, member: Member, slot: u32, id: u32) {
        let holds = match member {
            Member::Var => unreachable!(),
            Member::Function => &mut self.functions[slot as usize],
            Member::Mixin => &mut self.mixins[slot as usize],
        };
        if std::mem::replace(holds, id) == NONE {
            self.order.push((member, slot));
        }
    }

    /// Takes out what a slot holds.
    pub fn remove(&mut self, member: Member, slot: u32) {
        match member {
            Member::Var => {
                self.set(slot, V::Undef);
            }
            _ => self.define(member, slot, NONE),
        }
    }

    pub fn origin(&self, slot: u32) -> u32 {
        self.globals[slot as usize].origin
    }

    pub fn set_origin(&mut self, slot: u32, origin: u32) {
        self.globals[slot as usize].origin = origin;
    }

    pub fn value(&self, slot: u32) -> V {
        self.globals[slot as usize].value
    }

    pub fn set(&mut self, slot: u32, v: V) {
        let global = &mut self.globals[slot as usize];
        if !v.is_undef() && !std::mem::replace(&mut global.held, true) {
            self.order.push((Member::Var, slot));
        }
        global.value = v;
    }
}
