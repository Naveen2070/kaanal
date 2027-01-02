//! The topology graph: nodes, edges, and all semantic validation of the config.
//!
//! [`Topology::build`] turns a parsed [`Config`] into a validated graph the executor can
//! walk: at most one gateway (R1.23) and one auth node (X2), the caller → dependency edge table (R1.24), no
//! unknown, self or duplicate edges, no cycles (R2.7), and op/cache costs completed from
//! flavor presets (R1.25). Anything the executor would silently ignore or misinterpret is
//! rejected at load with a named error (R6.1).

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::num::NonZeroU32;
use std::time::Duration;

use indexmap::IndexMap;

use crate::balance::Balance;
use crate::config::{
    ConcurrencyConfig, Config, Hold, Memory, NodeConfig, NodeKind, RateLimitConfig, StepConfig,
};
use crate::diagnostics::{Located, PathSeg, keys};
use crate::dist::Dist;
use crate::presets;

/// Index of a node in [`Topology::nodes`].
pub type NodeId = usize;

/// A runtime node with its costs resolved to distributions.
#[derive(Debug, Clone)]
pub struct Node {
    /// Node name from `kaanal.yaml`.
    pub name: String,
    /// The node's kind.
    pub kind: NodeKind,
    /// Flavor label (`nginx`, `postgres`, `redis`, …).
    pub flavor: Option<String>,
    /// `OpenAPI` spec file (service and monolith nodes).
    pub spec: Option<String>,
    /// Processing-time distribution (zero when unconfigured).
    pub proc: Dist,
    /// Op costs, indexed by `Op as usize`: read, write, scan. Databases always; monoliths
    /// with `ops` or a `flavor` (inline ops, walked by chains from A2).
    pub ops: Option<[Dist; 3]>,
    /// Hit ratio and hit/miss costs of a cache node, presets applied (walked from A2).
    pub cache: Option<CacheModel>,
    /// Slots, queue and overflow status of this node's own hops; `None` = unlimited. With a
    /// `memory:` the slot count is already the lower of `concurrency` and what the memory holds.
    pub admission: Option<Admission>,
    /// The node's memory limit (step 8M), when it sets one; [`Memory::slots`] is the most requests
    /// it holds at once and is folded into `admission`.
    pub memory: Option<Memory>,
    /// `Some(restart)` when the node's memory is what limits its slots **and** `on_limit: kill`
    /// (step 8K): a request refused for lack of memory kills the copy, which stays down for this
    /// long. `None` for a node that refuses.
    pub oom_restart: Option<Duration>,
    /// Token-bucket rate limit, one token per visit (see the replay engine); `None` = none.
    pub rate_limit: Option<RateLimit>,
    /// Per-call deadline (B2a Z2): queue wait, own work and everything downstream; `None` = none.
    pub timeout: Option<Duration>,
    /// Copies of this node (1 to 64); each has its own slots, queue, pool and rate limit.
    pub replicas: u16,
    /// How traffic entering this node picks a replica (an edge may override it).
    pub balance: Balance,
    /// What a slot of this node covers: its own work only, or everything it calls too. Only a
    /// node with slots (an `admission`) can hold anything; for the others it changes nothing.
    pub hold: Hold,
    /// How a load balancer picks the component a call goes to; the default for every other kind.
    pub spread: Balance,
    /// How long a load balancer keeps sending to a downed copy before it notices (step 7d); zero for
    /// every other kind.
    pub detect: Duration,
    /// CPUs the copy's own work (`Proc` and `Op` hops) shares, in millicores (`500` = half a core);
    /// `None` = no sharing, every hop runs at its drawn time (step 8, RULES 101).
    pub cpu: Option<u32>,
    /// Network card in bytes per second as `(send, receive)`; `None` = unlimited that way. Each
    /// replica has its own pair of pipes.
    pub bandwidth: (Option<u64>, Option<u64>),
    /// Extra processing time per KB of payload, request and response each, once per body
    /// (zero when unconfigured).
    pub per_kb: Dist,
    /// Named chains of a service or monolith (`chains:`), compiled by [`crate::chain::compile`].
    pub chains: IndexMap<String, Vec<StepConfig>>,
    /// The node's own `locale:` tag (shape checked at parse); the server resolves the pack.
    pub locale: Option<String>,
}

