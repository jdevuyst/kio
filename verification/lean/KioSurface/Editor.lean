namespace Kio.Editor

/-- Each candidate is an already admitted declaration identity. A site holds
    its search order in one namespace, nearest declaration first. -/
abbrev Names := Nat → String

structure Site where
  id : Nat
  scope : List Nat
  text : String
  deriving DecidableEq

def lookup (names : Names) (word : String) : List Nat → Option Nat
  | [] => none
  | x :: xs => if names x = word then some x else lookup names word xs

def Site.resolve (s : Site) (names : Names) := lookup names s.text s.scope

def references (names : Names) (sites : List Site) (key : Nat) :=
  sites.filter fun s => s.resolve names == some key

theorem exact_references :
    s ∈ references names sites key ↔ s ∈ sites ∧ s.resolve names = some key := by
  simp [references]

/-- Correspondence premise for a declaration table and the index built
    from the same package snapshot. -/
theorem definition_agrees (decl : Nat → α) (s : Site)
    (index : Site → Option Nat) (faithful : index s = s.resolve names)
    (bound : s.resolve names = some key) :
    (index s).map decl = some (decl key) ∧
    ∀ u, u ∈ references names sites key ↔ u ∈ sites ∧ u.resolve names = index s := by
  simp [faithful, bound, exact_references]

def replace (names : Names) (key : Nat) (fresh : String) : Names :=
  fun i => if i = key then fresh else names i

def spelling (names : Names) (key : Nat) (fresh : String) (s : Site) :=
  if s.resolve names = some key then fresh else s.text

/-- The prefix before the chosen declaration can contain arbitrary
    shadows. Only a match for the resulting spelling is dangerous. -/
def clear (names : Names) (wanted : Nat) (word : String) : List Nat → Prop
  | [] => True
  | i :: rest => i ≠ wanted → names i ≠ word ∧ clear names wanted word rest

theorem selects (present : wanted ∈ scope) :
    lookup names word scope = some wanted ↔ names wanted = word ∧ clear names wanted word scope := by
  induction scope with
  | nil => contradiction
  | cons i rest ih =>
    by_cases same : i = wanted
    · subst i
      by_cases miss : names wanted = word
      · simp [lookup, clear, miss]
      have absent : ∀ xs, lookup names word xs ≠ some wanted := by
        intro xs
        induction xs with
        | nil => simp [lookup]
        | cons j ys step =>
          by_cases eq : j = wanted
          · subst j; simp [lookup, miss, step]
          · rw [lookup]; split <;> simp_all
      simp [lookup, clear, miss, absent rest]
    · have later : wanted ∈ rest := (List.mem_cons.mp present).resolve_left (Ne.symm same)
      by_cases hit : names i = word
      · simp [lookup, clear, same, hit]
      · simp [lookup, clear, same, hit, ih later]

theorem member (found : lookup names word scope = some wanted) : wanted ∈ scope := by
  induction scope with
  | nil => contradiction
  | cons i rest ih =>
    simp only [lookup] at found
    split at found
    · simp [Option.some.inj found]
    · exact .tail _ (ih found)

theorem preserves_iff (bound : s.resolve names = some wanted) :
    lookup (replace names key fresh) (spelling names key fresh s) s.scope = some wanted ↔
    clear (replace names key fresh) wanted (spelling names key fresh s) s.scope := by
  have seen := member bound
  have old := ((selects seen).mp bound).1
  rw [selects seen]
  simp [replace, spelling, bound, old]


theorem all_bindings {sites : List Site} (resolved : ∀ s ∈ sites, ∃ k, Site.resolve s names = some k)
    (safe : ∀ s ∈ sites, ∀ k, Site.resolve s names = some k →
      clear (replace names key fresh) k (spelling names key fresh s) s.scope) :
    ∀ s ∈ sites, lookup (replace names key fresh) (spelling names key fresh s) s.scope =
      s.resolve names := by
  intro s member
  obtain ⟨k, original⟩ := resolved s member
  exact ((preserves_iff original).mpr (safe s member k original)).trans original.symm

/-- A recursive header ties together one type parameter in each member.
    Resolution still gives each declaration its own key. -/
def groupNames (names : Names) (keys : List Nat) (fresh : String) : Names :=
  fun i => if i ∈ keys then fresh else names i

