import KioPrime.Growth
import KioPrime.Header

namespace Kio.Prime.Normalization.Modules

/-- Each entry records a use at its lexical scope. A local binding,
    inaccessible item or unresolved name cannot supply an import. -/
abbrev Site := Header.Binders × Header.Use

def port (decode : Nat → Ty) (w : Header.World) (env : Header.Header)
    (c : Header.Path) (site : Site) : Option Port :=
  match Header.resolve w env site.1 c site.2 with
  | some (.imported _ _ d) => some (d.identity, decode d.signature)
  | _ => none

def importSlots (decode : Nat → Ty) (w : Header.World) (env : Header.Header)
    (c : Header.Path) (sites : List Site) : Option Layout :=
  sites.mapM (port decode w env c)

private theorem images {f : Site → Option Port} {sites : List Site}
    (ok : sites.mapM f = some slots) :
    sites.map f = slots.map some := by
  induction sites generalizing slots with
  | nil => simp at ok; subst slots; rfl
  | cons s sites ih =>
    cases a : f s <;> cases b : sites.mapM f <;> simp [List.mapM_cons, a, b] at ok
    subst slots
    simp only [List.map_cons, a, ih b]

/-- No second successful pass is assumed. Old occurrences still resolve
    in order, including repeated references and distinct aliases. -/
theorem preservedImports (growth : Header.Grows w v) (ok : Header.admit env = true)
    (also : Header.admit larger = true) (add : env ⊆ larger)
    (built : importSlots decode w env c sites = some slots) :
    importSlots decode v larger c sites = some slots := by
  unfold importSlots at *
  induction sites generalizing slots with
  | nil => exact built
  | cons site sites ih =>
    cases a : port decode w env c site <;>
      cases b : sites.mapM (port decode w env c) <;>
      simp [List.mapM_cons, a, b] at built
    subst slots
    have keep : port decode v larger c site = port decode w env c site := by
      unfold port at a ⊢
      split at a
      · rename_i p n d hit
        rw [Header.selected growth ok also add _ _ _ hit]
      · contradiction
    simp only [List.mapM_cons, keep, a, ih b]
    rfl

/-- The import at a given index has the identity and decoded type of
    that occurrence. Inclusion alone would not detect a permutation. -/
theorem slotAt {i : Nat} (built : importSlots decode w env c sites = some slots)
    (atSite : sites[i]? = some site)
    (hit : Header.resolve w env site.1 c site.2 = some (.imported p n d)) :
    slots[i]? = some (d.identity, decode d.signature) := by
  have eq := congrArg (fun xs => xs[i]?) (images built)
  simp only [List.getElem?_map, atSite, Option.map_some, port, hit] at eq
  cases found : slots[i]? <;> simp [found] at eq
  rw [eq]

/-- Follow the selected declaration through both independent changes.
    In particular the linker key comes from the declaration, never from
    the alias or the position it happens to occupy. -/
theorem retained (growth : Header.Grows w v) (ok : Header.admit env = true)
    (also : Header.admit larger = true) (add : env ⊆ larger)
    (hit : Header.resolve w env site.1 c site.2 = some (.imported p n d))
    (included : site ∈ sites) (built : importSlots decode v larger c sites = some more) :
    (d.identity, decode d.signature) ∈ more := by
  have eq := images built
  have mem := List.mem_map_of_mem (f := port decode v larger c) included
  rw [eq, port, Header.selected growth ok also add _ _ _ hit] at mem
  simpa using mem

/-- Derive the layout inclusion used by the typed linker and the
    closure machine from the two successful resolution passes. -/
theorem importedSubset (growth : Header.Grows w v) (ok : Header.admit env = true)
    (also : Header.admit larger = true) (add : env ⊆ larger)
    (old : importSlots decode w env c earlier = some needs)
    (new : importSlots decode v larger c sites = some more) (used : earlier ⊆ sites) :
    needs ⊆ more := by
  intro key mem
  have present := List.mem_map_of_mem (f := some) mem
  rw [← images old, List.mem_map] at present
  obtain ⟨site, use, hit⟩ := present
  unfold port at hit
  split at hit
  · obtain rfl := Option.some.inj hit
    exact retained growth ok also add (by assumption) (used use) new
  · contradiction

end Kio.Prime.Normalization.Modules