/// Admission control of a node: how many own hops run at once and what the others do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admission {
    /// Own hops that run at once (at least 1).
    pub slots: u32,
    /// Waiting places; `None` = unbounded queue.
    pub queue: Option<u32>,
    /// Status of the failure when the queue is full (500 to 504).
    pub overflow_status: u16,
}

/// A token bucket in integer nanoseconds (see [`crate::replay::Bucket`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimit {
    /// Time to refill one token, at least 1 ns.
    pub interval_ns: u64,
    /// Tokens the bucket holds when full, at least 1.
    pub burst: u32,
}

/// **Private.** A node's admission control: a pool, or `concurrency` in either form.
/// (Both together is a load error in `Config::from_yaml`; a hand-built `Config` gets the pool.)
pub(crate) fn admission_of(n: &NodeConfig) -> Option<Admission> {
    match (n.pool(), n.concurrency()) {
        (Some(p), _) => Some(Admission {
            slots: p.size.get(),
            queue: Some(p.queue),
            overflow_status: p.overflow_status,
        }),
        (None, Some(ConcurrencyConfig::Slots(s))) => Some(Admission {
            slots: s.get(),
            queue: None,
            overflow_status: 503,
        }),
        (None, Some(ConcurrencyConfig::Bounded(b))) => Some(Admission {
            slots: b.limit.get(),
            queue: Some(b.queue),
            overflow_status: b.overflow_status,
        }),
        (None, None) => None,
    }
}

/// **Private.** The admission with a memory limit folded in (step 8M): the copy holds at most
/// `memory.slots()` requests at once, so the slot count is the lower of that and `concurrency`. A node
/// with no admission of its own refuses what does not fit at once (queue 0, 503): memory does not
/// wait. Nothing changes for a node with no memory.
pub(crate) fn with_memory(adm: Option<Admission>, memory: Option<&Memory>) -> Option<Admission> {
    let Some(m) = memory else { return adm };
    let cap = m.slots().max(1);
    match adm {
        Some(a) => Some(Admission {
            slots: a.slots.min(cap),
            ..a
        }),
        None => Some(Admission {
            slots: cap,
            queue: Some(0),
            overflow_status: 503,
        }),
    }
}

/// **Private.** `rps` as a whole-nanosecond token interval, rounded to the nearest ns.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "load checks bound rps to (0, 1e9] and burst / rps to a year, so the interval is 1 ns to 3.2e16 ns"
)]
pub(crate) fn rate_limit_of(r: &RateLimitConfig) -> RateLimit {
    RateLimit {
        interval_ns: ((1e9 / r.rps).round() as u64).max(1),
        burst: r.burst.get(),
    }
}

/// A cache node's behaviour.
#[derive(Debug, Clone, PartialEq)]
pub struct CacheModel {
    /// Probability that a lookup hits, 0..=1.
    pub hit_ratio: f64,
    /// Cost of a hit.
    pub hit: Dist,
    /// Cost of finding out it is a miss.
    pub miss: Dist,
}

/// The id of an edge: its index in [`Topology::edges`] (the config order).
pub type EdgeId = usize;

