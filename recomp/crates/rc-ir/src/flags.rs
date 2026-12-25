// SPDX-License-Identifier: MIT
//! Which arithmetic flags each function has to hand back. Compiled code seldom reads a flag
//! after a call, hand-written code does: a whole program tells which of the two, and translated
//! functions then store only the flags somebody reads, which lets the rest stay uncomputed.
//!
//! Flags are never handed *to* a function (the translated code does not store them before a
//! call), so only what is live after calls counts.

use std::collections::{BTreeSet, HashMap};

use crate::{Expr, Flag, Function, Stmt, Term};

/// The six arithmetic flags, in the order of their bits.
pub const FLAGS: [Flag; 6] = [Flag::Cf, Flag::Pf, Flag::Af, Flag::Zf, Flag::Sf, Flag::Of];
pub const ALL: u8 = 0x3f;

#[derive(Debug, Clone, Default)]
pub struct FlagUse {
    /// The flags a function has to store when it returns, by its address.
    returned: HashMap<u32, u8>,
    /// The flags live at a function's entry: a function that goes on into it (a tail call, or
    /// code that discovery split) has to hand them over.
    entry: HashMap<u32, u8>,
    /// The flags read after some indirect call: every function returns them.
    indirect: u8,
}

impl FlagUse {
    pub fn returned(&self, function: u32) -> u8 {
        self.returned.get(&function).copied().unwrap_or(0) | self.indirect
    }

    /// What `function` reads of the flags, from a function that goes on into it.
    pub fn at_entry(&self, function: u32) -> u8 {
        self.entry.get(&function).copied().unwrap_or(0)
    }

    /// What may be read after a call to an address known only at run time.
    pub fn after_indirect(&self) -> u8 {
        self.indirect
    }
}

fn bit(f: Flag) -> u8 {
    FLAGS.iter().position(|&x| x == f).map_or(0, |i| 1 << i)
}

/// The flags an expression reads.
fn reads(e: &Expr) -> u8 {
    use Expr as E;
    match e {
        E::Flag(f) => bit(*f),
        E::Const(..)
        | E::Tmp(..)
        | E::Reg(..)
        | E::FsBase
        | E::FpuStatus
        | E::FpuControl
        | E::Mm(..) => 0,
        E::Load(_, a) | E::Un(_, _, a) | E::Zext(_, a) | E::Sext(_, _, a) | E::Trunc(_, a) => {
            reads(a)
        }
        E::Bin(_, _, a, b) | E::Mmx(_, a, b) => reads(a) | reads(b),
        E::Select(_, c, a, b) => reads(c) | reads(a) | reads(b),
    }
}

/// The flags live before `stmts`, given those live after.
fn before(stmts: &[Stmt], after: u8) -> u8 {
    stmts.iter().rev().fold(after, |live, s| match s {
        Stmt::SetFlag(f, e) => (live & !bit(*f)) | reads(e),
        Stmt::Let(_, e) | Stmt::SetReg(_, e) | Stmt::SetMm(_, e) | Stmt::BreakIf(e) => {
            live | reads(e)
        }
        Stmt::Store(a, v) => live | reads(a) | reads(v),
        // Perhaps not run: what was live stays so.
        Stmt::If(c, body) => live | before(body, live) | reads(c),
        Stmt::Loop(body) => {
            let mut all = live;
            loop {
                let next = all | before(body, all);
                if next == all {
                    break all;
                }
                all = next;
            }
        }
        // A patch sees the whole state.
        Stmt::Point(_) => ALL,
        Stmt::Helper(_) | Stmt::Fpu(_) | Stmt::Trap(_) => live,
    })
}

/// Analyze a whole program. The functions in `visible` are also called by code that is not
/// part of it and may read any flag.
pub fn analyze(functions: &[Function], visible: &BTreeSet<u32>) -> FlagUse {
    let entries: BTreeSet<u32> = functions.iter().map(|f| f.addr).collect();
    let mut found = FlagUse {
        returned: visible.iter().map(|&a| (a, ALL)).collect(),
        entry: HashMap::new(),
        indirect: 0,
    };
    loop {
        let mut changed = false;
        for f in functions {
            let ret = found.returned(f.addr);
            let at: HashMap<u32, usize> = f
                .insns
                .iter()
                .enumerate()
                .map(|(i, ins)| (ins.addr, i))
                .collect();
            let mut live = vec![0u8; f.insns.len()];
            loop {
                let mut moved = false;
                for (i, ins) in f.insns.iter().enumerate().rev() {
                    // What is live where control goes to `t`: in this function, or (a tail
                    // call) in one that returns for this one.
                    let mut to = |t: u32, found: &mut FlagUse| match at.get(&t) {
                        Some(&j) => live[j],
                        None if entries.contains(&t) => {
                            let have = found.returned.entry(t).or_default();
                            changed |= ret & !*have != 0;
                            *have |= ret;
                            ret | found.at_entry(t)
                        }
                        None => 0,
                    };
                    let next = ins.addr.wrapping_add(u32::from(ins.len));
                    let out = match &ins.term {
                        Term::Next => to(next, &mut found),
                        Term::Jump(t) => to(*t, &mut found),
                        Term::Branch(c, t) => reads(c) | to(*t, &mut found) | to(next, &mut found),
                        Term::Call { target, .. } => {
                            let after = to(next, &mut found);
                            let have = found.returned.entry(*target).or_default();
                            changed |= after & !*have != 0;
                            *have |= after;
                            0
                        }
                        Term::CallIndirect { target, .. } => {
                            let after = to(next, &mut found);
                            changed |= after & !found.indirect != 0;
                            found.indirect |= after;
                            reads(target)
                        }
                        Term::Ret(_) => ret,
                        // A tail call to anywhere: what this one returns, any may, and
                        // the target may read any flag.
                        Term::JumpIndirect(_) => {
                            changed |= ret & !found.indirect != 0;
                            found.indirect |= ret;
                            ALL
                        }
                        Term::JumpTable { target, cases } => cases
                            .iter()
                            .fold(reads(target), |live, &t| live | to(t, &mut found)),
                        Term::Stop => 0,
                    };
                    let new = before(&ins.stmts, out);
                    moved |= new != live[i];
                    live[i] = new;
                }
                if !moved {
                    break;
                }
            }
            if let Some(&i) = at.get(&f.addr) {
                let have = found.entry.entry(f.addr).or_default();
                changed |= live[i] & !*have != 0;
                *have |= live[i];
            }
        }
        if !changed {
            return found;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Insn, W};

    fn function(addr: u32, stmts: Vec<Stmt>, term: Term) -> Function {
        Function {
            addr,
            insns: vec![Insn {
                addr,
                len: 1,
                text: String::new(),
                stmts,
                term,
            }],
            labels: Vec::new(),
        }
    }

    /// A comparison in one function and its jump in the next, which the first goes on into:
    /// the flag is read at the second's entry, whatever the first's callers read.
    #[test]
    fn a_function_hands_over_what_the_next_one_reads() {
        let zero = Expr::c(W::B8, 0);
        let program = [
            function(1, vec![Stmt::SetFlag(Flag::Zf, zero)], Term::Jump(2)),
            function(2, Vec::new(), Term::Branch(Expr::Flag(Flag::Zf), 2)),
        ];
        let found = analyze(&program, &BTreeSet::new());
        assert_eq!(found.at_entry(2), bit(Flag::Zf));
        assert_eq!(found.at_entry(1), 0);
        assert_eq!(found.returned(1), 0);
    }
}
