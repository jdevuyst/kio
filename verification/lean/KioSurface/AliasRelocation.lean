import KioSurface.AliasExpansion

namespace Kio.AliasExpansion.Relocation

open Kio.StructuralRecursion.Fuel

/-- A definition has a new table position after linking. A formal
    parameter has a position inside that definition and never moves. -/
def term (slot : Nat → Nat) : Term → Term
  | .rigid => .rigid
  | .neutral => .neutral
  | .formal i => .formal i
  | .alias i => .alias (slot i)
  | .app f a => .app (term slot f) (term slot a)

def declaration (slot : Nat → Nat) (d : Alias) : Alias :=
  { d with body := term slot d.body }

def saved (slot : Nat → Nat) : View → View
  | .close e env => .close (term slot e) (env.map (saved slot))

def Keeps (old new : Table) (slot : Nat → Nat) :=
  ∀ i d, old[i]? = some d → new[slot i]? = some (declaration slot d)

/-- A captured argument can point to a different defining module than
    the alias that receives it. Transport every saved environment. -/
theorem expansion (kept : Keeps old new slot) (seen : Expand old v xs result) :
    Expand new (saved slot v) (xs.map (saved slot)) result := by
  induction seen using Expand.rec
      (motive_2 := fun args ns _ => Children new (args.map (saved slot)) ns) with
  | rigid _ ih => simp only [saved, term]; exact .rigid ih
  | neutral => simp only [saved, term]; exact .neutral
  | formal hit _ ih =>
    simp only [saved, term]
    exact .formal (by rw [List.getElem?_map, hit]; rfl) ih
  | app _ ih =>
    simp only [saved, term, List.map_cons] at ih ⊢
    exact .app ih
  | partialHead hit short _ ih =>
    simp only [saved, term]
    exact .partialHead (kept _ _ hit) (by simpa [declaration] using short) ih
  | full hit enough _ ih =>
    simp only [saved, term]
    apply Expand.full (kept _ _ hit) (by simpa [declaration] using enough)
    simpa only [saved, declaration, List.map_take, List.map_drop] using ih
  | nil => exact .nil
  | cons _ _ ih rest => exact .cons ih rest

/-- A successful original observation determines the only possible
    observation after relocation. The executable comparison can use
    different depth bounds in the two runs. -/
theorem agreement (kept : Keeps old new slot)
    (seen : observe old depth v xs = some t)
    (later : observe new depth' (saved slot v) (xs.map (saved slot)) = some u) : t = u :=
  unique (expansion kept (sound _ seen)) _ (sound _ later)

/-- Existence as well as agreement. The original typing derivation
    suffices, even when the table also contains unrelated declarations. -/
theorem preserved (kept : Keeps old new slot) (ord : Ordered old)
    (valid : Typed old old.length [] e k) :
    ∃ t, Expand old (.close e []) [] t ∧ Expand new (.close (term slot e) []) [] t ∧
      ∀ limit entry u, Expand new (.close (term slot e) []) [] u →
        bounded limit entry u = fit limit (measure entry t) := by
  obtain ⟨t,seen⟩ := done (termination ord _ valid .nil)
  have later : Expand new (.close (term slot e) []) [] t := by
    simpa only [saved, List.map_nil] using expansion kept seen
  refine ⟨_,seen,later,?_⟩
  intro limit entry u observed
  rw [unique observed _ later, measured]

end Kio.AliasExpansion.Relocation
