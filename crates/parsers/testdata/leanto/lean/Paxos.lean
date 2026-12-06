import Leanto

/-!
# Single-decree Paxos

Each node is proposer, acceptor and learner. `step` is the whole protocol: a
pure transition from a node and an event to the new node and the packets to
send. The host owns the network, the clock, and storage.

`simulate` is a deterministic cluster: a seeded scheduler delivers, drops and
reorders packets and fires timeouts. It is ordinary Lean too, so leanto
generates it, and the generated cluster can be compared run for run with this
one.

Written as a Lean programmer would write it, not to fit leanto's current
subset: what leanto fails on here is the next work.
-/

namespace Examples.Paxos

abbrev NodeId := Nat
abbrev Value := String

/-- Ballots are ordered by round, then by node id, so two proposers never
share one. -/
@[leanto] structure Ballot where
  round : Nat
  node : NodeId
  deriving BEq, Repr, Inhabited

def Ballot.lt (a b : Ballot) : Bool :=
  a.round < b.round || (a.round == b.round && a.node < b.node)

def Ballot.le (a b : Ballot) : Bool := a == b || a.lt b

@[leanto] inductive Msg where
  | prepare (b : Ballot)
  /-- A promise not to accept ballots below `b`, with the highest proposal
  this acceptor has accepted, if any. -/
  | promise (b : Ballot) (accepted : Option (Ballot × Value))
  | nack (b : Ballot) (promised : Ballot)
  | accept (b : Ballot) (v : Value)
  | accepted (b : Ballot)
  | decided (v : Value)
  deriving Repr, Inhabited

@[leanto] structure Packet where
  src : NodeId
  dst : NodeId
  msg : Msg
  deriving Repr, Inhabited

@[leanto] inductive Phase where
  | idle
  | preparing
  | accepting (v : Value)
  | done
  deriving Repr, BEq

@[leanto] structure Node where
  id : NodeId
  peers : List NodeId
  -- acceptor
  promised : Option Ballot := none
  accepted : Option (Ballot × Value) := none
  -- proposer
  ballot : Ballot := ⟨0, id⟩
  proposal : Option Value := none
  phase : Phase := .idle
  promises : List (NodeId × Option (Ballot × Value)) := []
  acks : List NodeId := []
  maxRound : Nat := 0
  -- learner
  chosen : Option Value := none
  deriving Repr

@[leanto] inductive Event where
  | propose (v : Value)
  | timeout
  | recv (p : Packet)
  deriving Repr

@[leanto] def Node.init (id : NodeId) (peers : List NodeId) : Node := { id, peers }

def quorum (n : Node) : Nat := n.peers.length / 2 + 1

def broadcast (n : Node) (m : Msg) : List Packet :=
  n.peers.map fun dst => { src := n.id, dst, msg := m }

def reply (n : Node) (dst : NodeId) (m : Msg) : List Packet := [{ src := n.id, dst, msg := m }]

/-- The value to propose after a quorum of promises: the one accepted with
the highest ballot, else our own. -/
def pickValue (own : Value) (promises : List (NodeId × Option (Ballot × Value))) : Value :=
  let best := promises.foldl (init := none) fun best (_, acc) =>
    match best, acc with
    | none, a => a
    | some b, some a => if b.1.lt a.1 then some a else some b
    | some b, none => some b
  match best with
  | some (_, v) => v
  | none => own

/-- Start (or restart) phase 1 with a ballot above every round seen. -/
def startRound (n : Node) : Node × List Packet :=
  match n.proposal, n.chosen with
  | some _, none =>
    let round := max n.ballot.round n.maxRound + 1
    let b : Ballot := ⟨round, n.id⟩
    ({ n with ballot := b, phase := .preparing, promises := [], acks := [], maxRound := round },
     broadcast n (.prepare b))
  | _, _ => (n, [])

def onPrepare (n : Node) (src : NodeId) (b : Ballot) : Node × List Packet :=
  match n.promised with
  | some p =>
    if p.lt b then ({ n with promised := some b }, reply n src (.promise b n.accepted))
    else (n, reply n src (.nack b p))
  | none => ({ n with promised := some b }, reply n src (.promise b n.accepted))

def onPromise (n : Node) (src : NodeId) (b : Ballot) (acc : Option (Ballot × Value)) :
    Node × List Packet :=
  if n.phase != .preparing || !(b == n.ballot) || n.promises.any (·.1 == src) then (n, [])
  else
    let promises := (src, acc) :: n.promises
    if promises.length < quorum n then ({ n with promises }, [])
    else
      let v := pickValue (n.proposal.getD "") promises
      ({ n with promises, phase := .accepting v }, broadcast n (.accept b v))

