import KioSurface.BackendOpening
import KioSurface.BackendCallbacks
import KioSurface.BackendLexical
import KioSurface.Backend
import KioSurface.BackendPackage
import KioSurface.BackendFamilies
import KioSurface.BackendSignatures
import KioSurface.BackendPlans
import KioSurface.BackendFiles
import KioSurface.BackendNumbers
import KioSurface.BackendBody
import KioSurface.BackendStages
import KioSurface.BackendErasure
import KioSurface.BackendPrefix
import KioSurface.BackendWrappers
import KioSurface.BackendInstances
import KioSurface.BackendClosures
import KioSurface.BackendReferences

open Kio.Backend

#print axioms Opening.applied
#print axioms Opening.fused
#print axioms Opening.count
#print axioms Opening.opened
#print axioms Opening.captured
#print axioms Opening.prepared
#print axioms Delivery.restored
#print axioms Delivery.grouped
#print axioms Delivery.partition
#print axioms Delivery.run
#print axioms Delivery.client
#print axioms Callbacks.rules
#print axioms Callbacks.returned
#print axioms Lexical.push
#print axioms Lexical.bare
#print axioms Lexical.inserted
#print axioms Lexical.reserve
#print axioms Lexical.program
#print axioms Package.retrieve
#print axioms Package.pair
#print axioms Package.assign
#print axioms Package.checked
#print axioms Package.retained
#print axioms Package.client
#print axioms Package.call
#print axioms Plans.fetch
#print axioms Plans.stable
#print axioms Plans.paired
#print axioms Plans.unique
#print axioms Plans.retrieve
#print axioms Plans.divided
#print axioms Signatures.sound
#print axioms Signatures.collect
#print axioms Signatures.published
#print axioms Signatures.applyVia
#print axioms Signatures.applyTwice
#print axioms Signatures.makeStep
#print axioms Signatures.makeLogger
#print axioms Signatures.wrongReturn
#print axioms Files.cut
#print axioms Files.splitTree
#print axioms Files.written
#print axioms Files.schedule
#print axioms Numbers.integral
#print axioms Numbers.zeroes
#print axioms Numbers.point
#print axioms Numbers.extremes
#print axioms Numbers.narrow
#print axioms Body.sequence
#print axioms Body.body
#print axioms Body.collected
#print axioms staged
#print axioms call_order
#print axioms prepare_correct
#print axioms either_order
#print axioms chain
#print axioms selected
#print axioms reservation
#print axioms history
#print axioms project_reservation
#print axioms shared_history
#print axioms roundtrip
#print axioms dispatch_payload
#print axioms walk_decode
#print axioms cases_original
#print axioms switch_original
#print axioms fused_call
#print axioms stopped_chain
#print axioms keep_left
#print axioms callback
#print axioms Typed.agreement
#print axioms Typed.pick_payload
#print axioms retained
#print axioms boundary_order
#print axioms forwarded_call
#print axioms grouped_reads
#print axioms observation
#print axioms return_guard
#print axioms cleanup
#print axioms unwind
#print axioms nested_unwind
#print axioms reentry
#print axioms preservation

#print axioms pass_correct
#print axioms epoch_correct
#print axioms Families.pass
#print axioms Families.grouped
#print axioms Families.history
#print axioms blocked_bound
#print axioms enough_names
#print axioms suffix_lookup
#print axioms References.coherent
#print axioms References.resolves
#print axioms References.generate
#print axioms Stages.reads
#print axioms Stages.ordered
#print axioms Stages.append
#print axioms Stages.failure
#print axioms Stages.operand_failure
#print axioms Typed.Erasure.unique
#print axioms Typed.Erasure.correct
#print axioms Typed.Erasure.layout
#print axioms Typed.Erasure.specialize
#print axioms Typed.Erasure.published
#print axioms Typed.Erasure.decode
#print axioms Typed.Erasure.result
#print axioms Prefix.execution
#print axioms Prefix.reads
#print axioms Prefix.selected
#print axioms Prefix.append
#print axioms Prefix.chunks
#print axioms Prefix.factories
#print axioms Prefix.complete
#print axioms Instances.allocation
#print axioms Instances.distinct
#print axioms Instances.stable
#print axioms Instances.relay_after_creation
#print axioms Instances.execute
#print axioms Instances.delivery
#print axioms Machine.bind_value
#print axioms Machine.specialize
#print axioms Machine.value
#print axioms Machine.move
#print axioms Machine.request
#print axioms Machine.unique
#print axioms Machine.advance
#print axioms Machine.observed
#print axioms Machine.result
#print axioms Machine.safe
#print axioms Machine.resume
#print axioms Machine.checked
#print axioms Machine.instantiate
#print axioms Machine.apply
#print axioms Machine.protocol
#print axioms Machine.Witness.linked
#print axioms Machine.Witness.order
#print axioms Machine.Witness.typed

#print axioms Closures.enter_saved
#print axioms Closures.lexical
#print axioms Closures.bind_saved
#print axioms Closures.ready
#print axioms Closures.invoke_saved
#print axioms Closures.advance_saved
#print axioms Closures.step
#print axioms Closures.unique
#print axioms Closures.simulate
#print axioms Closures.follows
#print axioms Closures.installed
#print axioms Closures.Relay.sequence
#print axioms Closures.Relay.chain
#print axioms Closures.Relay.client
#print axioms Closures.Relay.nested

-- Owners in decreasing allocation priority. Two can share a native key
-- only if their receivers are disjoint. Independent bits select each
-- competing pair, including a conflict with only the second owner.
private def assignment (a b c limit reserved forbidden shared seed : Nat) : String :=
  let o : Overlap := fun i j => i == j || shared.testBit (i + j - 1)
  let kept := seed == 1 && forbidden == 0
  let incoming := [0, 1, 2].filter fun i => i != 1 || !kept
  let env := if kept then [(1, 1)] else []
  let preferred := fun i : Nat => if i == 0 then a else if i == 1 then b else c
  let req := incoming.map fun i =>
    let ban := (if reserved == 1 then [0] else []) ++
      (if i == 1 && forbidden == 1 then [1] else [])
    Request.mk i (preferred i) (List.range limit) ban
  let (out, failed) := allocate o env req
  let assigned := [0, 1, 2].map fun i =>
    match out.find? (fun p => p.2 == i) with
    | some (k, _) =>
      (if (kept && i == 1) || k == preferred i then "K" else "k") ++ toString k
    | none => "-"
  let retry := failed.map fun r => toString r.owner
  String.intercalate " " (assigned ++ ["|"] ++ retry)

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected a name allocation output path")
  IO.FS.withFile file .write fun stream => do
    for code in [:27] do
      let (a, b, c) := (code / 9, code / 3 % 3, code % 3)
      for limit in [0, 1, 4] do
        for mask in [:64] do
          let (reserved, forbidden) := (mask / 32, mask / 16 % 2)
          let (shared, seed) := (mask / 2 % 8, mask % 2)
          let inputs := [a, b, c, limit, reserved, forbidden, shared, seed]
          let result := assignment a b c limit reserved forbidden shared seed
          stream.putStrLn (String.intercalate " " (inputs.map toString) ++ " " ++ result)
