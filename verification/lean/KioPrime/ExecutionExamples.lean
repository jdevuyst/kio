import KioPrime.ExecutableReferences

open Kio.Prime.Execution

#print axioms CBV.compatible
#print axioms progress
#print axioms returnsValue
#print axioms noClosedBottom
#print axioms loopTrialBottom
#print axioms RefTree.Contracts.derives
#print axioms RefTree.Move.preserves
#print axioms RefTree.Depends.allowed
#print axioms RefTree.pureHostFree
#print axioms RefTree.Move.hostFree
#print axioms closedHostFreeReturns

def main : IO Unit := pure ()