def onAccept (n : Node) (src : NodeId) (b : Ballot) (v : Value) : Node × List Packet :=
  let ok := match n.promised with
    | some p => p.le b
    | none => true
  if ok then ({ n with promised := some b, accepted := some (b, v) }, reply n src (.accepted b))
  else
    match n.promised with
    | some p => (n, reply n src (.nack b p))
    | none => (n, [])

def onAccepted (n : Node) (src : NodeId) (b : Ballot) : Node × List Packet :=
  match n.phase with
  | .accepting v =>
    if !(b == n.ballot) || n.acks.contains src then (n, [])
    else
      let acks := src :: n.acks
      if acks.length < quorum n then ({ n with acks }, [])
      else ({ n with acks, phase := .done, chosen := some v }, broadcast n (.decided v))
  | _ => (n, [])

def onNack (n : Node) (b : Ballot) (promised : Ballot) : Node :=
  if b == n.ballot then { n with maxRound := max n.maxRound promised.round } else n

/-- The protocol: one event at one node. -/
@[leanto] def step (n : Node) : Event → Node × List Packet
  | .propose v =>
    if n.chosen.isSome then (n, []) else startRound { n with proposal := some v }
  | .timeout =>
    match n.phase with
    | .preparing | .accepting _ => startRound n
    | _ => (n, [])
  | .recv { src, msg, .. } =>
    match msg with
    | .prepare b => onPrepare n src b
    | .promise b acc => onPromise n src b acc
    | .nack b p => (onNack n b p, [])
    | .accept b v => onAccept n src b v
    | .accepted b => onAccepted n src b
    | .decided v => ({ n with chosen := some v, phase := .done }, [])

/-! ## A deterministic cluster -/

/-- A linear congruential generator (Knuth's MMIX constants). -/
@[leanto] def nextSeed (s : UInt64) : UInt64 := s * 6364136223846793005 + 1442695040888963407

@[leanto] structure Cluster where
  nodes : Array Node
  inflight : List Packet
  seed : UInt64
  steps : Nat := 0
  delivered : Nat := 0
  dropped : Nat := 0
  deriving Repr

@[leanto] structure Config where
  size : Nat
  /-- Percent of packets dropped. -/
  dropPct : Nat
  /-- Percent of steps that fire a timeout at some node instead of delivering. -/
  timeoutPct : Nat
  deriving Repr

@[leanto] def Cluster.apply (c : Cluster) (i : NodeId) (e : Event) : Cluster :=
  match c.nodes[i]? with
  | some n =>
    let (n', out) := step n e
    { c with nodes := c.nodes.set! i n', inflight := c.inflight ++ out }
  | none => c

/-- Every node proposes its own value (`"v0"`, `"v1"`, …) at the start. -/
@[leanto] def Cluster.init (cfg : Config) (seed : UInt64) : Cluster := Id.run do
  let ids := List.range cfg.size
  let mut c : Cluster := { nodes := (ids.map fun i => Node.init i ids).toArray, inflight := [], seed }
  for i in ids do
    c := c.apply i (.propose s!"v{i}")
  return c

/-- One scheduler step: fire a timeout, or deliver or drop a random packet. -/
@[leanto] def Cluster.tick (cfg : Config) (c : Cluster) : Cluster :=
  let s1 := nextSeed c.seed
  let s2 := nextSeed s1
  let r1 := (s1 >>> 33).toNat
  let r2 := (s2 >>> 33).toNat
  let c := { c with seed := s2, steps := c.steps + 1 }
  if c.inflight.isEmpty || r1 % 100 < cfg.timeoutPct then
    c.apply (r2 % cfg.size) .timeout
  else
    let i := r2 % c.inflight.length
    let p := c.inflight[i]!
    let c := { c with inflight := c.inflight.eraseIdx i }
    if r1 % 100 < cfg.timeoutPct + cfg.dropPct then { c with dropped := c.dropped + 1 }
    else { c.apply p.dst (.recv p) with delivered := c.delivered + 1 }

@[leanto] def Cluster.run (cfg : Config) (c : Cluster) : Nat → Cluster
  | 0 => c
  | k + 1 => Cluster.run cfg (c.tick cfg) k

/-- What a run decided, per node. -/
@[leanto] def Cluster.chosen (c : Cluster) : List (Option Value) := c.nodes.toList.map (·.chosen)

/-- Agreement: no two nodes chose different values. -/
@[leanto] def Cluster.agrees (c : Cluster) : Bool :=
  let vs := c.chosen.filterMap id
  vs.all (· == vs.headD "")

@[leanto] def simulate (cfg : Config) (seed : UInt64) (steps : Nat) : Cluster :=
  (Cluster.init cfg seed).run cfg steps

end Examples.Paxos
