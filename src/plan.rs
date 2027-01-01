//! Partition the DAG at synchronization points, then assign non-overlapping buffer slots.
use crate::ir::*;
use anyhow::{Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize)]
pub struct Stage {
    pub inputs: Vec<Id>,
    pub output: Id,
    pub core: Option<Id>,
    pub kind: &'static str,
    pub nodes: Vec<Id>,
}

#[derive(Debug)]
pub struct Plan<'a> {
    pub graph: &'a Graph,
    pub stages: Vec<Stage>,
    pub slots: BTreeMap<Id, usize>,
    pub slot_bytes: Vec<u64>,
}

struct Partition<'a> {
    g: &'a Graph,
    shared: Vec<bool>,
    ready: BTreeSet<Id>,
    stages: Vec<Stage>,
}

impl Partition<'_> {
    // Only fuse an epilogue if it consumes the same output element of a single core.
    fn core(&self, id: Id, root: Id, seen: &mut BTreeSet<Id>) -> Option<Id> {
        if !seen.insert(id) {
            return None;
        }
        if id != root
            && (self.shared[id]
                || self.ready.contains(&id)
                || self.g.shape(id) != self.g.shape(root))
        {
            return None;
        }
        let op = self.g.op(id);
        if op.is_core() {
            return Some(id);
        }
        if !op.is_map() {
            return None;
        }
        op.children().find_map(|x| self.core(x, root, seen))
    }
    fn collect(
        &self,
        id: Id,
        root: Id,
        core: Option<Id>,
        inside: &mut BTreeSet<Id>,
        leaves: &mut BTreeSet<Id>,
    ) {
        let op = self.g.op(id);
        if id != root
            && (self.ready.contains(&id)
                || (self.shared[id] && !matches!(op, Op::Const(_) | Op::Arange))
                || (op.is_core() && Some(id) != core))
        {
            leaves.insert(id);
        } else if inside.insert(id) {
            for x in op.children() {
                self.collect(x, root, core, inside, leaves);
            }
        }
    }

    fn visit(&mut self, id: Id) -> Result<()> {
        if self.ready.contains(&id) {
            return Ok(());
        }
        loop {
            let core = self.core(id, id, &mut BTreeSet::new());
            let (mut nodes, mut inputs) = (BTreeSet::new(), BTreeSet::new());
            self.collect(id, id, core, &mut nodes, &mut inputs);
            if inputs.len() > 7 || nodes.len() > 64 {
                // Preserve the portable limit of eight storage bindings, including the output.
                let split = nodes
                    .iter()
                    .rev()
                    .copied()
                    .find(|&x| x != id && self.g.op(x).children().next().is_some());
                let Some(split) = split else {
                    anyhow::bail!("An operator exceeds the portable binding limit")
                };
                self.visit(split)?;
                continue;
            }
            for &x in &inputs {
                self.visit(x)?;
            }
            // A dependency may have materialized a previously inline expression.
            if nodes.iter().any(|x| self.ready.contains(x)) {
                continue;
            }
            let kind = match core.map(|x| self.g.op(x)) {
                Some(Op::Matmul(..)) => "matmul",
                Some(Op::Softmax(_)) => "softmax",
                Some(Op::Reduce {
                    kind: Reduction::Max,
                    ..
                }) => "max",
                Some(Op::Reduce { .. }) => "sum",
                _ => "map",
            };
            self.stages.push(Stage {
                inputs: inputs.into_iter().collect(),
                output: id,
                core,
                kind,
                nodes: nodes.into_iter().collect(),
            });
            self.ready.insert(id);
            return Ok(());
        }
    }
}

pub fn plan(g: &Graph) -> Result<Plan<'_>> {
    let mut ready = BTreeSet::new();
    // Multiple uses of the same element inside one map are a local let, not a
    // temporary tensor. A reduction or a view starts a new indexing domain.
    let mut domain = vec![None; g.nodes.len()];
    let mut shared = vec![false; g.nodes.len()];
    for (i, &live) in g.live.iter().enumerate().rev() {
        if !live {
            continue;
        }
        if g.op(i).is_input() {
            ready.insert(i);
        }
        let parent = if shared[i] || !g.op(i).is_map() {
            i
        } else {
            domain[i].unwrap_or(i)
        };
        for x in g.op(i).children() {
            if domain[x].replace(parent).is_some_and(|old| old != parent) {
                shared[x] = true;
            }
        }
    }
    let mut p = Partition {
        g,
        shared,
        ready: ready.clone(),
        stages: vec![],
    };
    p.visit(g.output)?;
    let mut slot_bytes = Vec::new();
    let mut slots = BTreeMap::new();
    // Inputs must survive an arbitrary number of executions.
    for id in ready {
        slots.insert(id, slot_bytes.len());
        slot_bytes.push(g.shape(id).bytes());
    }
    let mut last = vec![0; g.nodes.len()];
    for (i, s) in p.stages.iter().enumerate() {
        for &x in &s.inputs {
            last[x] = i;
        }
    }
    let mut free: Vec<usize> = Vec::new();
    for (i, s) in p.stages.iter().enumerate() {
        let n = g.shape(s.output).bytes();
        let slot = if let Some((index, _)) = free
            .iter()
            .enumerate()
            .min_by_key(|&(_, &j)| slot_bytes[j].abs_diff(n))
        {
            free.swap_remove(index)
        } else {
            slot_bytes.push(n);
            slot_bytes.len() - 1
        };
        slot_bytes[slot] = slot_bytes[slot].max(n);
        slots.insert(s.output, slot);
        for &x in &s.inputs {
            ensure!(slots[&x] != slot, "Output buffer aliases an input");
            if last[x] == i && !g.op(x).is_input() {
                free.push(slots[&x]);
            }
        }
    }
    Ok(Plan {
        graph: g,
        stages: p.stages,
        slots,
        slot_bytes,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "algorithm", rename_all = "snake_case")]