/// A dependency between two nodes, caller → dependency.
#[derive(Debug, Clone)]
pub struct Edge {
    /// Calling node.
    pub from: NodeId,
    /// Called node.
    pub to: NodeId,
    /// Network latency distribution on this edge (zero when unconfigured).
    pub net: Dist,
    /// Calls per request along this edge (FR-TOP-02); used by chains from A2.
    pub calls: NonZeroU32,
    /// Share of requests that take this edge (above 0, at most 1, default 1): the default of the
    /// `call:` steps over it.
    pub prob: f64,
    /// How calls over this edge pick a replica of the callee; overrides the callee's own.
    pub balance: Option<Balance>,
    /// Link capacity in bytes per second; `None` = unlimited (and no link hop).
    pub bandwidth: Option<u64>,
    /// Request body size a call over this edge carries; `None` = pass the incoming size on.
    pub sends: Option<u64>,
    /// Response body size a call over this edge brings back; `None` = pass the incoming size on.
    pub returns: Option<u64>,
    /// Whether a response over this edge streams (RULES 71); `None` = the default for the callee.
    pub stream: Option<crate::config::StreamMode>,
    /// Probability a packet on this wire is lost (RULES 74); 0 = off.
    pub loss: f64,
    /// Permille of its size a compressed response keeps on the wire; 1000 = uncompressed.
    pub compress_permille: u16,
    /// TLS and keep-alive of the connections this edge's calls ride (RULES 68).
    pub conn: crate::config::Conn,
    /// What a failed call over this edge does about it (RULES 82-84); `None` = no retry.
    pub retry: Option<crate::config::RetryConfig>,
    /// What happens to a call's work when its caller gives up on it (RULES 88).
    pub abandon: crate::config::Abandon,
    /// The circuit breaker on this edge (step 7c); `None` = none.
    pub breaker: Option<crate::config::BreakerConfig>,
    /// How long the caller keeps sending to a downed copy of the callee before it notices (step 7d);
    /// `None` = the calling balancer's own, else zero.
    pub detect: Option<Duration>,
}

/// A validated topology graph.
#[derive(Debug, Clone)]
pub struct Topology {
    /// All nodes; a [`NodeId`] indexes this vector.
    pub nodes: Vec<Node>,
    /// All edges, in config order.
    pub edges: Vec<Edge>,
    /// The gateway, if the topology has one (at most one, R1.23).
    pub gateway: Option<NodeId>,
    /// The auth node, if the topology has one (at most one, X2); it owns the built-in
    /// `POST /login` and `GET /.well-known/jwks.json` routes.
    pub auth: Option<NodeId>,
    /// Header bytes `(request, response)` every wire transfer and HTTP node size cost carries.
    pub header_bytes: (u64, u64),
    /// **Private.** name → id lookup.
    index: HashMap<String, NodeId>,
}

/// Why a topology was rejected. Every variant renders as human prose via `Display`.
#[derive(Debug, Clone, PartialEq)]
pub enum TopologyError {
    /// An edge references a node that does not exist.
    UnknownNode {
        /// 0-based index of the offending edge in `edges:`.
        edge: usize,
        /// The unknown node name.
        name: String,
    },
    /// A second gateway; carries its name.
    SecondGateway(String),
    /// A second auth node; carries its name.
    SecondAuth(String),
    /// No gateway, service, monolith or auth node: requests have nowhere to enter.
    NoEntry,
    /// More edges than a link hop can name (`u16`, which keeps a hop at 48 bytes).
    TooManyEdges(usize),
    /// An edge from a node to itself.
    SelfLoop {
        /// 0-based index of the offending edge.
        edge: usize,
        /// The node's name.
        name: String,
    },
    /// The same caller → dependency pair twice.
    DuplicateEdge {
        /// 0-based index of the repeated edge.
        edge: usize,
        /// Caller name.
        from: String,
        /// Dependency name.
        to: String,
    },
    /// An edge `prob` outside 0 (exclusive) to 1: a config built in code skips the loader check.
    BadProb {
        /// 0-based index of the offending edge.
        edge: usize,
        /// The value.
        prob: f64,
    },
    /// The graph is not a DAG; carries the cycle as node names (`a -> b -> a`).
    Cycle(Vec<String>),
    /// A caller → dependency pair outside the R1.24 table.
    ForbiddenEdge {
        /// 0-based index of the offending edge.
        edge: usize,
        /// Caller name.
        from: String,
        /// Dependency name.
        to: String,
        /// Caller kind.
        from_kind: NodeKind,
        /// Dependency kind.
        to_kind: NodeKind,
    },
    /// A database (or monolith with inline ops) missing an op and no flavor to fill it.
    MissingOps(String),
    /// A cache missing `hit_ratio`, `hit` or `miss` and no flavor to fill it.
    MissingCache(String),
    /// With a gateway, a node with an `OpenAPI` spec but no edge from the gateway.
    MissingGatewayEdge(String),
}

