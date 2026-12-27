//! What a reload gives the objects that are there already. The constructor of
//! their class is written a second time, without the values they have.
use super::*;
use std::collections::BTreeSet;

type Place = (Block, usize);

/// Something a constructor gives an object, and the instructions that do it.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub name: String,
    pub kind: PartKind,
    pub span: Span,
    pub start: Place,
    pub end: Place,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PartKind {
    /// The argument it comes from, and the one that says whether it was given.
    Parameter(usize, Option<usize>),
    /// What the class has from the one it builds on.
    Base,
    Field,
    Event,
    Method,
    /// Where it looks at the rules of the class. An object that is there already isn't looked at again.
    Rules,
}

/// What the constructor `make` of a class consists of, in its order.
#[derive(Clone, Debug)]
pub(crate) struct Constructor {
    pub make: FnId,
    pub class: u32,
    pub behaviour: bool,
    pub parts: Vec<Part>,
}

/// A function that gives an object of a class what a reload added to it. It
/// takes what the constructor takes, and the object behind that.
#[derive(Clone, Debug)]
pub struct Renewal {
    pub class: u32,
    pub make: FnId,
    pub renew: FnId,
    pub behaviour: bool,
    /// The names of the parameters, and which argument says whether one was
    /// given.
    pub parameters: Vec<(String, Option<usize>)>,
    /// How many arguments the constructor takes.
    pub arguments: usize,
    /// The new fields.
    pub gained: Vec<String>,
    /// New fields and methods that need a parameter. The objects of a class
    /// don't keep those.
    pub lacking: Vec<(String, crate::Site)>,
}

impl Constructor {
    /// The renewal without the fields that `has` says an object has already,
    /// and its function. `None` if there is nothing to give, unless its functions
    /// are to be given `again`.
    pub fn renewal(
        &self,
        module: &Module,
        has: impl Fn(&Part) -> Had,
        again: bool,
    ) -> Option<(Renewal, Function)> {
        let mut make = module.functions[self.make].clone();
        if make.parent.is_some() || !make.captures.is_empty() {
            return None;
        }
        // A part with branches hands on every variable, also those that only a
        // later one needs.
        opt::joins::simplify_joins(&mut make);
        let make = &make;
        let had: Vec<Had> = self.parts.iter().map(&has).collect();
        let parameter = |part: &Part| matches!(part.kind, PartKind::Parameter(..));
        let mut kept: Vec<bool> = vec![];
        for (part, had) in self.parts.iter().zip(&had) {
            kept.push(match part.kind {
                PartKind::Parameter(..) => self.behaviour,
                PartKind::Method => true,
                PartKind::Rules => false,
                PartKind::Base | PartKind::Field | PartKind::Event => *had != Had::Same,
            });
        }
        let mut lacking = vec![];
        if !self.behaviour {
            let regions: Vec<Region> = self
                .parts
                .iter()
                .map(|part| Region::of(make, part))
                .collect();
            for at in 0..self.parts.len() {
                if !kept[at] || parameter(&self.parts[at]) {
                    continue;
                }
                match self.needs(make, &regions, at) {
                    Some(parts) => parts.into_iter().for_each(|part| kept[part] = true),
                    None => {
                        kept[at] = false;
                        if had[at] == Had::No {
                            let part = &self.parts[at];
                            let file = make.source.0 as usize;
                            lacking.push((
                                part.name.clone(),
                                crate::Site {
                                    file,
                                    span: part.span,
                                },
                            ));
                        }
                    }
                }
            }
        }
        let gained: Vec<String> = (self.parts.iter().zip(&had))
            .filter(|(part, had)| {
                let field = part.kind == PartKind::Field || self.behaviour && parameter(part);
                field && **had == Had::No
            })
            .map(|(part, _)| part.name.clone())
            .collect();
        let new = |(at, had): (usize, &Had)| {
            kept[at] && *had != Had::Same && (self.behaviour || !parameter(&self.parts[at]))
        };
        if !again && !self.behaviour && lacking.is_empty() && !had.iter().enumerate().any(new) {
            return None;
        }
        let renewal = Renewal {
            class: self.class,
            make: self.make,
            renew: module.functions.next_key(),
            behaviour: self.behaviour,
            parameters: self
                .parts
                .iter()
                .filter_map(|part| match part.kind {
                    PartKind::Parameter(_, flag) => Some((part.name.clone(), flag)),
                    _ => None,
                })
                .collect(),
            arguments: make.params.len(),
            gained,
            lacking,
        };
        let cut = self.parts.iter().zip(&kept).filter(|(_, kept)| !**kept);
        let function = without(
            make,
            cut.map(|(part, _)| part),
            &module.classes[self.class as usize],
        )?;
        Some((renewal, function))
    }

