//! Names at the top level of modules: the slot of each, and what it holds now.
//! The value of a variable is only given out by `Engine::read_global`, which
//! notes that a function depends on it. Reading one any other way makes
//! remembered function results wrong, so nothing here is public but methods.

use crate::base::*;
use crate::value::*;
use crate::Engine;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Member {
    Var,
    Function,
    Mixin,
}

struct Global {
    value: V,
    /// Goes up when the value changes.
    version: u32,
    module: u32,
    name: u32,
}

pub struct Slots {
    table: Vec<(u64, u32)>,
    count: usize,
    /// Shortcut for the first module: string id to slot, per kind of member.
    direct: [Col<u32>; 3],
    globals: Vec<Global>,
    functions: Vec<u32>,
    mixins: Vec<u32>,
    /// What each module other than the first names itself.
    members: Vec<Vec<(Member, u32, u32)>>,
}

impl Slots {
    pub fn new() -> Self {
        Slots {
            table: vec![(0, NONE); 16],
            count: 0,
            direct: [Col::new(NONE), Col::new(NONE), Col::new(NONE)],
            globals: Vec::with_capacity(2048),
            functions: Vec::with_capacity(256),
            mixins: Vec::with_capacity(256),
            members: Vec::new(),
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
        let key = Self::key(module, member, name);
        self.find(key).unwrap_or_else(|at| {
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
            self.insert(at, key, slot);
            if module == 0 {
                self.direct[member as usize].set(name, slot);
            } else {
                if self.members.len() <= module as usize {
                    self.members.resize(module as usize + 1, Vec::new());
                }
                self.members[module as usize].push((member, name, slot));
            }
            slot
        })
    }

    pub fn known(&self, module: u32, member: Member, name: u32) -> Option<u32> {
        self.find(Self::key(module, member, name)).ok()
    }

    /// Makes a name an alias of an existing slot.
    pub fn alias(&mut self, module: u32, member: Member, name: u32, slot: u32) {
        let key = Self::key(module, member, name);
        if let Err(at) = self.find(key) {
            self.insert(at, key, slot);
        }
    }

    pub fn members_of(&self, module: u32) -> &[(Member, u32, u32)] {
        self.members.get(module as usize).map_or(&[], |m| m)
    }

    /// Module and name of a variable.
    pub fn variable_name(&self, slot: u32) -> (u32, u32) {
        let global = &self.globals[slot as usize];
        (global.module, global.name)
    }

    fn key(module: u32, member: Member, name: u32) -> u64 {
        u64::from(module) << 34 | (member as u64) << 32 | u64::from(name)
    }

    /// The slot for a name, or `Err` with the place to add it.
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

    // ---- what they hold -------------------------------------------------

    /// Whether a slot holds something now.
    pub fn defined(&self, member: Member, slot: u32) -> bool {
        match member {
            Member::Var => !matches!(self.globals[slot as usize].value, V::Undef),
            Member::Function => self.function(slot) != NONE,
            Member::Mixin => self.mixin(slot) != NONE,
        }
    }

    #[inline]
    pub fn function(&self, slot: u32) -> u32 {
        self.functions[slot as usize]
    }
    #[inline]
    pub fn mixin(&self, slot: u32) -> u32 {
        self.mixins[slot as usize]
    }
    pub fn define_mixin(&mut self, slot: u32, id: u32) {
        self.mixins[slot as usize] = id;
    }
    /// The caller forgets remembered results, which may have used the old one.
    pub fn define_function(&mut self, slot: u32, id: u32) {
        self.functions[slot as usize] = id;
    }

    /// Changes whenever the value of the variable does.
    #[inline]
    pub fn version(&self, slot: u32) -> u32 {
        self.globals[slot as usize].version
    }
}

impl<'a> Engine<'a> {
    #[inline]
    pub fn set_global(&mut self, slot: u32, v: V) {
        let global = &mut self.slots.globals[slot as usize];
        let changed = bits(global.value) != bits(v);
        global.value = v;
        global.version += u32::from(changed);
        self.wrote_global(changed);
    }

    #[inline]
    pub fn read_global(&mut self, slot: u32) -> V {
        self.noting_read(slot);
        self.slots.globals[slot as usize].value
    }
}