impl fmt::Display for TopologyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TopologyError::UnknownNode { edge, name } => {
                write!(f, "edge #{edge}: unknown node '{name}'")
            }
            TopologyError::SecondGateway(n) => {
                write!(f, "node '{n}': a topology has at most one gateway")
            }
            TopologyError::SecondAuth(n) => {
                write!(f, "node '{n}': a topology has at most one auth node")
            }
            TopologyError::TooManyEdges(n) => write!(f, "{n} edges: at most {} are supported", u16::MAX),
            TopologyError::NoEntry => f.write_str(
                "a topology needs a gateway, a service, a monolith or an auth node (requests enter there)",
            ),
            TopologyError::SelfLoop { edge, name } => {
                write!(f, "edge #{edge}: '{name}' cannot call itself")
            }
            TopologyError::DuplicateEdge { edge, from, to } => {
                write!(f, "edge #{edge}: duplicate edge '{from}' -> '{to}'")
            }
            TopologyError::BadProb { edge, prob } => write!(
                f,
                "edge #{edge}: prob must be above 0 and at most 1 (got {prob})"
            ),
            TopologyError::Cycle(path) => write!(f, "cycle: {}", path.join(" -> ")),
            TopologyError::ForbiddenEdge {
                edge,
                from,
                to,
                from_kind,
                to_kind,
            } => {
                let allowed: Vec<&str> = callees(*from_kind)
                    .iter()
                    .copied()
                    .map(NodeKind::as_str)
                    .collect();
                let allowed = if allowed.is_empty() {
                    "nothing".to_string()
                } else {
                    allowed.join(", ")
                };
                write!(
                    f,
                    "edge #{edge}: {from_kind} '{from}' cannot call {to_kind} '{to}'; {from_kind} may call: {allowed}"
                )
            }
            TopologyError::MissingOps(n) => write!(
                f,
                "node '{n}' needs ops: read, write and scan (or a flavor: postgres, mysql, mariadb, sqlserver, oracle, mongodb, neo4j, cassandra or dynamodb)"
            ),
            TopologyError::MissingCache(n) => write!(
                f,
                "cache node '{n}' needs hit_ratio, hit and miss (or a flavor: redis, memcached or valkey)"
            ),
            TopologyError::MissingGatewayEdge(n) => {
                write!(
                    f,
                    "node '{n}' has an OpenAPI spec but no edge from the gateway"
                )
            }
        }
    }
}

impl TopologyError {
    /// This error with its place in `kaanal.yaml`: the edge entry (or the unknown name in
    /// it), the edge that closes a cycle, the node, or `nodes` itself.
    pub fn located(&self, cfg: &Config) -> Located {
        let edge = |i: usize| vec![PathSeg::Key("edges".into()), PathSeg::Index(i)];
        let path = match self {
            TopologyError::UnknownNode { edge: i, name } => {
                let field = if cfg.edges.get(*i).is_some_and(|e| e.from == *name) {
                    "from"
                } else {
                    "to"
                };
                let mut p = edge(*i);
                p.push(PathSeg::Key(field.into()));
                p
            }
            TopologyError::SelfLoop { edge: i, .. }
            | TopologyError::DuplicateEdge { edge: i, .. }
            | TopologyError::BadProb { edge: i, .. }
            | TopologyError::ForbiddenEdge { edge: i, .. } => edge(*i),
            TopologyError::Cycle(names) => match names.as_slice() {
                [.., from, to] => cfg
                    .edges
                    .iter()
                    .position(|e| &e.from == from && &e.to == to)
                    .map_or_else(|| keys(&["edges"]), edge),
                _ => keys(&["edges"]),
            },
            TopologyError::SecondGateway(n)
            | TopologyError::SecondAuth(n)
            | TopologyError::MissingOps(n)
            | TopologyError::MissingCache(n)
            | TopologyError::MissingGatewayEdge(n) => keys(&["nodes", n]),
            TopologyError::NoEntry => keys(&["nodes"]),
            TopologyError::TooManyEdges(_) => keys(&["edges"]),
        };
        Located::new(path, self.to_string())
    }
}

impl std::error::Error for TopologyError {}