def groupWord (names : Names) (keys : List Nat) (fresh : String) (s : Site) :=
  match s.resolve names with
  | some k => if k ∈ keys then fresh else s.text
  | none => s.text

theorem group_bindings {sites : List Site} (resolved : ∀ s ∈ sites, ∃ k, Site.resolve s names = some k)
    (safe : ∀ s ∈ sites, ∀ k, Site.resolve s names = some k →
      clear (groupNames names keys fresh) k (groupWord names keys fresh s) s.scope) :
    ∀ s ∈ sites, lookup (groupNames names keys fresh) (groupWord names keys fresh s) s.scope =
      s.resolve names := by
  intro s included
  obtain ⟨k, original⟩ := resolved s included
  have seen := member original
  have old := ((selects seen).mp original).1
  rw [original, selects seen]
  exact ⟨by simp [groupNames, groupWord, original, old], safe s included k original⟩

/- Scalar boundaries on a single line. Use positive weights for byte
    offsets or UTF-16 columns. No cut is allowed inside a scalar. -/
namespace Ranges

variable {α : Type} (width : α → Nat)

def units (xs : List α) := (xs.map width).sum

def cut (n : Nat) : List α → Option (List α × List α)
  | [] => if n = 0 then some ([], []) else none
  | a :: rest => if n = 0 then some ([], a :: rest)
    else if width a ≤ n then do
      let (before, after) ← cut (n - width a) rest
      return (a :: before, after)
    else none

theorem split_at (positive : ∀ a, 0 < width a) (before after : List α) :
    cut width (units width before) (before ++ after) = some (before, after) := by
  induction before with
  | nil => cases after <;> simp [cut, units]
  | cons a rest ih =>
    have n := Nat.ne_of_gt (positive a)
    rw [show units width (a :: rest) = width a + units width rest by simp [units]]
    simp [cut, n, ih]

def change (fromCol toCol : Nat) (replacement xs : List α) : Option (List α) := do
  let (before, _) ← cut width fromCol xs
  let (_, after) ← cut width toCol xs
  return before ++ replacement ++ after

theorem preserves_text (positive : ∀ a, 0 < width a)
    (left old right replacement : List α) :
    change width (units width left) (units width (left ++ old)) replacement
      (left ++ old ++ right) = some (left ++ replacement ++ right) := by
  unfold change
  rw [split_at width positive (left ++ old) right, List.append_assoc,
      split_at width positive left (old ++ right)]
  rfl

theorem same_span (bytes utf16 : α → Nat) (b : ∀ a, 0 < bytes a) (u : ∀ a, 0 < utf16 a)
    (left old right replacement : List α) :
    change bytes (units bytes left) (units bytes (left ++ old)) replacement (left ++ old ++ right) =
    change utf16 (units utf16 left) (units utf16 (left ++ old)) replacement (left ++ old ++ right) := by
  rw [preserves_text _ b, preserves_text _ u]

end Ranges

namespace Completion

/-- A binary encoding of the public type tree. Head labels distinguish
    kinds of node, nominal identity, arity, and list cells. A hole models
    one unknown occurrence, including a use of a scheme variable. -/
inductive Shape where
  | hole
  | atom (name : Nat)
  | join (head : Nat) (left right : Shape)
  deriving DecidableEq

open Shape

def matchesType : Shape → Shape → Bool
  | hole, _ | _, hole => true
  | atom a, atom b => a == b
  | join h a b, join k x y => h == k && matchesType a x && matchesType b y
  | _, _ => false

def complete : Shape → Bool
  | hole => false
  | atom _ => true
  | join _ l r => complete l && complete r

def admits : Shape → Shape → Prop
  | hole, _ => True
  | atom a, atom b => a = b
  | join h a b, join k x y => h = k ∧ admits a x ∧ admits b y
  | _, _ => False

theorem inhabited (x : Shape) : ∃ t, complete t = true ∧ admits x t := by
  induction x with
  | hole => exact ⟨atom 0, rfl, trivial⟩
  | atom n => exact ⟨atom n, rfl, rfl⟩
  | join h _ _ l r =>
    obtain ⟨a, ca, ha⟩ := l
    obtain ⟨b, cb, hb⟩ := r
    exact ⟨join h a b, by simp [complete, ca, cb], rfl, ha, hb⟩