pub enum Schedule {
    Map {
        threads: u32,
        lanes: u32,
    },
    Gemm {
        tile: u32,
        block: u32,
        shared: bool,
    },
    GemmVec {
        tile: u32,
        rows: u32,
        packed_a: bool,
    },
    SoftmaxRegisters {
        threads: u32,
    },
    Serial {
        threads: u32,
    },
    Tree {
        threads: u32,
    },
}

impl Schedule {
    pub fn label(self) -> String {
        match self {
            Self::Map { threads, lanes } => format!("map-{threads}x{lanes}"),
            Self::Gemm {
                tile,
                block,
                shared,
            } => format!("{}-{tile}x{block}", if shared { "tiled" } else { "direct" }),
            Self::GemmVec {
                tile,
                rows,
                packed_a,
            } => format!("{}-{tile}x{rows}", if packed_a { "packed" } else { "vec4" }),
            Self::SoftmaxRegisters { threads } => format!("softmax-reg-{threads}"),
            Self::Serial { threads } => format!("serial-{threads}"),
            Self::Tree { threads } => format!("tree-{threads}"),
        }
    }
}

impl Stage {
    pub fn baseline(&self, g: &Graph) -> Schedule {
        match self.core.map(|id| g.op(id)) {
            None => Schedule::Map {
                threads: 128,
                lanes: 1,
            },
            Some(Op::Matmul(..)) => Schedule::Gemm {
                tile: 8,
                block: 1,
                shared: false,
            },
            _ => Schedule::Tree { threads: 128 },
        }
    }
    pub fn candidates(&self, g: &Graph) -> Vec<Schedule> {
        use Schedule::*;
        let count = g.size(self.output);
        match self.core.map(|x| g.op(x)) {
            None => {
                let packed = count.is_multiple_of(4)
                    && self
                        .inputs
                        .iter()
                        .all(|&x| g.size(x) == count || g.size(x) == 1)
                    && self.nodes.iter().all(|&x| {
                        matches!(
                            g.op(x),
                            Op::Unary(..) | Op::Binary(..) | Op::Where(..) | Op::Const(_)
                        )
                    });
                let mut choices = vec![];
                for lanes in if packed { vec![4, 1] } else { vec![1] } {
                    for threads in [128, 64, 256] {
                        choices.push(Map { threads, lanes });
                    }
                }
                choices
            }
            Some(Op::Matmul(a, b)) => {
                let m = g.shape(*a).dims()[0];
                let n = g.shape(*b).last();
                let k = g.shape(*a).last();
                let mut choices = vec![];
                if n.is_multiple_of(4) && self.inputs.contains(a) && self.inputs.contains(b) {
                    if k.is_multiple_of(4) {
                        let order = if m.min(n) >= 512 {
                            [(8, 8), (8, 4), (8, 2), (16, 1)]
                        } else {
                            [(8, 2), (8, 4), (16, 1), (8, 8)]
                        };
                        for (tile, rows) in order {
                            if m >= rows {
                                choices.push(GemmVec {
                                    tile,
                                    rows,
                                    packed_a: true,
                                });
                            }
                        }
                    }
                    if a != b {
                        for (tile, rows) in [(8, 4), (16, 2), (8, 1)] {
                            if m >= rows {
                                choices.push(GemmVec {
                                    tile,
                                    rows,
                                    packed_a: false,
                                });
                            }
                        }
                    }
                }
                if m.min(n) >= 16 && k >= 8 {
                    choices.extend([
                        Gemm {
                            tile: 16,
                            block: 2,
                            shared: true,
                        },
                        Gemm {
                            tile: 8,
                            block: 4,
                            shared: true,
                        },
                        Gemm {
                            tile: 16,
                            block: 1,
                            shared: true,
                        },
                        Gemm {
                            tile: 8,
                            block: 2,
                            shared: false,
                        },
                    ]);
                }
                choices.push(Gemm {
                    tile: 8,
                    block: 1,
                    shared: false,
                });
                choices.push(Gemm {
                    tile: 8,
                    block: 1,
                    shared: true,
                });
                choices
            }
            Some(op) => {
                let width = match op {
                    Op::Reduce { width, .. } => *width,
                    Op::Softmax(x) => g.shape(*x).last(),
                    _ => unreachable!(),
                };
                let mut choices = vec![
                    Tree { threads: 128 },
                    Tree { threads: 64 },
                    Tree { threads: 256 },
                    Tree { threads: 32 },
                ];
                if width < 128 {
                    choices.swap(0, 3);
                }
                if matches!(op, Op::Softmax(_)) {
                    for threads in [256, 128, 64, 32] {
                        if width <= threads * 4 && (width > threads / 2 || threads == 32) {
                            choices.insert(0, SoftmaxRegisters { threads });
                        }
                    }
                }
                if width <= 4096 {
                    choices.push(Serial { threads: 64 });
                    if width <= 32 {
                        let last = choices.len() - 1;
                        choices.swap(0, last);
                    }
                }
                choices
            }
        }
    }
}