impl NodeKind {
    /// R1.24: the kinds a node of this kind may call. Studio reads this table (it is in the draft
    /// view's `kinds`), so the page offers only wires the draft will accept.
    pub fn callees(self) -> &'static [NodeKind] {
        callees(self)
    }
}

/// **Private.** R1.24: the kinds a node of kind `from` may call.
fn callees(from: NodeKind) -> &'static [NodeKind] {
    match from {
        NodeKind::Gateway => &[
            NodeKind::Service,
            NodeKind::Monolith,
            NodeKind::Auth,
            NodeKind::LoadBalancer,
        ],
        NodeKind::Service | NodeKind::Monolith => &[
            NodeKind::Service,
            NodeKind::Monolith,
            NodeKind::Database,
            NodeKind::Cache,
            NodeKind::ExternalApi,
            NodeKind::Auth,
            NodeKind::LoadBalancer,
            NodeKind::Storage,
        ],
        NodeKind::Auth => &[
            NodeKind::Service,
            NodeKind::Monolith,
            NodeKind::Database,
            NodeKind::Cache,
            NodeKind::ExternalApi,
            NodeKind::LoadBalancer,
            NodeKind::Storage,
        ],
        // a balancer fronts any tier, another balancer too; not a cache (a lookup is a step of
        // its caller) and not the gateway
        NodeKind::LoadBalancer => &[
            NodeKind::Service,
            NodeKind::Monolith,
            NodeKind::Database,
            NodeKind::ExternalApi,
            NodeKind::Auth,
            NodeKind::LoadBalancer,
            NodeKind::Storage,
        ],
        NodeKind::Database | NodeKind::Cache | NodeKind::ExternalApi | NodeKind::Storage => &[],
    }
}

/// **Private.** Kinds a request can enter at when there is no gateway.
fn is_entry(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Service | NodeKind::Monolith)
}

/// **Private.** A node's op costs: the user's values, gaps filled from the flavor
/// preset (R1.25). Databases always have ops; monoliths when they set `ops` or `flavor`.
fn ops_of(name: &str, n: &NodeConfig) -> Result<Option<[Dist; 3]>, TopologyError> {
    let (flavor, ops) = match n {
        NodeConfig::Database(d) => (d.flavor, d.ops.as_ref()),
        NodeConfig::Monolith(m) if m.ops.is_some() || m.flavor.is_some() => {
            (m.flavor, m.ops.as_ref())
        }
        _ => return Ok(None),
    };
    let ops = presets::resolve_ops(flavor, ops)
        .ok_or_else(|| TopologyError::MissingOps(name.to_string()))?;
    Ok(Some(ops.map(|d| Dist::from_config(Some(&d)))))
}

/// **Private.** A cache node's model: the user's values, gaps filled from its flavor.
fn cache_of(name: &str, n: &NodeConfig) -> Result<Option<CacheModel>, TopologyError> {
    let NodeConfig::Cache(c) = n else {
        return Ok(None);
    };
    let p =
        presets::resolve_cache(c).ok_or_else(|| TopologyError::MissingCache(name.to_string()))?;
    Ok(Some(CacheModel {
        hit_ratio: p.hit_ratio,
        hit: Dist::from_config(Some(&p.hit)),
        miss: Dist::from_config(Some(&p.miss)),
    }))
}