theorem common (x y : Shape) :
    matchesType x y = true ↔ ∃ t, complete t = true ∧ admits x t ∧ admits y t := by
  induction x generalizing y with
  | hole =>
    obtain ⟨t, c, w⟩ := inhabited y
    exact ⟨fun _ => ⟨t, c, trivial, w⟩, fun _ => rfl⟩
  | atom n =>
    cases y with
    | hole => exact ⟨fun _ => ⟨atom n, rfl, rfl, trivial⟩, fun _ => rfl⟩
    | atom m =>
      simp only [matchesType, beq_iff_eq]
      constructor
      · rintro rfl; exact ⟨atom n, rfl, rfl, rfl⟩
      · rintro ⟨t, _, a, b⟩
        cases t <;> simp_all [admits]
    | join =>
      constructor
      · intro h; contradiction
      · rintro ⟨t, _, a, b⟩; cases t <;> contradiction
  | join h a b left right =>
    cases y with
    | hole =>
      obtain ⟨t, c, w⟩ := inhabited (join h a b)
      exact ⟨fun _ => ⟨t, c, w, trivial⟩, fun _ => rfl⟩
    | atom =>
      constructor
      · intro bad; contradiction
      · rintro ⟨t, _, l, r⟩; cases t <;> contradiction
    | join k l r =>
      simp only [matchesType, Bool.and_eq_true, beq_iff_eq, left, right]
      constructor
      · rintro ⟨⟨rfl, x, cx, ax, lx⟩, y, cy, by', ry⟩
        exact ⟨join h x y, by simp [complete, cx, cy], ⟨rfl,ax,by'⟩, rfl,lx,ry⟩
      · rintro ⟨t, c, ta, tb⟩
        cases t with
        | hole | atom => contradiction
        | join i x y =>
          simp only [admits] at ta tb
          simp only [complete, Bool.and_eq_true] at c
          exact ⟨⟨ta.1.trans tb.1.symm, x, c.1, ta.2.1, tb.2.1⟩, y, c.2, ta.2.2, tb.2.2⟩

/-- After explicit specialization, read the written value packets from
    inner to outer. A missing type can still be a function. -/
def accepts : Shape → List Shape → Shape → Bool
  | ty, [], goal => matchesType ty goal
  | hole, _ :: _, _ => true
  | join h domain rest, packet :: packets, goal =>
    h == 1 && matchesType packet domain && accepts rest packets goal
  | atom _, _ :: _, _ => false

def expected (packets : List Shape) (goal : Shape) :=
  packets.foldr (join 1) goal

theorem stages (ty : Shape) (packets : List Shape) (goal : Shape) :
    accepts ty packets goal = matchesType ty (expected packets goal) := by
  induction packets generalizing ty with
  | nil =>
    cases ty <;> simp [accepts, expected, matchesType]
  | cons pkt rest ih =>
    have symm : ∀ x y, matchesType x y = matchesType y x := by
      intro x y
      apply Bool.eq_iff_iff.mpr
      simp only [common]
      exact ⟨fun ⟨t,c,a,b⟩ => ⟨t,c,b,a⟩, fun ⟨t,c,a,b⟩ => ⟨t,c,b,a⟩⟩
    cases ty with
    | hole | atom => simp [expected, accepts, matchesType]
    | join h dom out =>
      rw [accepts, ih, symm pkt dom]
      simp [expected, matchesType]

def ordinaryMenu (scope : List (Nat × Shape)) (packets : List Shape) (goal : Shape) :=
  scope.filter fun e => accepts e.2 packets goal

theorem ordinary_eligible :
    (key, ty) ∈ ordinaryMenu scope packets goal ↔
    (key, ty) ∈ scope ∧
      ∃ t, complete t = true ∧ admits ty t ∧ admits (expected packets goal) t := by
  simp [ordinaryMenu, stages, common]

theorem determined (cx : complete x = true) (w : admits x t) : x = t := by
  induction x generalizing t with
  | hole => contradiction
  | atom => cases t <;> simp_all [admits]
  | join h a b l r =>
    cases t <;> simp [admits] at w
    simp [complete] at cx
    rw [w.1, l cx.1 w.2.1, r cx.2 w.2.2]