    /// The parameters that a part needs. `None` if one has to be given.
    fn needs(&self, make: &Function, regions: &[Region], at: usize) -> Option<BTreeSet<usize>> {
        let mut found = BTreeSet::new();
        let mut open = vec![at];
        while let Some(at) = open.pop() {
            for (other, part) in self.parts.iter().enumerate() {
                let PartKind::Parameter(input, default) = part.kind else {
                    continue;
                };
                let raw = make.blocks[Block(0)].params[input];
                let used = |value: &Value| *value == raw || regions[other].made.contains(value);
                if other == at || !regions[at].used.iter().any(used) {
                    continue;
                }
                default?;
                if found.insert(other) {
                    open.push(other);
                }
            }
        }
        Some(found)
    }
}

/// Whether an object has what a part of the constructor makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Had {
    No,
    /// With another type.
    Other,
    Same,
}

/// The values that the instructions of a part make and use.
struct Region {
    made: BTreeSet<Value>,
    used: BTreeSet<Value>,
}
impl Region {
    fn of(f: &Function, part: &Part) -> Self {
        let mut region = Self {
            made: BTreeSet::new(),
            used: BTreeSet::new(),
        };
        let mut seen = BTreeSet::from([part.start.0]);
        let mut open = vec![part.start];
        while let Some((block, from)) = open.pop() {
            let data = &f.blocks[block];
            if from == 0 && block != part.start.0 {
                region.made.extend(&data.params);
            }
            let last = block == part.end.0 && (block != part.start.0 || part.end.1 >= from);
            let to = if last { part.end.1 } else { data.insts.len() };
            for &inst in &data.insts[from..to] {
                region.made.insert(f.insts[inst].result);
                region.used.extend(f.insts[inst].args.iter().copied());
            }
            let Some(end) = data.end.as_ref().filter(|_| !last) else {
                continue;
            };
            region.used.extend(operands(&end.term));
            for edge in end.term.edges() {
                if seen.insert(edge.target) {
                    open.push((edge.target, 0));
                }
            }
        }
        region
    }
}

fn operands(term: &Term) -> Vec<Value> {
    let mut all: Vec<Value> = term
        .edges()
        .iter()
        .flat_map(|edge| edge.args.iter().copied())
        .collect();
    if let Term::Branch(value, _) | Term::Return(Some(value)) = term {
        all.push(*value);
    }
    all
}

/// Whether every value that is used is still made somewhere.
fn complete(f: &Function) -> bool {
    let (mut made, mut used) = (BTreeSet::new(), vec![]);
    for (block, reached) in f.blocks.values().zip(opt::reached(f, None)) {
        let Some(end) = block.end.as_ref().filter(|_| reached) else {
            continue;
        };
        made.extend(block.params.iter().copied());
        for &inst in &block.insts {
            made.insert(f.insts[inst].result);
            used.extend(f.insts[inst].args.iter().copied());
        }
        used.extend(operands(&end.term));
    }
    used.iter().all(|value| made.contains(value))
}

/// The constructor `make` for an object that is there already, which a class above has made.
pub(crate) fn beginning(make: &Function, class: &ClassLayout) -> Option<Function> {
    let mut f = without(make, std::iter::empty(), class)?;
    f.name = format!("<begin:{}>", class.name);
    Some(f)
}

/// The constructor `make` without some of its parts, for an object that it
/// gets behind its arguments.
fn without<'a>(
    make: &Function,
    cut: impl DoubleEndedIterator<Item = &'a Part>,
    class: &ClassLayout,
) -> Option<Function> {
    let mut f = make.clone();
    f.name = format!("<renew:{}>", class.name);
    // From the end, so that the places of the others stay right.
    for part in cut.rev() {
        let ((first, from), (last, to)) = (part.start, part.end);
        if first == last {
            f.blocks[first].insts.drain(from..to);
            continue;
        }
        let rest = f.blocks[last].insts.split_off(to);
        let end = f.blocks[last].end.clone();
        let data = &mut f.blocks[first];
        data.insts.truncate(from);
        data.insts.extend(rest);
        data.end = end;
    }
    let object = |&inst: &Inst| f.insts[inst].op == Op::Object;
    let at = f.blocks[Block(0)].insts.iter().position(object)?;
    let made = f.blocks[Block(0)].insts.remove(at);
    let made = f.insts[made].result;
    let ty = Type::Class(class.id);
    f.params.push(ty);
    let given = f.values.push(ValueData {
        ty,
        def: Def::Param(Block(0), f.params.len() as u32 - 1),
    });
    f.blocks[Block(0)].params.push(given);
    let put = |value: &mut Value| {
        if *value == made {
            *value = given;
        }
    };
    for inst in f.insts.values_mut() {
        inst.args.iter_mut().for_each(put);
    }
    for end in f.blocks.values_mut().filter_map(|data| data.end.as_mut()) {
        for edge in end.term.edges_mut() {
            edge.args.iter_mut().for_each(put);
        }
        if let Term::Branch(value, _) | Term::Return(Some(value)) = &mut end.term {
            put(value);
        }
    }
    complete(&f).then(|| opt::dead_code(&mut f, true))?;
    Some(f)
}
