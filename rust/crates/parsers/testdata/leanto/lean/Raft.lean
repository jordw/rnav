import Leanto
import Std.Data.HashMap

/-!
# Raft

Leader election, log replication and commitment (only entries of the
leader's own term are committed by counting replicas), plus client requests.
No membership changes, no snapshots.

As in `Examples.Paxos`, `step` is the whole protocol: a pure transition from
a node and an event to the new node and the packets to send. The host owns
the network, the clocks (it decides when an election timeout or a heartbeat
tick fires) and storage (`currentTerm`, `votedFor` and `log` are the state a
real node would persist before answering).

`simulate` is a deterministic, seeded cluster that drops, duplicates and
reorders packets, crashes and restarts nodes (keeping only persistent state),
and splits the network into two sides that heal after a while. The checkers
below it state Raft's safety properties over a run.

Written the way a Lean programmer would write Raft, not to fit leanto: the
peer maps are `Std.HashMap`s, the log is an `Array` indexed from 1, merging
entries is a `do` block with `let mut`. What leanto fails on here is the next
work.
-/

namespace Examples.Raft

abbrev NodeId := Nat
abbrev Term := Nat
/-- Log positions count from 1; 0 is "before the first entry". -/
abbrev Index := Nat

@[leanto] structure Entry where
  term : Term
  cmd : String
  deriving BEq, Repr, Inhabited

@[leanto] inductive Msg where
  | requestVote (term : Term) (lastIndex : Index) (lastTerm : Term)
  | vote (term : Term) (granted : Bool)
  /-- `entries` start at `prevIndex + 1`; empty for a heartbeat. -/
  | appendEntries (term : Term) (prevIndex : Index) (prevTerm : Term) (entries : Array Entry)
      (commit : Index)
  /-- On success, `index` is the last index known to match the leader's log;
  on failure, a hint: the follower's log matches at most up to `index`. -/
  | appendReply (term : Term) (success : Bool) (index : Index)
  deriving Repr, Inhabited

def Msg.term : Msg → Term
  | .requestVote t .. | .vote t _ | .appendEntries t .. | .appendReply t .. => t

@[leanto] structure Packet where
  src : NodeId
  dst : NodeId
  msg : Msg
  deriving Repr, Inhabited

@[leanto] inductive Role where
  | follower
  | candidate
  | leader
  deriving BEq, Repr, Inhabited

@[leanto] structure Node where
  id : NodeId
  /-- The other members of the cluster. -/
  peers : List NodeId
  -- persistent state
  currentTerm : Term := 0
  votedFor : Option NodeId := none
  log : Array Entry := #[]
  -- volatile state
  role : Role := .follower
  commitIndex : Index := 0
  leader : Option NodeId := none
  /-- Heard from a current leader, or granted a vote, since the last
  election timeout: the timeout is then only a timer reset. -/
  heard : Bool := false
  votes : List NodeId := []
  -- leader state, per peer
  nextIndex : Std.HashMap NodeId Index := {}
  matchIndex : Std.HashMap NodeId Index := {}
  deriving Inhabited

@[leanto] inductive Event where
  | electionTimeout
  | heartbeat
  | clientRequest (cmd : String)
  | recv (p : Packet)
  deriving Repr

@[leanto] def Node.init (id : NodeId) (peers : List NodeId) : Node := { id, peers }

/-- A crash and restart: persistent state survives, the rest starts over. -/
@[leanto] def Node.restart (n : Node) : Node :=
  { Node.init n.id n.peers with currentTerm := n.currentTerm, votedFor := n.votedFor, log := n.log }

def termAt (log : Array Entry) (i : Index) : Term :=
  if i == 0 then 0
  else match log[i - 1]? with
    | some e => e.term
    | none => 0

def Node.lastIndex (n : Node) : Index := n.log.size

def Node.lastTerm (n : Node) : Term := termAt n.log n.log.size

/-- The entries a node has committed. -/
@[leanto] def Node.committed (n : Node) : Array Entry := n.log.extract 0 n.commitIndex

def quorum (n : Node) : Nat := (n.peers.length + 1) / 2 + 1

def send (n : Node) (dst : NodeId) (m : Msg) : Packet := { src := n.id, dst, msg := m }

/-- The `AppendEntries` a leader sends `peer`: everything from its `nextIndex`. -/
def appendFor (n : Node) (peer : NodeId) : Packet :=
  let prev := n.nextIndex.getD peer (n.lastIndex + 1) - 1
  send n peer (.appendEntries n.currentTerm prev (termAt n.log prev)
    (n.log.extract prev n.log.size) n.commitIndex)

def replicate (n : Node) : List Packet := n.peers.map (appendFor n)

/-- Commit the highest index stored on a quorum, if it is from this term
(Raft §5.4.2: older entries are only committed indirectly). -/
def advanceCommit (n : Node) : Node :=
  let stored := (n.lastIndex :: n.peers.map (n.matchIndex.getD · 0)).mergeSort (· ≥ ·)
  let idx := stored.getD (quorum n - 1) 0
  if idx > n.commitIndex && termAt n.log idx == n.currentTerm then { n with commitIndex := idx }
  else n

def becomeLeader (n : Node) : Node × List Packet :=
  let n := { n with
    role := .leader, leader := some n.id
    nextIndex := n.peers.foldl (fun m p => m.insert p (n.lastIndex + 1)) {}
    matchIndex := n.peers.foldl (fun m p => m.insert p 0) {} }
  (advanceCommit n, replicate n)

def startElection (n : Node) : Node × List Packet :=
  let n := { n with role := .candidate, currentTerm := n.currentTerm + 1, votedFor := some n.id,
                    votes := [n.id], leader := none, heard := false }
  if n.votes.length ≥ quorum n then becomeLeader n
  else (n, n.peers.map fun p => send n p (.requestVote n.currentTerm n.lastIndex n.lastTerm))

/-- A higher term in any message makes a node a follower of that term. -/
def observeTerm (n : Node) (t : Term) : Node :=
  if t > n.currentTerm then
    { n with currentTerm := t, votedFor := none, role := .follower, leader := none, votes := [] }
  else n

def onRequestVote (n : Node) (src : NodeId) (term : Term) (lastIndex : Index) (lastTerm : Term) :
    Node × List Packet :=
  let upToDate := lastTerm > n.lastTerm || (lastTerm == n.lastTerm && lastIndex ≥ n.lastIndex)
  let free := match n.votedFor with
    | none => true
    | some v => v == src
  if term == n.currentTerm && free && upToDate then
    ({ n with votedFor := some src, heard := true }, [send n src (.vote n.currentTerm true)])
  else (n, [send n src (.vote n.currentTerm false)])

def onVote (n : Node) (src : NodeId) (term : Term) (granted : Bool) : Node × List Packet :=
  if n.role == .candidate && term == n.currentTerm && granted && !n.votes.contains src then
    let n := { n with votes := src :: n.votes }
    if n.votes.length ≥ quorum n then becomeLeader n else (n, [])
  else (n, [])

/-- Add `entries` after position `prev`: an entry already present with the
same term is kept, the first conflicting one truncates the log there. -/
def mergeEntries (log : Array Entry) (prev : Index) (entries : Array Entry) : Array Entry := Id.run do
  let mut log := log
  for h : k in [0:entries.size] do
    let e := entries[k]
    match log[prev + k]? with
    | some old => if old.term != e.term then log := (log.extract 0 (prev + k)).push e
    | none => log := log.push e
  return log

def onAppendEntries (n : Node) (src : NodeId) (term : Term) (prevIndex : Index) (prevTerm : Term)
    (entries : Array Entry) (commit : Index) : Node × List Packet :=
  if term < n.currentTerm then (n, [send n src (.appendReply n.currentTerm false 0)])
  else
    let n := { n with role := .follower, leader := some src, heard := true }
    if prevIndex > n.lastIndex || termAt n.log prevIndex != prevTerm then
      (n, [send n src (.appendReply n.currentTerm false (min n.lastIndex (prevIndex - 1)))])
    else
      let last := prevIndex + entries.size
      let n := { n with log := mergeEntries n.log prevIndex entries,
                        commitIndex := max n.commitIndex (min commit last) }
      (n, [send n src (.appendReply n.currentTerm true last)])

def onAppendReply (n : Node) (src : NodeId) (term : Term) (success : Bool) (index : Index) :
    Node × List Packet :=
  if n.role != .leader || term != n.currentTerm then (n, [])
  else if success then
    let n := { n with
      matchIndex := n.matchIndex.insert src (max (n.matchIndex.getD src 0) index)
      nextIndex := n.nextIndex.insert src (max (n.nextIndex.getD src 1) (index + 1)) }
    (advanceCommit n, [])
  else
    let next := n.nextIndex.getD src 1
    let n := { n with nextIndex := n.nextIndex.insert src (max 1 (min (next - 1) (index + 1))) }
    (n, [appendFor n src])

/-- The protocol: one event at one node. -/
@[leanto] def step (n : Node) : Event → Node × List Packet
  | .electionTimeout =>
    if n.role == .leader then (n, [])
    else if n.heard then ({ n with heard := false }, [])
    else startElection n
  | .heartbeat => if n.role == .leader then (n, replicate n) else (n, [])
  | .clientRequest cmd =>
    if n.role != .leader then (n, [])
    else
      let n := advanceCommit { n with log := n.log.push { term := n.currentTerm, cmd } }
      (n, replicate n)
  | .recv { src, msg, .. } =>
    let n := observeTerm n msg.term
    match msg with
    | .requestVote t li lt => onRequestVote n src t li lt
    | .vote t g => onVote n src t g
    | .appendEntries t pi pt es c => onAppendEntries n src t pi pt es c
    | .appendReply t s i => onAppendReply n src t s i

/-! ## A deterministic cluster -/

/-- A linear congruential generator (Knuth's MMIX constants). -/
@[leanto] def nextSeed (s : UInt64) : UInt64 := s * 6364136223846793005 + 1442695040888963407

@[leanto] structure Config where
  size : Nat
  /-- Percentages, per scheduler step. The rest of the steps deliver a packet. -/
  timeoutPct : Nat
  heartbeatPct : Nat
  clientPct : Nat
  crashPct : Nat
  partitionPct : Nat
  /-- Percentages per delivery. -/
  dropPct : Nat
  dupPct : Nat
  deriving Repr

@[leanto] structure Cluster where
  nodes : Array Node
  inflight : Array Packet := #[]
  seed : UInt64
  /-- The side of the current partition each node is on; packets between
  the two sides are lost. -/
  side : Array Bool
  /-- The step at which the current partition heals. -/
  healAt : Nat := 0
  steps : Nat := 0
  delivered : Nat := 0
  dropped : Nat := 0
  duplicated : Nat := 0
  crashes : Nat := 0
  partitions : Nat := 0
  requests : Nat := 0
  /-- Every election won, as (term, leader), latest first. -/
  elections : List (Term × NodeId) := []
  /-- The longest committed log any node has had. -/
  committed : Array Entry := #[]
  /-- Every node's committed log so far was a prefix of, or extended,
  `committed` (state machine safety, checked at every step). -/
  safe : Bool := true
  /-- Every new leader's log held every entry committed before it was
  elected (leader completeness, checked at every election). -/
  complete : Bool := true

def isPrefix (a b : Array Entry) : Bool := a.size ≤ b.size && b.extract 0 a.size == a

/-- Record what a node's step changed that the checkers care about. -/
def Cluster.observe (c : Cluster) (before after : Node) : Cluster :=
  let c := if after.role == .leader && (before.role != .leader || before.currentTerm != after.currentTerm)
    then { c with elections := (after.currentTerm, after.id) :: c.elections,
                  complete := c.complete && isPrefix c.committed after.log } else c
  let mine := after.committed
  if isPrefix mine c.committed then c
  else if isPrefix c.committed mine then { c with committed := mine }
  else { c with safe := false }

@[leanto] def Cluster.apply (c : Cluster) (i : NodeId) (e : Event) : Cluster :=
  match c.nodes[i]? with
  | some n =>
    let (n', out) := step n e
    { c.observe n n' with nodes := c.nodes.set! i n', inflight := c.inflight ++ out.toArray }
  | none => c

@[leanto] def Cluster.init (cfg : Config) (seed : UInt64) : Cluster :=
  let ids := List.range cfg.size
  { nodes := (ids.map fun i => Node.init i (ids.filter (· != i))).toArray, seed,
    side := (ids.map fun _ => false).toArray }

/-- A client request goes to the first node from `start` on that believes
it leads (clients retry until they find one); with none, it is lost. -/
@[leanto] def Cluster.request (c : Cluster) (start : Nat) : Cluster :=
  let n := c.nodes.size
  match (List.range n).find? (fun k => c.nodes[(start + k) % n]!.role == .leader) with
  | some k =>
    { c.apply ((start + k) % n) (.clientRequest s!"c{c.requests}") with requests := c.requests + 1 }
  | none => c

@[leanto] def Cluster.heartbeat (c : Cluster) : Cluster := Id.run do
  let mut c := c
  for i in [0:c.nodes.size] do
    c := c.apply i .heartbeat
  return c

/-- One scheduler step. -/
@[leanto] def Cluster.tick (cfg : Config) (c : Cluster) : Cluster :=
  let s1 := nextSeed c.seed
  let s2 := nextSeed s1
  let s3 := nextSeed s2
  let r1 := (s1 >>> 33).toNat % 100
  let r2 := (s2 >>> 33).toNat
  let r3 := (s3 >>> 33).toNat
  let c := { c with seed := s3, steps := c.steps + 1 }
  let c := if c.healAt == c.steps then { c with side := c.side.map fun _ => false } else c
  let node := r2 % cfg.size
  let t1 := cfg.timeoutPct
  let t2 := t1 + cfg.heartbeatPct
  let t3 := t2 + cfg.clientPct
  let t4 := t3 + cfg.crashPct
  let t5 := t4 + cfg.partitionPct
  if r1 < t1 then c.apply node .electionTimeout
  else if r1 < t2 then c.heartbeat
  else if r1 < t3 then c.request r2
  else if r1 < t4 then
    { c with nodes := c.nodes.modify node Node.restart, crashes := c.crashes + 1 }
  else if r1 < t5 then
    if c.healAt > c.steps then c
    else { c with side := (List.range cfg.size).toArray.map (fun i => (r3 >>> i) % 2 == 1),
                  healAt := c.steps + 20 + r3 % 80, partitions := c.partitions + 1 }
  else if c.inflight.isEmpty then c
  else
    let i := r2 % c.inflight.size
    let p := c.inflight[i]!
    let r := r3 % 100
    if r < cfg.dropPct || c.side[p.src]! != c.side[p.dst]! then
      { c with inflight := c.inflight.eraseIdx! i, dropped := c.dropped + 1 }
    else if r < cfg.dropPct + cfg.dupPct then
      -- delivered, and left in flight to arrive again later
      { c.apply p.dst (.recv p) with delivered := c.delivered + 1, duplicated := c.duplicated + 1 }
    else
      { { c with inflight := c.inflight.eraseIdx! i }.apply p.dst (.recv p) with
        delivered := c.delivered + 1 }

@[leanto] def Cluster.run (cfg : Config) (c : Cluster) : Nat → Cluster
  | 0 => c
  | k + 1 => Cluster.run cfg (c.tick cfg) k

@[leanto] def simulate (cfg : Config) (seed : UInt64) (steps : Nat) : Cluster :=
  (Cluster.init cfg seed).run cfg steps

/-! ## Safety properties of a run -/

/-- Election safety: at most one leader per term. -/
@[leanto] def Cluster.electionSafety (c : Cluster) : Bool :=
  c.elections.all fun (t, l) => c.elections.all fun (t', l') => t != t' || l == l'

/-- Log matching: if two logs have an entry with the same index and term,
they are identical up to that index. -/
@[leanto] def Cluster.logMatching (c : Cluster) : Bool :=
  c.nodes.all fun a => c.nodes.all fun b =>
    let common := (List.range (min a.log.size b.log.size + 1)).filter
      fun i => i > 0 && termAt a.log i == termAt b.log i
    match common.getLast? with
    | some i => a.log.extract 0 i == b.log.extract 0 i
    | none => true

/-- State machine safety: committed logs never disagree, at any step. -/
@[leanto] def Cluster.stateMachineSafety (c : Cluster) : Bool :=
  c.safe && c.nodes.all fun a => c.nodes.all fun b =>
    isPrefix a.committed b.committed || isPrefix b.committed a.committed

/-- Leader completeness: no leader was elected without every entry
committed before its election. -/
@[leanto] def Cluster.leaderCompleteness (c : Cluster) : Bool := c.complete

/-- Terms that elected a leader, oldest first, with their leader. -/
@[leanto] def Cluster.leaders (c : Cluster) : List (Term × NodeId) := c.elections.reverse

end Examples.Raft
