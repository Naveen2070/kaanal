//! A scenario's `limits:`: checking them, folding them along the stack and applying them to a
//! topology.

use indexmap::IndexMap;

use super::{ScenarioError, err};
use crate::config::{ConcurrencyConfig, LimitEntry, OnLimit};
use crate::diagnostics::PathSeg;
use crate::topology::{Admission, NodeId, Topology, rate_limit_of, with_memory};

/// **Private.** Where the error of entry `i` (and perhaps one of its fields) is.
fn at(i: usize, field: Option<&str>) -> Vec<PathSeg> {
    let mut p = vec![PathSeg::Key("limits".into()), PathSeg::Index(i)];
    p.extend(field.map(|f| PathSeg::Key(f.into())));
    p
}

/// **Private.** The checks that need no topology.
pub(super) fn shape(entries: &[LimitEntry]) -> Result<(), ScenarioError> {
    for (i, e) in entries.iter().enumerate() {
        if e.concurrency.is_none() && e.pool.is_none() && e.rate_limit.is_none() {
            return Err(err(
                at(i, None),
                false,
                "entry sets nothing (add concurrency, pool or rate_limit)".into(),
            ));
        }
        if e.concurrency.is_some() && e.pool.is_some() {
            return Err(err(
                at(i, Some("pool")),
                false,
                "an entry sets both pool and concurrency; use one".into(),
            ));
        }
        if let Some(rl) = &e.rate_limit
            && f64::from(rl.burst.get()) / rl.rps > 365.0 * 86_400.0
        {
            return Err(err(
                at(i, Some("rate_limit")),
                false,
                "rate_limit burst / rps is over 365 days (lower burst or raise rps)".into(),
            ));
        }
        if let Some(j) = entries[..i].iter().position(|o| o.node == e.node) {
            return Err(err(
                at(i, None),
                false,
                format!("entry has the same node as limits[{j}]; merge them into one"),
            ));
        }
    }
    Ok(())
}

/// The capacity overrides of one scenario, or of a whole stack, by node.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LimitLayer {
    map: IndexMap<NodeId, LimitEntry>,
}

/// **Private.** Checks each entry against the topology and keys it by node.
pub(super) fn resolve(
    entries: &[LimitEntry],
    topo: &Topology,
) -> Result<LimitLayer, ScenarioError> {
    let mut out = LimitLayer::default();
    for (i, e) in entries.iter().enumerate() {
        let Some(id) = topo.id(&e.node) else {
            let mut error = err(
                at(i, Some("node")),
                true,
                format!("unknown node '{}'", e.node),
            );
            error.not_found = true;
            return Err(error);
        };
        let kind = topo.nodes[id].kind;
        if e.pool.is_some() && !kind.has_pool() {
            return Err(err(
                at(i, Some("pool")),
                false,
                format!(
                    "'{}' cannot have a pool (only database and external-api can)",
                    e.node
                ),
            ));
        }
        out.map.insert(id, e.clone());
    }
    Ok(out)
}

impl LimitLayer {
    /// How many nodes it overrides.
    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Whether it overrides nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The entries, in the order first set.
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, &LimitEntry)> {
        self.map.iter().map(|(id, e)| (*id, e))
    }

    /// Adds an entry for `node`, replacing the fields it sets. Slots are one field: `pool` and
    /// `concurrency` replace each other.
    pub fn set(&mut self, node: NodeId, e: &LimitEntry) {
        let Some(old) = self.map.get_mut(&node) else {
            self.map.insert(node, e.clone());
            return;
        };
        if e.concurrency.is_some() || e.pool.is_some() {
            old.concurrency.clone_from(&e.concurrency);
            old.pool.clone_from(&e.pool);
        }
        if e.rate_limit.is_some() {
            old.rate_limit.clone_from(&e.rate_limit);
        }
    }

    /// Lays `upper` over this one.
    pub fn overlay(&mut self, upper: &LimitLayer) {
        for (id, e) in upper.iter() {
            self.set(id, e);
        }
    }
}

/// **Private.** The admission an entry asks for, if it sets the slots.
fn admission(e: &LimitEntry) -> Option<Admission> {
    let bounded = |slots: u32, queue: u32, overflow_status: u16| Admission {
        slots,
        queue: Some(queue),
        overflow_status,
    };
    match (&e.pool, &e.concurrency) {
        (Some(p), _) => Some(bounded(p.size.get(), p.queue, p.overflow_status)),
        (None, Some(ConcurrencyConfig::Bounded(b))) => {
            Some(bounded(b.limit.get(), b.queue, b.overflow_status))
        }
        (None, Some(ConcurrencyConfig::Slots(s))) => Some(Admission {
            slots: s.get(),
            queue: None,
            overflow_status: 503,
        }),
        (None, None) => None,
    }
}

impl Topology {
    /// This topology with the overrides applied. A memory limit still caps the slots.
    #[must_use]
    pub fn with_limits(&self, limits: &LimitLayer) -> Topology {
        let mut out = self.clone();
        for (id, e) in limits.iter() {
            let Some(node) = out.nodes.get_mut(id) else {
                continue;
            };
            if let Some(a) = admission(e) {
                node.admission = with_memory(Some(a), node.memory.as_ref());
                // memory restarts a copy only when it is what the slot count came to
                node.oom_restart = node.memory.and_then(|m| {
                    let binds = node
                        .admission
                        .as_ref()
                        .is_some_and(|a| a.slots == m.slots().max(1));
                    (m.on_limit == OnLimit::Kill && binds).then_some(m.restart)
                });
            }
            if let Some(rl) = &e.rate_limit {
                node.rate_limit = Some(rate_limit_of(rl));
            }
        }
        out
    }
}
