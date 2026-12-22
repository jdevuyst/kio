namespace Kio.Saved

/- A path is identified by its native bytes. A snapshot includes all files
   in traversal order. Text includes trivia, even after the final token. -/
abbrev Files := List (List UInt8 × String)

variable {Tree Error Answer State Input : Type}

abbrev Entries (Tree : Type) := List (String × Tree)

inductive Reachable (lex : String → Tree) : Entries Tree → Prop where
  | empty : Reachable lex []
  | store (text) : Reachable lex prior → Reachable lex ((text, lex text) :: prior)
  | evict : Reachable lex (entry :: rest) → Reachable lex rest

theorem provenance {lex : String → Tree} {entries : Entries Tree}
    (valid : Reachable lex entries) :
    ∀ e ∈ entries, e.2 = lex e.1 := by
  induction valid with
  | empty => simp
  | store text _ ih =>
    intro e found
    rcases List.mem_cons.mp found with a | b
    · subst e
      rfl
    · exact ih e b
  | evict _ ih =>
    exact fun e found => ih e (List.mem_cons_of_mem _ found)

def fetch (lex : String → Tree) (text : String) : Entries Tree → Tree
  | [] => lex text
  | (key, tree) :: tail => if key = text then tree else fetch lex text tail

theorem same_tree (lex : String → Tree) (text : String) (entries : Entries Tree)
    (valid : Reachable lex entries) : fetch lex text entries = lex text := by
  induction entries with
  | nil => rfl
  | cons pair tail ih =>
    obtain ⟨key, tree⟩ := pair
    rw [fetch]
    split
    · subst key
      exact provenance valid (text, tree) (by simp)
    · exact ih (.evict valid)

/-- A different completion order, worker restart or eviction can change
    the available entries at every lookup. -/
