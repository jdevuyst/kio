import KioSurface.StructuralRecursion

namespace Kio.Operation

open StructuralRecursion

/-- The stack owns a single fault slot, including during a nested call.
    An abandoned guard discharges its frame without returning a result. -/
inductive Op where
  | enter | fault (f : Fault) | leave | drop

structure Log where
  depth : Nat
  events : List Fault

structure Frame where
  depth : Nat
  first : Option Fault

def project (s : Log) : Frame := ⟨s.depth, s.events.head?⟩

/-- Specification records the full list until the last frame leaves. -/
def record (s : Log) : Op → Log × Option Fault
  | .enter => (⟨s.depth+1, s.events⟩, none)
  | .fault f =>
    if s.depth = 0 then (s, none) else (⟨s.depth, s.events ++ [f]⟩, none)
  | .leave => match s.depth with
    | 0 => (s, none)
    | 1 => (⟨0, []⟩, s.events.head?)
    | n+2 => (⟨n+1, s.events⟩, none)
  | .drop => match s.depth with
    | 0 => (s, none)
    | 1 => (⟨0, []⟩, none)
    | n+2 => (⟨n+1, s.events⟩, none)

def pop (s : Frame) : Frame × Option Fault :=
  match s.depth with
  | 0 => (s, none)
  | 1 => (⟨0, none⟩, s.first)
  | n+2 => (⟨n+1, s.first⟩, none)

def advance (s : Frame) : Op → Frame × Option Fault
  | .enter => (⟨s.depth+1, s.first⟩, none)
  | .fault f =>
    if s.depth = 0 then (s, none) else (⟨s.depth, s.first.or (some f)⟩, none)
  | .leave => pop s
  | .drop => ((pop s).1, none)

theorem exact (s : Log) (op : Op) :
    advance (project s) op = ((project (record s op).1), (record s op).2) := by
  obtain ⟨depth, events⟩ := s
  match depth with
  | 0 | 1 | _+2 => cases events <;> cases op <;> rfl

def run (step : S → Op → S × Option Fault) (s : S) : List Op → S × List (Option Fault)
  | [] => (s, [])
  | op :: rest =>
    let (next, output) := step s op
    let (last, outputs) := run step next rest
    (last, output :: outputs)

theorem history (s : Log) (ops : List Op) :
    run advance (project s) ops = (project (run record s ops).1, (run record s ops).2) := by
  induction ops generalizing s with
  | nil => rfl
  | cons op rest ih => simp [run, exact, ih]

/-- A single lock acquisition changes only the calling thread's entry. -/
def dispatch (states : Nat → Frame) (i : Nat) (op : Op) :=
  (fun j => if j = i then (advance (states i) op).1 else states j)

def events (owner : Nat) (ops : List (Nat × Op)) :=
  ops.filterMap fun (i, op) => if owner = i then some op else none

theorem isolation (states : Nat → Frame) (owner : Nat) (ops : List (Nat × Op)) :
    ops.foldl (fun m ev => dispatch m ev.1 ev.2) states owner =
      (run advance (states owner) (events owner ops)).1 := by
  induction ops generalizing states with
  | nil => rfl
  | cons ev rest ih =>
    obtain ⟨i, op⟩ := ev
    simp only [List.foldl_cons, ih]
    by_cases h : owner = i <;> simp [events, dispatch, run, h]

theorem finish_root (s : Log) (ops : List Op) (a : α)
    (root : (run record s ops).1.depth = 1) :
    finish (Observed.mk a (advance (run advance (project s) ops).1 .leave).2) =
      finish (Observed.mk a (run record s ops).1.events.head?) := by
  rw [history]
  simp [advance, pop, project, root]

theorem clean (s : Frame) (root : s.depth = 1) :
    (advance (advance s .leave).1 .enter).1 = ⟨1, none⟩ ∧
    (advance (advance s .drop).1 .enter).1 = ⟨1, none⟩ := by
  simp [advance, pop, root]

/-- Follow one arity through reflection. Copying or sharing an arity
    preserves its lineage. Partial application can only lower its value. -/
inductive Change where
  | succ | consume (n : Nat)

def count : List Change → Nat
  | [] => 0
  | .succ :: rest => count rest + 1
  | .consume _ :: rest => count rest

def arity (n : Nat) : List Change → Nat
  | [] => n
  | .succ :: rest => arity (n+1) rest
  | .consume k :: rest => arity (n-k) rest

def bounded (max n : Nat) : List Change → Option Nat
  | [] => some n
  | .succ :: rest => if n < max then bounded max (n+1) rest else none
  | .consume k :: rest => bounded max (n-k) rest

theorem sufficient (changes : List Change) (h : n + count changes ≤ limit) :
    bounded limit n changes = some (arity n changes) ∧ arity n changes ≤ limit := by
  induction changes generalizing n with
  | nil => simpa [count, arity, bounded] using h
  | cons c cs ih =>
    cases c with
    | succ =>
      simp only [count] at h
      have lt : n < limit := by omega
      simpa [bounded, arity, lt] using ih (n := n+1) (by omega)
    | consume k =>
      simp only [count] at h
      exact ih (n := n-k) (by omega)

theorem tight (limit : Nat) :
    bounded limit limit [.succ] = none ∧ bounded limit limit [] = some limit := by
  simp [bounded]

end Kio.Operation