impl Topology {
    /// Builds and validates the graph.
    ///
    /// Checks, in order: per node, op and cache costs complete (presets fill gaps) and at
    /// most one gateway and one auth node; without a gateway, at least one service, monolith or auth node; per edge,
    /// both ends exist, no self edge, no duplicate; the graph is a DAG; every edge is in
    /// the R1.24 table; with a gateway, every service/monolith with a spec has an edge
    /// from it. The cycle check runs before the table so a cycle is reported as one.
    ///
    /// # Errors
    /// Returns the first [`TopologyError`] found; nothing is half-built.
    #[expect(
        clippy::too_many_lines,
        reason = "one linear validation pass; one line over after the auth-node check"
    )]
    pub fn build(cfg: &Config) -> Result<Topology, TopologyError> {
        let mut nodes = Vec::new();
        let mut index = HashMap::new();
        let mut gateway = None;
        let mut auth = None;
        for (name, n) in &cfg.nodes {
            let id = nodes.len();
            if n.kind() == NodeKind::Gateway {
                if gateway.is_some() {
                    return Err(TopologyError::SecondGateway(name.clone()));
                }
                gateway = Some(id);
            }
            if n.kind() == NodeKind::Auth {
                if auth.is_some() {
                    return Err(TopologyError::SecondAuth(name.clone()));
                }
                auth = Some(id);
            }
            let ops = ops_of(name, n)?;
            let cache = cache_of(name, n)?;
            index.insert(name.clone(), id);
            nodes.push(Node {
                name: name.clone(),
                kind: n.kind(),
                flavor: n.flavor().map(str::to_string),
                spec: n.spec().map(str::to_string),
                proc: Dist::from_config(n.proc()),
                ops,
                cache,
                admission: with_memory(admission_of(n), n.memory().as_ref()),
                memory: n.memory(),
                oom_restart: n.memory().and_then(|m| {
                    // memory is the limit only when it is what the slot count came to
                    let binds = with_memory(admission_of(n), Some(&m))
                        .is_some_and(|a| a.slots == m.slots().max(1));
                    (m.on_limit == crate::config::OnLimit::Kill && binds).then_some(m.restart)
                }),
                rate_limit: n.rate_limit().map(rate_limit_of),
                timeout: n.timeout(),
                replicas: n.replicas(),
                balance: n.balance().cloned().unwrap_or_default(),
                hold: n.hold(),
                spread: n.spread().cloned().unwrap_or_default(),
                detect: n.detect(),
                cpu: n.cpu().map(crate::config::CpuConfig::millicores),
                bandwidth: n.bandwidth(),
                per_kb: match n {
                    // storage: the size term is 1024 / throughput seconds per KB (RULES 61)
                    NodeConfig::Storage(s) => Dist::from_config(s.per_kb().as_ref()),
                    _ => Dist::from_config(n.per_kb()),
                },
                chains: n.chains().cloned().unwrap_or_default(),
                locale: n.locale().map(str::to_string),
            });
        }
        // X11: an auth node alone is a valid topology (a frontend and its login mock).
        if gateway.is_none()
            && !nodes
                .iter()
                .any(|n| is_entry(n.kind) || n.kind == NodeKind::Auth)
        {
            return Err(TopologyError::NoEntry);
        }

        if cfg.edges.len() > usize::from(u16::MAX) {
            return Err(TopologyError::TooManyEdges(cfg.edges.len()));
        }
        let mut edges: Vec<Edge> = Vec::new();
        let mut seen = HashSet::new();
        for (i, e) in cfg.edges.iter().enumerate() {
            let look = |name: &String| {
                index
                    .get(name)
                    .copied()
                    .ok_or_else(|| TopologyError::UnknownNode {
                        edge: i,
                        name: name.clone(),
                    })
            };
            let (from, to) = (look(&e.from)?, look(&e.to)?);
            if from == to {
                return Err(TopologyError::SelfLoop {
                    edge: i,
                    name: e.from.clone(),
                });
            }
            if !seen.insert((from, to)) {
                return Err(TopologyError::DuplicateEdge {
                    edge: i,
                    from: e.from.clone(),
                    to: e.to.clone(),
                });
            }
            let prob = e.prob.unwrap_or(1.0);
            if !crate::config::prob_ok(prob) {
                return Err(TopologyError::BadProb { edge: i, prob });
            }
            edges.push(Edge {
                from,
                to,
                net: Dist::from_config(e.net.as_ref()),
                calls: e.calls,
                prob,
                balance: e.balance.clone(),
                bandwidth: e.bandwidth,
                sends: e.sends,
                returns: e.returns,
                stream: e.stream,
                loss: e.loss.unwrap_or(0.0),
                compress_permille: crate::config::compress_permille(e.compress),
                conn: crate::config::Conn {
                    tls: e.tls,
                    keepalive: e.keepalive,
                },
                retry: e.retry.clone(),
                abandon: e.abandon,
                breaker: e.breaker,
                detect: e.detect,
            });
        }

        let topo = Topology {
            nodes,
            edges,
            gateway,
            auth,
            header_bytes: cfg.header_bytes.map_or(
                crate::config::DEFAULT_HEADER_BYTES,
                crate::config::HeaderBytes::pair,
            ),
            index,
        };
        topo.check_cycles()?;

        for (i, e) in topo.edges.iter().enumerate() {
            let (from, to) = (&topo.nodes[e.from], &topo.nodes[e.to]);
            if !callees(from.kind).contains(&to.kind) {
                return Err(TopologyError::ForbiddenEdge {
                    edge: i,
                    from: from.name.clone(),
                    to: to.name.clone(),
                    from_kind: from.kind,
                    to_kind: to.kind,
                });
            }
        }

        if let Some(gw) = topo.gateway {
            for (id, n) in topo.nodes.iter().enumerate() {
                if is_entry(n.kind) && n.spec.is_some() && topo.edge(gw, id).is_none() {
                    return Err(TopologyError::MissingGatewayEdge(n.name.clone()));
                }
            }
        }
        Ok(topo)
    }

    /// Looks up a node by name.
    pub fn id(&self, name: &str) -> Option<NodeId> {
        self.index.get(name).copied()
    }

    /// Iterates over the edges leaving a node, in config order.
    pub fn out_edges(&self, id: NodeId) -> impl Iterator<Item = &Edge> {
        self.edges.iter().filter(move |e| e.from == id)
    }

    /// The id of the edge between two nodes: its index in `edges`, which is the config order.
    pub fn edge_id(&self, from: NodeId, to: NodeId) -> Option<EdgeId> {
        self.edges.iter().position(|e| e.from == from && e.to == to)
    }

    /// Whether any edge has a `bandwidth` or any node a `per_kb`: only then does a payload size
    /// change a plan. False by default, so existing configs plan exactly as before.
    pub fn payload_costs(&self) -> bool {
        self.edges.iter().any(|e| e.bandwidth.is_some())
            || self.nodes.iter().any(|n| {
                n.per_kb != Dist::ZERO || n.bandwidth.0.is_some() || n.bandwidth.1.is_some()
            })
    }

    /// Finds the edge between two specific nodes, if any.
    pub fn edge(&self, from: NodeId, to: NodeId) -> Option<&Edge> {
        self.edges.iter().find(|e| e.from == from && e.to == to)
    }

    /// **Private.** Iterative DFS cycle check with 3-colour marking (R6.12: an explicit
    /// stack, so a long chain of services cannot overflow the call stack). Edges are
    /// visited in config order, so the reported cycle is deterministic.
    fn check_cycles(&self) -> Result<(), TopologyError> {
        let mut out: Vec<Vec<NodeId>> = vec![Vec::new(); self.nodes.len()];
        for e in &self.edges {
            out[e.from].push(e.to);
        }
        // state: 0 = unvisited, 1 = on the current path, 2 = done
        let mut state = vec![0u8; self.nodes.len()];
        for start in 0..self.nodes.len() {
            if state[start] != 0 {
                continue;
            }
            // (node, index of its next edge to try); the stack is the current path.
            let mut stack: Vec<(NodeId, usize)> = vec![(start, 0)];
            state[start] = 1;
            while let Some(&(n, next)) = stack.last() {
                let Some(&to) = out[n].get(next) else {
                    state[n] = 2;
                    stack.pop();
                    continue;
                };
                if let Some(top) = stack.last_mut() {
                    top.1 += 1;
                }
                match state[to] {
                    2 => {}
                    1 => {
                        let from = stack.iter().position(|&(p, _)| p == to).unwrap_or(0);
                        let mut names: Vec<String> = stack[from..]
                            .iter()
                            .map(|&(p, _)| self.nodes[p].name.clone())
                            .collect();
                        names.push(self.nodes[to].name.clone());
                        return Err(TopologyError::Cycle(names));
                    }
                    _ => {
                        state[to] = 1;
                        stack.push((to, 0));
                    }
                }
            }
        }
        Ok(())
    }
}