abbrev History (lex : String → Tree) := String → { es : Entries Tree // Reachable lex es }

def consult (lex : String → Tree) (h : History lex) (text : String) :=
  fetch lex text (h text).val

theorem same_parser (lex : String → Tree) (h : History lex)
    (parser : (String → Tree) → Answer) :
    parser (consult lex h) = parser lex :=
  congrArg parser (funext fun text => same_tree lex text _ (h text).property)

/- An inspector can receive a different reply on every lookup, including
   repeated reads of identical text. Keep each tree paired with the path
   and exact text used to compute positions, including on a failed check. -/
abbrev Read (lex : String → Tree) := List UInt8 × String × History lex

def inspect (lex : String → Tree) (reads : List (Read lex)) :=
  reads.map fun (path, text, h) => (path, text, consult lex h text)

theorem same_inspection (lex : String → Tree) (reads : List (Read lex))
    (answer : List (List UInt8 × String × Tree) → Answer) :
    answer (inspect lex reads) =
      answer (reads.map fun (path, text, _) => (path, text, lex text)) := by
  apply congrArg answer
  apply List.map_congr_left
  intro entry _
  obtain ⟨path, text, h⟩ := entry
  exact congrArg (fun t => (path, text, t)) (same_tree lex text _ (h text).property)

/- An update can be a key, a resize or a new analysis. A failed analysis
   is still a new observation. Only the absence of a read keeps the page.
   Each read has its own history, even within a single refresh. -/
abbrev Frame (Tree : Type) := List (List UInt8 × String × Tree)

def frames (lex : String → Tree) (reuse : Bool)
    (step : State → Input → Option (Frame Tree) → State × Answer)
    (state : State) : List (Input × Option (List (Read lex))) → List Answer × State
  | [] => ([], state)
  | (input, update) :: rest =>
    let page := if reuse then update.map (inspect lex)
      else update.map (fun reads => reads.map fun (path, text, _) => (path, text, lex text))
    let (next, output) := step state input page
    let (outputs, final) := frames lex reuse step next rest
    (output :: outputs, final)

theorem same_view (lex : String → Tree)
    (step : State → Input → Option (Frame Tree) → State × Answer)
    (state : State) (events : List (Input × Option (List (Read lex)))) :
    frames lex true step state events = frames lex false step state events := by
  induction events generalizing state with
  | nil => rfl
  | cons event rest ih =>
    obtain ⟨input, update⟩ := event
    have equal : update.map (inspect lex) =
        update.map (fun reads => reads.map fun (path, text, _) => (path, text, lex text)) := by
      cases update with
      | none => rfl
      | some reads => exact same_inspection lex reads some
    simp only [frames, ↓reduceIte, Bool.false_eq_true, equal, ih]

/- A receipt can be replaced by any completed successful walk. It carries
   neither the warning policy nor a successful typecheck. -/
abbrev Walk (Tree Error : Type) := (String → Tree) → Files → Option Error

inductive Recorded (lex : String → Tree) (walk : Walk Tree Error) : Option Files → Prop where
  | empty : Recorded lex walk none
  | success (h : History lex) (ok : walk (consult lex h) files = none) :
      Recorded lex walk (some files)

theorem witnessed (lex : String → Tree) (walk : Walk Tree Error)
    (receipt : Recorded lex walk (some files)) : walk lex files = none := by
  cases receipt with
  | success h ok =>
    exact (same_parser lex h (fun f => walk f files)).symm.trans ok

/-- All filesystem-dependent checks are current. A layout conflict can
    require the normal error ordering even for previously valid sources. -/
structure Check (Error Answer : Type) where
  files : Files
  layoutOK : Bool
  cached : Option Answer
  ordinary : Option Error → Answer

def conclude (c : Check Error Answer) (problem : Option Error) : Answer :=
  match problem, c.layoutOK, c.cached with
  | none, true, some hit => hit
  | _, _, _ => c.ordinary problem

def shared (lex : String → Tree) (walk : Walk Tree Error)
    (h : History lex) (previous : Option Files) (c : Check Error Answer) : Answer :=
  if previous = some c.files ∧ c.layoutOK = true ∧ c.cached.isSome then
    conclude c none
  else
    conclude c (walk (consult lex h) c.files)

theorem same_check (lex : String → Tree) (walk : Walk Tree Error)
    (h : History lex) (previous : Option Files) (receipt : Recorded lex walk previous)
    (c : Check Error Answer) :
    shared lex walk h previous c = conclude c (walk lex c.files) := by
  unfold shared
  split
  · rename_i hit
    rw [witnessed lex walk (hit.1 ▸ receipt)]
  · exact congrArg (conclude c) (same_parser lex h (fun f => walk f c.files))

/- The observation type includes the whole reply, including ordered errors,
   locations and exit status. Even a failed load has a next private state. -/
structure Turn (lex : String → Tree) (Input : Type) where
  client : Nat
  input : Input
  history : History lex

abbrev Prompts (State : Type) := Nat → State

def update (states : Prompts State) (client : Nat) (next : State) : Prompts State :=
  fun n => if n = client then next else states n

theorem private_prompt (states : Prompts State) (next : State) (other : n ≠ client) :
    update states client next n = states n := by simp [update, other]

def trace (lex : String → Tree)
    (turn : (String → Tree) → State → Input → State × Answer)
    (reuse : Bool) (states : Prompts State) : List (Turn lex Input) → List Answer × Prompts State
  | [] => ([], states)
  | q :: rest =>
    let read := if reuse then consult lex q.history else lex
    let (next, out) := turn read (states q.client) q.input
    let (replies, final) := trace lex turn reuse (update states q.client next) rest
    (out :: replies, final)

theorem same_interleaving (lex : String → Tree)
    (turn : (String → Tree) → State → Input → State × Answer)
    (states : Prompts State) (work : List (Turn lex Input)) :
    trace lex turn true states work = trace lex turn false states work := by
  induction work generalizing states with
  | nil => rfl
  | cons q rest ih =>
    have same : consult lex q.history = lex := same_parser lex q.history id
    simp only [trace, ↓reduceIte, Bool.false_eq_true, same]
    rw [ih]

/- A report may observe the current exchange, including a hit. The
   connection remembers a snapshot, never the events of a prior check.
   A direct hit emits no parsing or evaluation work. -/
inductive Observation (Event : Type) where
  | reused
  | visited (events : List Event)
  deriving DecidableEq

variable {Event : Type}

def measured (lex : String → Tree) (walk : Walk Tree Error)
    (h : History lex) (previous : Option Files) (c : Check Error Answer)
    (events : List Event) : Answer × Observation Event :=
  if previous = some c.files ∧ c.layoutOK = true ∧ c.cached.isSome then
    (conclude c none, .reused)
  else
    (conclude c (walk (consult lex h) c.files), .visited events)

theorem measured_check (lex : String → Tree) (walk : Walk Tree Error)
    (h : History lex) (previous : Option Files) (receipt : Recorded lex walk previous)
    (c : Check Error Answer) (events : List Event) :
    (measured lex walk h previous c events).1 = conclude c (walk lex c.files) ∧
    ((measured lex walk h previous c events).2 = .reused ↔
      previous = some c.files ∧ c.layoutOK = true ∧ c.cached.isSome = true) := by
  have same := same_check lex walk h previous receipt c
  unfold shared at same
  unfold measured
  split <;> rename_i hit <;> simp [hit] at same ⊢ <;> exact same

end Kio.Saved