theorem exact_when_known (cx : complete x = true) (cy : complete y = true) :
    matchesType x y = true ↔ x = y := by
  rw [common]
  constructor
  · rintro ⟨_, _, a, b⟩
    exact (determined cx a).trans (determined cy b).symm
  · rintro rfl
    obtain ⟨t, c, a⟩ := inhabited x
    exact ⟨t, c, a, a⟩

/-- Head 0 is a product. Other labels encode arrows, nominal applications,
    sums and quantification. The last receiver can consume a whole suffix. -/
def suffixes : Shape → List Shape
  | join 0 a b => join 0 a b :: suffixes b
  | t => [t]

def positions (first : Bool) (input : Shape) : List Shape :=
  if first then
    match input with
    | join 0 a b => [join 0 a b, a]
    | x => [x]
  else suffixes input

def permitted (first : Bool) (receiver input : Shape) : Bool :=
  (positions first input).any fun x => matchesType x receiver

theorem first_position :
    permitted true receiver (join 0 l r) =
      (matchesType (join 0 l r) receiver || matchesType l receiver) := by
  simp [permitted, positions]

theorem last_position :
    permitted false receiver (join 0 l r) =
      (matchesType (join 0 l r) receiver || permitted false receiver r) := by
  simp [permitted, positions, suffixes]

inductive Candidate where
  | value
  | unknown
  | function (input : Shape)
  deriving DecidableEq

def offer (first : Bool) (receiver : Shape) (packet : Option Shape) (c : Candidate) : Bool :=
  match receiver, c with
  | hole, _ | _, .unknown => true
  | _, .value => false
  | _, .function domain =>
    match packet with
    | some p => matchesType domain p
    | none => permitted first receiver domain

def menu (scope : List (Nat × Candidate)) (first : Bool) (receiver : Shape) (packet : Option Shape) :=
  scope.filter fun entry => offer first receiver packet entry.2

theorem lexical : menu scope first hole packet = scope := by
  simp [menu, offer]

theorem in_scope (h : item ∈ menu scope first receiver packet) : item ∈ scope :=
  (List.mem_filter.mp h).1

theorem function_eligible (known : receiver ≠ hole) :
    (name, Candidate.function input) ∈ menu scope first receiver none ↔
      (name, Candidate.function input) ∈ scope ∧
      ∃ p ∈ positions first input, ∃ t, complete t = true ∧ admits p t ∧ admits receiver t := by
  cases receiver <;> simp_all [menu, offer, permitted, List.any_eq_true, common]

theorem packet_eligible (known : receiver ≠ hole) :
    (name, Candidate.function input) ∈ menu scope first receiver (some packet) ↔
      (name, Candidate.function input) ∈ scope ∧
      ∃ t, complete t = true ∧ admits input t ∧ admits packet t := by
  cases receiver <;> simp_all [menu, offer, common]

end Completion

namespace Rewrite

/-- A callee includes its binding identity and any written type applications.
    The two lists are the original arguments before and after the selected
    nested call. Frames run from the innermost to the outermost call. -/
structure Frame (F A : Type) where
  callee : F
  left : List A
  right : List A
  first : Bool

variable {F A : Type}

def valid (step : Frame F A) : Prop :=
  if step.first then step.left = [] else step.right = []

def ordinary (app : F → List A → A) (inner : A) (step : Frame F A) : A :=
  app step.callee (step.left ++ inner :: step.right)

def lowered (app : F → List A → A) (inner : A) (step : Frame F A) : A :=
  let others := step.left ++ step.right
  let args := if step.first then inner :: others else others ++ [inner]
  app step.callee args

theorem endpoint (app : F → List A → A) (inner : A) (h : valid step) :
    lowered app inner step = ordinary app inner step := by
  unfold valid at h
  unfold lowered ordinary
  split at h <;> simp_all

/-- The result is equality of the rebuilt tree, so it holds even for an
    observation that records all effects or diverges on one argument. -/
theorem chain (app : F → List A → A) (base : A) (frames : List (Frame F A))
    (checked : ∀ f ∈ frames, valid f) :
    frames.foldl (lowered app) base = frames.foldl (ordinary app) base := by
  induction frames generalizing base with
  | nil => rfl
  | cons f rest ih =>
    simp only [List.foldl, endpoint app base (checked f (by simp))]
    exact ih _ (fun g m => checked g (.tail _ m))

end Rewrite

end Kio.Editor
