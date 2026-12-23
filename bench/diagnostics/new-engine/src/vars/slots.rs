//! Names at the top level of modules: the slot of each, and what it holds now.

use std::collections::HashMap;

use crate::values::*;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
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
    /// Goes up when the value changes.
    version: u32,
    module: u32,
    name: u32,
}

/// Slots by name. Of a module, or just of some names if the module is 0.
#[derive(Clone, Default)]
pub struct Names {
    /// The length is 0 or a power of two.
    table: Vec<(u64, u32)>,
    count: usize,
}

impl Names {
    fn key(module: u32, member: Member, name: u32) -> u64 {
        u64::from(module) << 34 | (member as u64) << 32 | u64::from(name)
    }

    /// The slot for a name, or `Err` with the place to add it. The table must
    /// not be empty.
    #[inline]
    fn find(&self, key: u64) -> Result<u32, usize> {
        let mask = self.table.len() - 1;
        let mut at = mix(key, 7) as usize & mask;
        loop {
            let (k, slot) = self.table[at];
            if slot == NONE {
                return Err(at);
            }
            if k == key {
                return Ok(slot);
            }
            at = (at + 1) & mask;
        }
    }

    fn insert(&mut self, at: usize, key: u64, slot: u32) {
        self.table[at] = (key, slot);
        self.count += 1;
        if self.count * 2 > self.table.len() {
            let old = std::mem::take(&mut self.table);
            self.table = vec![(0, NONE); old.len() * 2];
            for (k, s) in old {
                if s != NONE {
                    let at = self.find(k).unwrap_err();
                    self.table[at] = (k, s);
                }
            }
        }
    }

    pub fn get(&self, module: u32, member: Member, name: u32) -> Option<u32> {
        if self.table.is_empty() { None } else { self.find(Self::key(module, member, name)).ok() }
    }

    /// Adds a name, or gives it another slot.
    pub fn set(&mut self, module: u32, member: Member, name: u32, slot: u32) {
        if self.table.is_empty() {
            self.table = vec![(0, NONE); 16];
        }
        let key = Self::key(module, member, name);
        match self.find(key) {
            Err(at) => self.insert(at, key, slot),
            Ok(old) if old == slot => {}
            Ok(_) => {
                let mask = self.table.len() - 1;
                let mut at = mix(key, 7) as usize & mask;
                while self.table[at].0 != key {
                    at = (at + 1) & mask;
                }
                self.table[at].1 = slot;
            }
        }
    }
}

pub struct Slots {
    names: Names,
    /// Shortcut for the first module: string id to slot, per kind of member.
    direct: [Col<u32>; 3],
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
        Slots {
            names: Names { table: vec![(0, NONE); 16], count: 0 },
            direct: [Col::new(NONE), Col::new(NONE), Col::new(NONE)],
            globals: Vec::with_capacity(2048),
            functions: Vec::with_capacity(256),
            mixins: Vec::with_capacity(256),
            members: Vec::new(),
            order: Vec::with_capacity(512),
        }
    }

    // ---- names ----------------------------------------------------------

    /// The slot of a name. A new name gets a new slot.
    #[inline]
    pub fn of(&mut self, module: u32, member: Member, name: u32) -> u32 {
        if module == 0 {
            let slot = self.direct[member as usize].get(name);
            if slot != NONE {
                return slot;
            }
        }
        let key = Names::key(module, member, name);
        self.names.find(key).unwrap_or_else(|at| {
            let held = match member {
                Member::Var => {
                    self.globals.push(Global { value: V::Undef, version: 0, module, name });
                    self.globals.len()
                }
                Member::Function => {
                    self.functions.push(NONE);
                    self.functions.len()
                }
                Member::Mixin => {
                    self.mixins.push(NONE);
                    self.mixins.len()
                }
            };
            let slot = held as u32 - 1;
            self.names.insert(at, key, slot);
            if module == 0 {
                self.direct[member as usize].set(name, slot);
            }
            if self.members.len() <= module as usize {
                self.members.resize(module as usize + 1, Vec::new());
            }
            self.members[module as usize].push((member, name, slot));
            slot
        })
    }

    pub fn known(&self, module: u32, member: Member, name: u32) -> Option<u32> {
        self.names.find(Names::key(module, member, name)).ok()
    }

    /// Makes a name an alias of an existing slot.
    pub fn alias(&mut self, module: u32, member: Member, name: u32, slot: u32) {
        self.names.set(module, member, name, slot);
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
        let mut names: HashMap<u32, u32> = all.map(|m| (m.2, m.1)).collect();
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
    #[inline(always)]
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

    /// Changes whenever the value of the variable does.
    #[inline]
    pub fn version(&self, slot: u32) -> u32 {
        self.globals[slot as usize].version
    }

    #[inline]
    pub fn value(&self, slot: u32) -> V {
        self.globals[slot as usize].value
    }

    /// Reports whether the value is another one than before.
    #[inline]
    pub fn set(&mut self, slot: u32, v: V) -> bool {
        let global = &mut self.globals[slot as usize];
        let changed = global.value != v;
        global.value = v;
        if changed {
            if global.version == 0 {
                self.order.push((Member::Var, slot));
            }
            global.version += 1;
        }
        changed
    }
}
