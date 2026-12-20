import KioSurface.BackendObservations
import KioSurface.BackendOpening
import KioSurface.BackendCallbacks
import KioSurface.BackendLexical
import KioSurface.Backend
import KioSurface.BackendPackage
import KioSurface.BackendHistory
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
import KioSurface.BackendReplay
import KioSurface.BackendReferences

open Kio.Backend

#print axioms Observations.fields
#print axioms Observations.detects
#print axioms Observations.returned
#print axioms Opening.applied
#print axioms Opening.fused
#print axioms Opening.replayOpening
#print axioms Opening.count
#print axioms Opening.opened
#print axioms Opening.captured
#print axioms Opening.fromConstructor
#print axioms Opening.prepared
#print axioms Delivery.restored
#print axioms Delivery.grouped
#print axioms Delivery.partition
#print axioms Delivery.run
#print axioms Delivery.lookup
#print axioms Delivery.inventory
#print axioms Delivery.client
#print axioms Delivery.recorded
#print axioms Delivery.publish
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
#print axioms preferred_lookup
#print axioms epoch_correct
#print axioms Families.pass
#print axioms Families.grouped
#print axioms Families.history
#print axioms History.retained
#print axioms History.request
#print axioms History.inventory
#print axioms History.allocated
#print axioms History.lawful
#print axioms History.succeeds
#print axioms History.filter_lookup
#print axioms History.stable
#print axioms History.renewal
#print axioms History.coherent_run
#print axioms History.client
#print axioms History.available_name
#print axioms History.extend
#print axioms History.build
#print axioms History.generate
#print axioms blocked_bound
#print axioms enough_names
#print axioms suffix_lookup
#print axioms References.coherent
#print axioms References.resolves_used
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
#print axioms Interaction.replies
#print axioms Interaction.replay
#print axioms Interaction.surplus
#print axioms Interaction.withhold
#print axioms Interaction.delivered
#print axioms Interaction.sameRun
#print axioms Interaction.skipLocal
#print axioms Interaction.reads
#print axioms Interaction.linked
#print axioms Interaction.preserve
#print axioms Interaction.moreImports
#print axioms Interaction.stable
#print axioms Interaction.byName
#print axioms Interaction.importedCall
#print axioms Interaction.interaction
#print axioms Kio.Prime.Host.History.accepted
#print axioms Kio.Prime.Host.consume
#print axioms Interaction.observed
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

-- Normalized keys count trailing underscores. A module arrives after a
-- helper, withdraws and returns. The helper can lose its spelling by
-- renewal or by a change in the legality of its original signature.
private def recorded (a b c mask count : Nat) : IO String := do
  let o : Overlap := fun i j => !mask.testBit 3 || i == j || i == 1 || j == 1
  let reserved := if mask.testBit 0 then [1] else []
  let req := fun i k => Request.mk i k ((List.range 6).map fun n => k + n + 1) reserved
  let m := req 0 a
  let s := req 1 b
  let h := req 2 c
  let change := if mask.testBit 1 then { h with excluded := c :: reserved } else h
  let renew := if mask.testBit 2 then [2] else []
  let steps : List History.Generation :=
    [⟨[h], []⟩, ⟨[m, change], renew⟩, ⟨[s, h], []⟩, ⟨[m, s, h], []⟩]
  let some out := History.run o [] (steps.take count)
    | throw (IO.userError "unexpected exhaustion")
  let answers := [0, 1, 2].map fun i =>
    match out.find? (fun p => p.2 == i) with
    | some (k, _) => toString k
    | none => "-"
  return String.intercalate " " (([a, b, c, mask, count].map toString) ++ answers)

def main (args : List String) : IO Unit := do
  let [file, replay] := args | throw (IO.userError "expected allocation and history paths")
  IO.FS.withFile replay .write fun stream => do
    for code in [:27] do
      for mask in [:16] do
        for count in [1:5] do
          stream.putStrLn (← recorded (code / 9) (code / 3 % 3) (code % 3) mask count)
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
