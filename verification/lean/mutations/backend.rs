use super::{Module, Mutation};

pub(super) const MODULES: &[Module] = &[
    Module {
        file: "KioSurface/Backend.lean",
        namespace: "Kio.Backend",
        cases: &[
            Mutation {
                name: "reverse-arguments",
                old: "stage rest (v :: acc)",
                new: "stage rest (acc ++ [v])",
                witness: r#"example :
    (stage [ret 1, ret 2] [] () : Outcome Unit Nat (List Nat)).answer =
      .ok [2, 1] := rfl
"#,
                theorem: "theorem staged",
                until: "def application",
            },
            Mutation {
                name: "skip-right-factory",
                old: r#"prepare r fun b =>
    match x with
    | .inl p => a p
    | .inr q => b q"#,
                new: r#"match x with
    | .inl p => a p
    | .inr q => prepare r fun b => b q"#,
                witness: r#"example :
    (dispatch (ret (.inl 1)) (.ready (fun x : Nat => ret x))
      (.compute (fun _ => ⟨[(7 : Nat)], (), .ok (fun y : Nat => ret y)⟩)) ()).trace = [ ] := rfl
"#,
                theorem: "theorem either_order",
                until: "inductive Spine",
            },
            Mutation {
                name: "wrong-arm",
                old: "(p.1 + 1, p.2)",
                new: "(p.1, p.2)",
                witness: r#"example : indexed [fun _ => 0, fun _ => 1] (.next (.stop ())) =
    some 0 := rfl
"#,
                theorem: "theorem chain",
                until: "def inject",
            },
            Mutation {
                name: "overwrite-owner",
                old: "if (resolve key env).isSome then",
                new: "if false then",
                witness: r#"example : claim [(0, 1)] 2 [0] = some [(0, 2), (0, 1)] := rfl
"#,
                theorem: "theorem reservation",
                until: "def extend",
            },
            Mutation {
                name: "peel-terminal",
                old: "| 0, v => .stop v",
                new: "| 0, v => .next (.stop v)",
                witness: r#"example :
    let c : Encoding (List Bool) :=
      ⟨(false :: ·), (true :: ·), (fun
        | true :: xs => .inr xs
        | _ :: xs => .inl xs
        | [] => .inl []), (fun _ => rfl), (fun _ => rfl)⟩
    decode (peel c 1 (encode c 1 1 [])) = (2, []) := rfl
"#,
                theorem: "theorem roundtrip",
                until: "theorem dispatch_payload",
            },
            Mutation {
                name: "wrong-declared-result",
                old: "(p : V × V) : V := p.1",
                new: "(p : V × V) : V := p.2",
                witness: "example : erasedLeft (1, 2) = 2 := rfl",
                theorem: "theorem keep_left",
                until: "theorem callback",
            },
            Mutation {
                name: "replace-captured-host",
                old: r#"  fn.body fn.saved x
"#,
                new: r#"  fn.body guest x
"#,
                witness: r#"example : invoke 2 ⟨1, fun host _ => host⟩ () = 2 := rfl
"#,
                theorem: "theorem retained",
                until: "abbrev Heap",
            },
            Mutation {
                name: "skip-result",
                old: "agrees h stack && valid a",
                new: "agrees h stack && (valid a || true)",
                witness: r#"example :
    (finish (E := Nat) (fun _ => 0) [] (fun _ => false) (.ok 1)).1 = .returned 1 := rfl
"#,
                theorem: "theorem return_guard",
                until: "theorem cleanup",
            },
            Mutation {
                name: "stale-frame",
                old: "(reply, stack.tail)",
                new: "(reply, stack)",
                witness: r#"example :
    (finish (fun _ => 0) [[]] (fun _ : Nat => true) (.error 1)).2 = [[]] := rfl
"#,
                theorem: "theorem cleanup",
                until: "theorem unwind",
            },
            Mutation {
                name: "skip-reentry",
                old: "if agrees h outer && admit then",
                new: "if admit then",
                witness: r#"example :
    (checked [[(0, 1)]] [] (fun _ => true) true (fun h => ⟨[(3 : Nat)], h, .ok 2⟩)
      (fun _ => 0)).1 = [3] := rfl
"#,
                theorem: "theorem reentry",
                until: "theorem preservation",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendAllocation.lean",
        namespace: "Kio.Backend",
        cases: &[
            Mutation {
                name: "ignore-native-exclusions",
                old: "match (keys r).find? (available o env r)",
                new: "match (keys r).find? (fun k => !busy o env k r.owner)",
                witness: r#"example : passNames (fun _ _ => true) (fun r => [r.preferred]) []
    [⟨0, 1, [], [1]⟩] = ([(1, 0)], []) := rfl
"#,
                theorem: "theorem pass_correct",
                until: "def Request.keys",
            },
            Mutation {
                name: "let-fallback-take-direct-name",
                old: "let (preferred, retry) := passNames o (fun r => [r.preferred]) env rs",
                new: "let (preferred, retry) := passNames o (fun r => r.preferred :: r.fallbacks) env rs",
                witness: r#"example : allocate (fun _ _ => true) []
    [⟨1, 4, [5, 6], [4]⟩, ⟨2, 5, [6], []⟩] = ([(6, 2), (5, 1)], []) := rfl
"#,
                theorem: "theorem preferred_lookup",
                until: "theorem epoch_correct",
            },
            Mutation {
                name: "forget-displaced-owners",
                old: "passNames o Request.fallbacks preferred retry",
                new: "passNames o Request.fallbacks preferred (retry.take 0)",
                witness: r#"example : allocate (fun _ _ => true) [(4, 2)]
    [⟨1, 4, [5], []⟩] = ([(4, 2)], []) := rfl
"#,
                theorem: "theorem epoch_correct",
                until: "theorem blocked_bound",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendBody.lean",
        namespace: "Kio.Backend.Body",
        cases: &[
            Mutation {
                name: "body-reverse-operands",
                old: "ret saved.reverse",
                new: "ret saved",
                witness: r#"private def sample : Native Nat Unit Nat Nat :=
  ⟨fun _ e => e 0, fun x => (x == 0, x+5),
    fun p xs _ => ⟨[p], (), .ok (xs.headD p)⟩⟩
private def run (term : Expr Nat) := execute sample (fun i => i+1) (emit id term) ()
example : (run (.apply 3 (.cons (.read 0) (.cons (.read 1) .nil)))).answer
    = .ok 2 := rfl
"#,
                theorem: r#"mutual
  theorem body "#,
                until: "end Kio.Backend.Body",
            },
            Mutation {
                name: "body-forget-payload",
                old: "then execute m (push payload e) l",
                new: "then execute m e l",
                witness: r#"private def sample : Native Nat Unit Nat Nat :=
  ⟨fun _ e => e 0, fun x => (x == 0, x+5),
    fun p xs _ => ⟨[p], (), .ok (xs.headD p)⟩⟩
private def run (term : Expr Nat) := execute sample (fun i => i+1) (emit id term) ()
example : (run (.choose (.apply 0 .nil) (.read 0) (.read 1))).answer
    = .ok 1 := rfl
"#,
                theorem: r#"mutual
  theorem body "#,
                until: "end Kio.Backend.Body",
            },
            Mutation {
                name: "body-drop-sequence",
                old: ".discard (emit tag x) (emit tag b)",
                new: "let _ := emit tag x; emit tag b",
                witness: r#"private def sample : Native Nat Unit Nat Nat :=
  ⟨fun _ e => e 0, fun x => (x == 0, x+5),
    fun p xs _ => ⟨[p], (), .ok (xs.headD p)⟩⟩
private def run (term : Expr Nat) := execute sample (fun i => i+1) (emit id term) ()
example : (run (.seq (.apply 9 .nil) (.read 0))).trace = [] := rfl
"#,
                theorem: r#"mutual
  theorem body "#,
                until: "end Kio.Backend.Body",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendBoolean.lean",
        namespace: "Kio.Backend.Boolean",
        cases: &[
            Mutation {
                name: "if-factory-order",
                old: r#"prepare l fun yes =>
      prepare r fun no =>"#,
                new: r#"prepare r fun no =>
      prepare l fun yes =>"#,
                witness: r#"private def factory (n : Nat) : Handler Unit Nat Nat :=
  .compute fun s => ⟨[n], s, .ok (ret n)⟩
example : (recovered (fun _ => ret true) (.ready ()) (factory 1) (factory 2) ()).trace = [2,1] := rfl
"#,
                theorem: "theorem order",
                until: "def short",
            },
            Mutation {
                name: "if-invoke-wrong-arm",
                old: "| false => no",
                new: "| false => if false then no else yes",
                witness: r#"example : (branch (σ := Unit) (E := Nat) (ret false) (ret 1) (ret 2) ()).answer =
  .ok 1 := rfl
"#,
                theorem: "theorem order",
                until: "def short",
            },
            Mutation {
                name: "logic-invoke-skipped-arm",
                old: "if on then branch (read v) run (ret v)",
                new: "if on then branch (read v) run run",
                witness: r#"example : (short (σ := Unit) (E := Nat) true (fun _ => ret false)
  (.ready 17) (.ready (ret 18)) ()).answer = .ok 18 := rfl
"#,
                theorem: "theorem retains",
                until: "theorem literal",
            },
            Mutation {
                name: "logic-reread-left",
                old: "else branch (read v) (ret v) run",
                new: "else branch (read v) (produce left) run",
                witness: r#"example : (short (E := Nat) false (fun _ => ret true)
  (.compute fun n => ⟨[n], n+1, .ok n⟩) (.ready (ret 3)) 0).answer = .ok 1 := rfl
"#,
                theorem: "theorem retains",
                until: "theorem literal",
            },
            Mutation {
                name: "logic-spurious-reuse",
                old: "| _, .saved | _, .low => .conj",
                new: "| _, .saved | _, .low | _, .other => .conj",
                witness: r#"example : (native (σ := Unit) (E := Nat) (classify .low .other) false
  (ret false) (ret true) ()).answer = .ok false := rfl
"#,
                theorem: "theorem operators",
                until: "end Kio.Backend.Boolean",
            },
            Mutation {
                name: "logic-lost-effect",
                old: "| .disj => if b then ret true else no",
                new: "| .disj => if b then ret true else ret false",
                witness: r#"example : (native (σ := Unit) (E := Nat) (classify .high .other) false
  (ret true) (fun s => ⟨[1], s, .ok false⟩) ()).trace = [] := rfl
"#,
                theorem: "theorem operators",
                until: "end Kio.Backend.Boolean",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendBounded.lean",
        namespace: "Kio.Backend.Bounded",
        cases: &[
            Mutation {
                name: "wrong-decimal-ordinal",
                old: "let digits := Nat.toDigits 10 count",
                new: "let digits := Nat.toDigits 10 (count + 1)",
                witness: r#"example : candidate ['A'] 3 '_' 2 = some ['A', '_', '4'] := rfl
"#,
                theorem: "theorem recover",
                until: "theorem fits",
            },
            Mutation {
                name: "forget-separator-width",
                old: "limit - (1 + digits.length)",
                new: "limit - digits.length",
                witness: r#"example : candidate ['A', 'B', 'C'] 3 '_' 2 = some ['A', 'B', '_', '3'] := rfl
"#,
                theorem: "theorem recover",
                until: "theorem fits",
            },
            Mutation {
                name: "repeat-missing-separator",
                old: "List.replicate count sep",
                new: "List.replicate i sep",
                witness: r#"example : candidate ['A'] 3 '_' 0 = some ['A'] := rfl
"#,
                theorem: "theorem recover",
                until: "theorem fits",
            },
            Mutation {
                name: "drop-compact-initial",
                old: "min cap (28 * suffixes)",
                new: "min cap (27 * suffixes)",
                witness: "example : compact 100 1 0 27 = none := rfl",
                theorem: "theorem enumerate ",
                until: "theorem assignedCompact ",
            },
            Mutation {
                name: "reuse-compact-digit",
                old: "i % 38 :: digits n (i / 38)",
                new: "i % 38 :: digits n i",
                witness: "example : digits 2 1 = [1, 1] := rfl",
                theorem: "private theorem places ",
                until: "theorem enumerate ",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendBranches.lean",
        namespace: "Kio.Backend.Branches",
        cases: &[
            Mutation {
                name: "skip-matching-label",
                old: "if tag = r.label then",
                new: "if tag ≠ r.label then",
                witness: "example : jump 0 (number 0 [⟨7,8⟩]) = none := rfl",
                theorem: "theorem label",
                until: "inductive Program",
            },
            Mutation {
                name: "wrong-decoder-bound",
                old: "decide (n = bs.length + 1 ∧ rows",
                new: "decide (n = bs.length ∧ rows",
                witness: r#"example : accepts [⟨1,2⟩] ⟨3,4⟩
    (.table 1 (number 0 [⟨1,2⟩, ⟨3,4⟩])) = true := rfl"#,
                theorem: "theorem sound",
                until: "end Kio.Backend.Branches",
            },
            Mutation {
                name: "reverse-wire-arms",
                old: "decide (rows = bs ++ [last])",
                new: "decide (rows = [last] ++ bs)",
                witness: "example : accepts [⟨1,2⟩] ⟨3,4⟩ (.vector [⟨3,4⟩, ⟨1,2⟩]) = true := rfl",
                theorem: "theorem sound",
                until: "end Kio.Backend.Branches",
            },
            Mutation {
                name: "wrong-terminal-slot",
                old: "final = last)",
                new: "final.binder = last.binder)",
                witness: "example : accepts [⟨1,2⟩] ⟨3,4⟩ (.binary [⟨1,2⟩] ⟨3,5⟩) = true := rfl",
                theorem: "theorem sound",
                until: "end Kio.Backend.Branches",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendCallbacks.lean",
        namespace: "Kio.Backend.Callbacks",
        cases: &[
            Mutation {
                name: "callback-receiver-after-argument",
                old: "Agree i.heap (related y) (i.source.op i.call [a,u]) (i.native.op (i.tag i.call) [b,v])",
                new: "Agree i.heap (related y) (i.source.op i.call [a,u]) (i.native.op (i.tag i.call) [v,b])",
                witness: r#"def first (X : Type) : Ops Unit X Unit Unit Nat :=
  ⟨fun _ _ => 0, fun a => (a == 0,a), fun _ xs => ret (xs.headD 0)⟩
def test : Interface Unit Unit Unit Unit Unit Nat Nat :=
  ⟨first _, first _, id, (), Eq, fun _ => Eq, Eq, fun a => (a,a), fun a => (a,a)⟩
example : ¬ related test (.arrow .unit .unit) 1 1 := by
  intro h
  rw [related] at h
  have bad := (h 2 2 rfl () () rfl).2.2
  exact (by decide : (1 : Nat) ≠ 2) bad"#,
                theorem: "theorem rules ",
                until: "theorem returned ",
            },
            Mutation {
                name: "callback-lost-choice-tag",
                old: "p.1 = q.1 ∧ (if p.1",
                new: "True ∧ (if p.1",
                witness: r#"def first (X : Type) : Ops Unit X Unit Unit Nat :=
  ⟨fun _ _ => 0, fun a => (a == 0,a), fun _ xs => ret (xs.headD 0)⟩
def test : Interface Unit Unit Unit Unit Unit Nat Nat :=
  ⟨first _, first _, id, (), Eq, fun _ => Eq, Eq, fun a => (a,a), fun a => (a,a)⟩
example : related { test with unit := fun _ _ => True }
    (.choice .unit .unit) 0 1 := by
  rw [related]
  exact ⟨trivial,trivial⟩"#,
                theorem: "theorem rules ",
                until: "theorem returned ",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendCarrier.lean",
        namespace: "Kio.Backend.Carrier",
        cases: &[
            Mutation {
                name: "erase-outer-argument",
                old: "then args.flatMap (captures i)",
                new: "then []",
                witness: "example : captures 1 (.named 7 [.var 1, .var 0]) = [] := by simp [captures, mentions]",
                theorem: "theorem visible ",
                until: "def pack ",
            },
            Mutation {
                name: "retain-closed-argument",
                old: "if i == k then [] else [.var k]",
                new: "if i == k then [.var i] else [.var k]",
                witness: "example : (captures 1 (.var 1)).length = 1 := by simp [captures]",
                theorem: "theorem visible ",
                until: "def pack ",
            },
            Mutation {
                name: "forget-enclosing-order",
                old: "some (min i j)",
                new: "some (max i j)",
                witness: "example : dep (.quant 1 (.node .fn (.bound 1) (.bound 0))) = none := rfl",
                theorem: "theorem combine",
                until: "theorem minimum",
            },
            Mutation {
                name: "treat-local-as-captured",
                old: "if dep t = some i then none else dep t",
                new: "if dep t = some i then dep t else none",
                witness: "example : dep (.quant 1 (.bound 1)) = some 1 := rfl",
                theorem: "theorem minimum",
                until: "theorem independent",
            },
            Mutation {
                name: "reverse-capture-order",
                old: "left.fields ++ right.fields",
                new: "right.fields ++ left.fields",
                witness: r#"example : (factor (.node .fn (.node .prod (.bound 0) (.outside 1))
    (.outside 2))).fields = [.outside 2, .outside 1] := rfl"#,
                theorem: "theorem compositional",
                until: "theorem apply_stage",
            },
            Mutation {
                name: "collapse-unused-stage",
                old: ": Plan := bindAt i (factor body)",
                new: " : Plan := let _ := i; factor body",
                witness: "example : (stage 0 (.outside 1)).shape = .hole := rfl",
                theorem: "theorem apply_stage",
                until: "inductive Kind",
            },
            Mutation {
                name: "keep-domain-as-residual",
                old: "some (.arrow _ r), n + 1 => drop (some r) n",
                new: "some (.arrow d _), n + 1 => drop (some d) n",
                witness: r#"example : drop (some (.arrow .star (.arrow .star .star))) 1 =
    some .star := rfl"#,
                theorem: "theorem residual",
                until: "def tree",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendClosures.lean",
        namespace: "Kio.Backend.Closures",
        cases: &[
            Mutation {
                name: "closure-rebind-host",
                old: "(.closure b env)",
                new: "(.closure b (fun _ => .host 0 0))",
                witness: r#"example :
  readback (prepare (fun _ => .host 4 0) (.lam (.var 1))) = .lam (.var 1) := rfl"#,
                theorem: "theorem lexical",
                until: "theorem bind_saved",
            },
            Mutation {
                name: "closure-skip-argument",
                old: ", v => .next (prepare (extend v saved) b)",
                new: ", _ => .next (prepare saved b)",
                witness: r#"example : call (.closure (.var 0) (fun _ => .host 4 0)) .unit =
  .next (.loaded (.host 4 0)) := rfl"#,
                theorem: "theorem invoke_saved",
                until: "theorem advance_saved",
            },
            Mutation {
                name: "closure-invent-value-slot",
                old: "| .poly b saved => .next (prepare saved b)",
                new: "| .poly b saved => .next (prepare (extend .unit saved) b)",
                witness: r#"example : advanceStage (.poly (.var 0) (fun _ => .host 4 0)) =
  .next (.loaded .unit) := rfl"#,
                theorem: "theorem advance_saved",
                until: "theorem step",
            },
            Mutation {
                name: "closure-abandon-caller",
                old: "frame (restart v)",
                new: "restart v",
                witness: r#"example : waitFor .advance Action.returned (.request 1 0 .unit Work.loaded) =
  .request 1 0 .unit Work.loaded := rfl"#,
                theorem: "theorem frame",
                until: "theorem invoke_saved",
            },
            Mutation {
                name: "relay-calls-itself",
                old: "(extend (delivery i) (fun _ => f))",
                new: "(extend (delivery i) (extend (source i) (fun _ => f)))",
                witness: r#"example : quoteV (relay 1 (source 0)) = quoteV (relay 1 (source 1)) := rfl
end Relay"#,
                theorem: "theorem saved",
                until: "def capture",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendDelivery.lean",
        namespace: "Kio.Backend.Delivery",
        cases: &[
            Mutation {
                name: "print-other-file",
                old: "(k, print k p)",
                new: "(k, print (k+1) p)",
                witness: "example : save (fun k (_ : Page Unit) => [k]) [(0, ⟨[],[]⟩)] = [(0,[1])] := rfl",
                theorem: "theorem restored",
                until: "structure LayoutOk",
            },
            Mutation {
                name: "read-other-file",
                old: "(disk k).bind (parse k)",
                new: "(disk k).bind (parse (k+1))",
                witness: r#"example : load (fun k _ => if k = 0 then some (⟨[], []⟩ : Page Unit) else none)
  (fun _ => some []) [0] = [] := rfl"#,
                theorem: "theorem restored",
                until: "structure LayoutOk",
            },
            Mutation {
                name: "skip-routed-page",
                old: "route p == path",
                new: "route p == path + 1",
                witness: "example : block (fun _ => 0) [(1,2)] 0 = [] := rfl",
                theorem: "theorem grouped",
                until: "def split",
            },
            Mutation {
                name: "drop-first-definition",
                old: "(block body bs k)",
                new: "(block body (bs.drop 1) k)",
                witness: r#"example : ((split (fun _ => some Signatures.via) id [(0,0)] [(0,0)]
  (fun _ => 0) (fun _ => 0) [0]).flatMap (fun p => p.2.code)).length = 0 := rfl"#,
                theorem: "theorem partition",
                until: "def Delivered",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendDispatch.lean",
        namespace: "Kio.Backend",
        cases: &[
            Mutation {
                name: "miss-advance",
                old: "walk c n (i+1) y",
                new: "walk c n i y",
                witness: r#"example :
    let c : Encoding (List Bool) :=
      ⟨(false :: ·), (true :: ·), (fun
        | true :: xs => .inr xs
        | _ :: xs => .inl xs
        | [] => .inl []), (fun _ => rfl), (fun _ => rfl)⟩
    walk c 2 0 [true, false] = (0, []) := rfl
"#,
                theorem: "theorem walk_decode",
                until: "abbrev Arm",
            },
            Mutation {
                name: "factory-before-scrutinee",
                old: "seqRun input fun v => prepare first fun f =>",
                new: "prepare first fun f => seqRun input fun v =>",
                witness: r#"example :
    let c : Encoding (List Bool) :=
      ⟨(false :: ·), (true :: ·), (fun
        | true :: xs => .inr xs
        | _ :: xs => .inl xs
        | [] => .inl []), (fun _ => rfl), (fun _ => rfl)⟩
    let input : Run Unit Nat (List Bool) := fun _ => ⟨[1], (), .ok [true]⟩
    let first : Factory Unit Nat (Arm Unit Nat (List Bool) Nat) :=
      .compute (fun _ => ⟨[2], (), .ok (fun _ => ret 0)⟩)
    (fused c input first [] (fun _ => ret 1) (ret 2) ()).trace = [2, 1] := rfl
"#,
                theorem: "theorem fused_call",
                until: "def resumePair",
            },
            Mutation {
                name: "reverse-inner-handlers",
                old: "dispatch (ret (c.view tail)) l r",
                new: "dispatch (ret (c.view tail)) r l",
                witness: r#"example :
    let c : Encoding (List Bool) :=
      ⟨(false :: ·), (true :: ·), (fun
        | true :: xs => .inr xs
        | _ :: xs => .inl xs
        | [] => .inl []), (fun _ => rfl), (fun _ => rfl)⟩
    let factory (n : Nat) : Factory Unit Nat (Arm Unit Nat (List Bool) Nat) :=
      .compute (fun _ => ⟨[n], (), .ok (fun _ => ret n)⟩)
    let last := resumePair c (factory 1) (factory 2)
    ((switchBody c last [fun _ => ret 0] [true, false]).getD (ret 3) ()).trace = [2, 1] := rfl
"#,
                theorem: "theorem stopped_chain",
                until: "end Kio.Backend",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendDomains.lean",
        namespace: "Kio.Backend.Typed.Packets",
        cases: &[
            Mutation {
                name: "drop-checked-tail",
                old: "| 1, x :: xs => [x :: xs]",
                new: "| 1, x :: _ => [[x]]",
                witness: r#"example : groups 1 [1, 2] = [[1]] := rfl
"#,
                theorem: "theorem nativeArgs",
                until: "inductive Stage",
            },
            Mutation {
                name: "flatten-native-arguments",
                old: "| 1, x :: xs => [x :: xs]",
                new: "| 1, x :: xs => (x :: xs).map (fun a => [a])",
                witness: r#"example : groups 1 [1, 2] = [[1], [2]] := rfl
"#,
                theorem: "theorem nativeArgs",
                until: "theorem partition",
            },
            Mutation {
                name: "require-erased-argument",
                old: r#"| .erased => []
  | .value n xs"#,
                new: r#"| .erased => [[]]
  | .value n xs"#,
                witness: r#"example : domains (Stage.erased (V := Nat)) = [[]] := rfl
"#,
                theorem: "theorem covered",
                until: "inductive Layout",
            },
            Mutation {
                name: "merge-member-kinds",
                old: "| .projector t m => [3,t,m]",
                new: "| .projector t m => [2,t,m]",
                witness: "example : siteKey ([0], .ctor 1 2) = siteKey ([0], .projector 1 2) := rfl",
                theorem: "theorem identity ",
                until: "abbrev Entry ",
            },
            Mutation {
                name: "wrong-checked-result",
                old: "some (stages.flatMap domains, result)",
                new: "some (stages.flatMap domains, result + 1)",
                witness: r#"example :
    readSite (V := Nat) [(([], .host 0), some ([], 3))] ([], .host 0) =
      some ([], 4) := rfl"#,
                theorem: "theorem lookupSite ",
                until: "theorem checkedSite ",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendErasure.lean",
        namespace: "Kio.Backend.Typed.Erasure",
        cases: &[
            Mutation {
                name: "return-right-through-erasure",
                old: ".left p => .fst (lower p)",
                new: ".left p => .snd (lower p)",
                witness: r#"example : lower (.left (.env :
    Expr (.pair (.param 0) (.param 1)) _)) = .snd .env := rfl
"#,
                theorem: "theorem correct",
                until: "abbrev Subst",
            },
            Mutation {
                name: "ignore-published-result",
                old: "decide (signature = .arrow g a)",
                new: "decide (signature = signature)",
                witness: r#"example : verify (.left (.env :
    Expr (.pair (.param 0) (.param 1)) _))
    (.arrow (.pair (.param 0) (.param 1)) (.param 1)) (.fst .env) = true := by decide
"#,
                theorem: "theorem published",
                until: "def first ",
            },
            Mutation {
                name: "reuse-argument-type",
                old: ".arrow x y => .arrow (subst s x) (subst s y)",
                new: ".arrow x _ => .arrow (subst s x) (subst s x)",
                witness: r#"example : subst Shape.param (.arrow (.param 0) (.param 1)) =
    .arrow (.param 0) (.param 0) := rfl
"#,
                theorem: "theorem layout",
                until: "private theorem pair_cast",
            },
            Mutation {
                name: "exchange-result-fields",
                old: "return (← read c a x, ← read c b y)",
                new: "return (← read c a y, ← read c b x)",
                witness: r#"example :
    let c : Codec (fun _ => Nat) Nat :=
      ⟨fun _ => .opaque, fun _ v => match v with | .opaque i => some i | _ => none, fun _ _ => rfl⟩
    read c (.pair (.param 0) (.param 1)) (.pair (.opaque 7) (.opaque 8)) = some ((8 : Nat), (7 : Nat)) := rfl
"#,
                theorem: "theorem decode",
                until: "theorem result",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendFamilies.lean",
        namespace: "Kio.Backend.Families",
        cases: &[
            Mutation {
                name: "partition-owner-instead-of-key",
                old: "part p.1",
                new: "part p.2",
                witness: "example : entries (· == 4) [(3,4)] = [(3,4)] := rfl",
                theorem: "theorem sameBusy ",
                until: "theorem samePick ",
            },
            Mutation {
                name: "partition-request-by-id",
                old: "fun r => part r.preferred",
                new: "fun r => part r.owner",
                witness: "example : requests (· == 4) [⟨3,4,[],[]⟩] = [] := rfl",
                theorem: "theorem pass ",
                until: "theorem grouped ",
            },
            Mutation {
                name: "forget-retirement-in-partition",
                old: "⟨e.keep, requests",
                new: "⟨fun _ => true, requests",
                witness: r#"example :
    replay (fun _ _ => true) [(4,3)]
      [restrict (· == 4) ⟨fun _ => false, []⟩] = some [(4,3)] := rfl"#,
                theorem: "theorem history ",
                until: "end Kio.Backend.Families",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendFiles.lean",
        namespace: "Kio.Backend.Files",
        cases: &[
            Mutation {
                name: "filename-unframed",
                old: "x.length :: (x ++ tail)",
                new: "x ++ tail",
                witness: "example : field [70] [69] = field [] [70, 69] := rfl",
                theorem: "theorem cut ",
                until: "inductive Tree ",
            },
            Mutation {
                name: "directory-unterminated",
                old: "| .endDir, tail => 69 :: tail",
                new: "| .endDir, tail => tail",
                witness: "example : wire (.dir [65] (.file [66] [] .endDir) .endDir) [] = wire (.dir [65] .endDir (.file [66] [] .endDir)) [] := rfl",
                theorem: "theorem splitTree ",
                until: "abbrev Writes ",
            },
            Mutation {
                name: "write-to-wrong-file",
                old: "entries.foldl (fun old file => if file.1 = key then",
                new: "entries.foldl (fun old file => if file.1 + 1 = key then",
                witness: "example : writeAll [(0,[1])] 1 = some [1] := rfl",
                theorem: "theorem written ",
                until: "theorem schedule ",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendHistory.lean",
        namespace: "Kio.Backend.History",
        cases: &[
            Mutation {
                name: "retain-renewed-owner",
                old: "!g.renewed.contains p.2",
                new: "true",
                witness: "example : survivors ⟨[⟨2,0,[],[]⟩], [2]⟩ [(1,2)] = [(1,2)] := rfl",
                theorem: "theorem retained ",
                until: "theorem request ",
            },
            Mutation {
                name: "retain-illegal-key",
                old: "!r.excluded.contains p.1",
                new: "true",
                witness: "example : survivors ⟨[⟨2,0,[],[1]⟩], []⟩ [(1,2)] = [(1,2)] := rfl",
                theorem: "theorem retained ",
                until: "theorem request ",
            },
            Mutation {
                name: "reserve-withdrawn-name",
                old: "allocate o (survivors g env) (incoming g env)",
                new: "allocate o env (incoming g env)",
                witness: r#"example :
    let a : Generation := ⟨[⟨1,0,[],[]⟩], []⟩
    let b : Generation := ⟨[⟨2,0,[],[]⟩], []⟩
    run (fun _ _ => true) [] [a,b] = none := rfl"#,
                theorem: "theorem inventory ",
                until: "theorem allocated ",
            },
            Mutation {
                name: "forget-name-exhaustion",
                old: "  allocate o (survivors g env) (incoming g env)",
                new: "  ((allocate o (survivors g env) (incoming g env)).1, ([] : List Request))",
                witness: r#"example :
    let g : Generation := ⟨[⟨2,0,[],[0]⟩], []⟩
    run (fun _ _ => true) [] [g] = some [] := rfl"#,
                theorem: "theorem inventory ",
                until: "theorem allocated ",
            },
            Mutation {
                name: "skip-replacement",
                old: r#"let saved := survivors g env
  g.active.filter"#,
                new: r#"let saved := env
  g.active.filter"#,
                witness: "example : incoming ⟨[⟨2,0,[],[1]⟩], []⟩ [(1,2)] = [] := rfl",
                theorem: "theorem request ",
                until: "private theorem owners ",
            },
            Mutation {
                name: "history-ignores-last-removal",
                old: "(k,n) ∈ env → ∀ g ∈ changes,",
                new: "(k,n) ∈ env → ∀ g ∈ changes.dropLast,",
                witness: r#"example :
    continuous [(1,2)] [⟨[⟨3,1,[],[]⟩], []⟩] 2 ∧
    run (fun _ _ => true) [(1,2)] [⟨[⟨3,1,[],[]⟩], []⟩] = some [(1,3)] ∧
    link [(1,3)] [] (.ref 1) = some (.global 3) := by
  exact ⟨by simp [continuous], rfl, rfl⟩"#,
                theorem: "theorem client ",
                until: "theorem available_name ",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendInstances.lean",
        namespace: "Kio.Backend.Instances",
        cases: &[
            Mutation {
                name: "reuse-old-instance-index",
                old: "(heap ++ [h], heap.length)",
                new: "(heap ++ [h], 0)",
                witness: r#"example : (allocate [⟨0, 5⟩] ⟨0, 6⟩).2 = 0 := rfl
"#,
                theorem: "theorem allocation",
                until: "structure Code",
            },
            Mutation {
                name: "reverse-relay-nesting",
                old: "load code heap f (bs ++ [code.layer h])",
                new: "load code heap f (code.layer h :: bs)",
                witness: r#"private def emit (n : Nat) : Action Unit Nat Unit :=
  fun _ s => ⟨[n], s, .ok ()⟩
private def demo : Code Nat Unit Nat Unit :=
  ⟨fun h => emit h.host, fun h => ⟨emit h.host, emit h.host⟩⟩
example : (load demo [⟨0, 1⟩, ⟨0, 2⟩] (.relay 1 (.capture 0))
    [demo.layer ⟨0, 3⟩]).map (fun act => (act () ()).trace) =
      some [2, 3, 1, 3, 2] := rfl
"#,
                theorem: "theorem execute",
                until: "theorem delivery",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendInteraction.lean",
        namespace: "Kio.Backend.Interaction",
        cases: &[
            Mutation {
                name: "ignore-surplus-replies",
                old: ".returned v, [] => some ([], some (quoteV v))",
                new: ".returned v, _ => some ([], some (quoteV v))",
                witness: r#"example :
    let call := Work.call (.loaded (.host 1 0)) (.loaded .unit)
    run 2 call [.unit, .host 2 0] = some ([(.var 1, .unit)], some .unit) := rfl"#,
                theorem: "theorem surplus ",
                until: "theorem withhold ",
            },
            Mutation {
                name: "erase-host-advances",
                old: r#".request i d x back, r :: rs => do
        let (tail, out) ← run n (back r) rs
        return ((ref i d, quoteV x)"#,
                new: r#".request i _ x back, r :: rs => do
        let (tail, out) ← run n (back r) rs
        return ((ref i 0, quoteV x)"#,
                witness: r#"example :
    run 2 (.call (.loaded (.host 1 2)) (.loaded .unit)) [.unit] =
      some ([(.var 1, .unit)], some .unit) := rfl"#,
                theorem: "theorem replay ",
                until: "private theorem response ",
            },
            Mutation {
                name: "substitute-unit-for-reply",
                old: r#"r :: rs => do
        let (tail, out) ← run n (back r) rs"#,
                new: r#"_ :: rs => do
        let (tail, out) ← run n (back .unit) rs"#,
                witness: r#"example :
    run 2 (.call (.loaded (.host 0 0)) (.loaded .unit)) [.host 1 0] =
      some ([(.var 0, .unit)], some .unit) := rfl"#,
                theorem: "theorem replay ",
                until: "private theorem response ",
            },
            Mutation {
                name: "reverse-host-observations",
                old: "return ((ref i d, quoteV x) :: tail, out)",
                new: "return (tail ++ [(ref i d, quoteV x)], out)",
                witness: r#"example :
    let touch := fun i => Work.call (.loaded (.host i 0)) (.loaded .unit)
    run 3 (.pair (touch 1) (touch 2)) [.unit, .unit] =
      some ([(.var 2, .unit), (.var 1, .unit)], some (.pair .unit .unit)) := rfl"#,
                theorem: "theorem replay ",
                until: "private theorem response ",
            },
            Mutation {
                name: "swallow-pending-call",
                old: ".request i d x _, [] => some ([(ref i d, quoteV x)], none)",
                new: ".request _ _ _ _, [] => some ([], some .unit)",
                witness: r#"example :
    run 1 (.call (.loaded (.host 0 0)) (.loaded .unit)) [] =
      some ([], some .unit) := rfl"#,
                theorem: "theorem replay ",
                until: "private theorem response ",
            },
            Mutation {
                name: "omit-client-relocation",
                old: "locate needs (available ys us)",
                new: "locate needs needs",
                witness: r#"example :
    let t := Ty.binary .arrow .unit .unit
    let w := client [(0,t), (1,t)] [] [(1,t)] (.app (.var 0) .unit)
    run 2 w [.unit] = some ([(.var 0, .unit)], some .unit) := rfl"#,
                theorem: "theorem linked ",
                until: "theorem preserve ",
            },
            Mutation {
                name: "discard-external-bindings",
                old: "(assemble ys us).foldl install ops",
                new: "(let _ := ops; (assemble ys us).foldl install Code.var)",
                witness: r#"example :
    let t := Ty.binary .arrow .unit .unit
    let u : UnitPlan :=
      ⟨[(10,t), (11,t)], [(12, ⟨t, .lam .unit (.app (.var 2) (.var 0))⟩)]⟩
    let ops := Normalization.Expr.cons (Code.var 5) Code.var
    let w := bind ops [(20,t), (10,t), (11,t)] [u] [(12,t)] (.app (.var 0) .unit)
    run 2 w [] = some ([(.var 2, .unit)], none) := rfl"#,
                theorem: "theorem preserve ",
                until: "theorem moreImports ",
            },
            Mutation {
                name: "select-host-by-slot",
                old: "| some p => ops p.1",
                new: "| some _ => ops i",
                witness: r#"example :
    let t := Ty.binary .arrow .unit .unit
    let slots : Layout := [(11,t), (10,t)]
    let work := bind (supply Code.var slots) slots [] [(10,t)] (.app (.var 0) .unit)
    run 1 work [] = some ([(.var 1, .unit)], none) := rfl"#,
                theorem: "theorem stable ",
                until: "theorem byName ",
            },
            Mutation {
                name: "offset-all-host-identities",
                old: "| some p => ops p.1",
                new: "| some p => ops (p.1 + 1)",
                witness: r#"example :
    let t := Ty.all .star (.binary .arrow .unit .unit)
    let use := Term.app (.tapp (.var 0) .unit) .unit
    let work := fun xs => bind (supply Code.var xs) xs [] [(10,t)] use
    let bad := some ([(.force (.var 11), Code.unit)], none)
    run 1 (work [(10,t), (11,t)]) [] = bad ∧ run 1 (work [(11,t), (10,t)]) [] = bad :=
  ⟨rfl, rfl⟩"#,
                theorem: "theorem importedCall ",
                until: "theorem interaction ",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendLexical.lean",
        namespace: "Kio.Backend.Lexical",
        cases: &[
            Mutation {
                name: "retain-protected-head",
                old: "a ∈ heads ∨ a ∈ s.map Prod.fst",
                new: "a ∈ heads.drop 1 ∨ a ∈ s.map Prod.fst",
                witness: "example : choose [1] [] 1 9 = 1 := rfl",
                theorem: "theorem push",
                until: "theorem bare",
            },
            Mutation {
                name: "outer-shadow-wins",
                old: "then b else rename x rest",
                new: "then (if b = a then b else rename x rest) else rename x rest",
                witness: "example : rename 1 [(1, 9), (1, 1)] = 1 := rfl",
                theorem: "theorem bare",
                until: "theorem inserted",
            },
            Mutation {
                name: "reuse-occupied-suffix",
                old: "!used.contains x",
                new: "used.contains x",
                witness: "example : firstFree [2] [2, 3] = some 2 := rfl",
                theorem: "theorem reserve",
                until: "inductive Lower",
            },
            Mutation {
                name: "initializer-in-inner-scope",
                old: "Lower names heads g s init init'",
                new: "Lower names heads g ((a, choose heads s a k) :: s) init init'",
                witness: r#"example :
  Lower [1] [] [] [(1, 1)] (some (.call (.lam (.bound 0)) (.bound 0)))
    (.call (.lam 9 (.ref 9)) (.ref 9)) :=
  .bind (a := 1) (k := 9) (by decide) (by decide) (by decide)
    (.use (x := 1) (by decide)) (.use (x := 1) (by decide))
example : link [] [1] (.call (.lam 9 (.ref 9)) (.ref 9)) = none := rfl
"#,
                theorem: "theorem program",
                until: "end Kio.Backend.Lexical",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendMachine.lean",
        namespace: "Kio.Backend.Machine",
        cases: &[
            Mutation {
                name: "discard-type-stage",
                old: "| .delay b => .step b",
                new: "| .delay _ => .value",
                witness: "example : tick (.force (.delay .unit)) = .value := rfl",
                theorem: "theorem redex",
                until: "theorem move",
            },
            Mutation {
                name: "wrong-host-argument",
                old: "then .ask f a id",
                new: "then .ask f .unit id",
                witness: r#"example : tick (.app (.var 0) (.var 1)) =
    .ask (.var 0) .unit id := rfl"#,
                theorem: "theorem request",
                until: "inductive Stop",
            },
            Mutation {
                name: "lose-suspended-callee",
                old: "fun v => wrap (k v)",
                new: "fun v => k v",
                witness: r#"example : tick (.app (.lam .unit) (.app (.var 1) .unit)) =
    .ask (.var 1) .unit id := rfl"#,
                theorem: "theorem request",
                until: "inductive Stop",
            },
            Mutation {
                name: "accept-unrelated-implementation",
                old: "decide (lower body = code)",
                new: "(decide (lower body = code) || true)",
                witness: "example : verify (fun _ => none) [] [] .unit .unit (.var 0) = true := rfl",
                theorem: "theorem checked",
                until: "theorem instantiate",
            },
            Mutation {
                name: "skip-signature-match",
                old: "decide (infer atoms ks ctx body = some decl)",
                new: "(decide (infer atoms ks ctx body = some decl) || (infer atoms ks ctx body).isSome)",
                witness: "example : verify (fun _ => none) [] [] .unit .bottom .unit = true := rfl",
                theorem: "theorem checked",
                until: "theorem instantiate",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendMachine.lean",
        namespace: "Kio.Backend.Machine.Staging",
        cases: &[
            Mutation {
                name: "skip-leading-advance",
                old: "| n+1, f => .force (advanceBy n f)",
                new: "| n+1, f => advanceBy n f",
                witness: "example : call 1 1 .unit .unit = .app (.delay (.lam .unit)) .unit := rfl",
                theorem: "theorem consume ",
                until: "theorem next ",
            },
            Mutation {
                name: "skip-leading-delay",
                old: "| n+1, body => .delay (closeOver n body)",
                new: "| n+1, body => closeOver n body",
                witness: "example : call 1 1 .unit .unit = .app (.force (.lam .unit)) .unit := rfl",
                theorem: "theorem consume ",
                until: "theorem next ",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendNames.lean",
        namespace: "Kio.Backend",
        cases: &[
            Mutation {
                name: "consult-only-first-owner",
                old: "env.any fun p =>",
                new: "(env.take 1).any fun p =>",
                witness: r#"example :
    let overlaps := fun (x y : Nat) => x % 2 == y % 2
    busy overlaps [(3, 1), (3, 2)] 3 4 = false := rfl
"#,
                theorem: "theorem project_reservation",
                until: "def record",
            },
            Mutation {
                name: "drop-surviving-assignments",
                old: "record overlaps ((key, owner) :: env) more",
                new: "record overlaps [(key, owner)] more",
                witness: r#"example :
    record (fun _ _ => true) [(3, 2)] [(4, 1)] = some [(4, 1)] := rfl
"#,
                theorem: "theorem shared_history",
                until: "end Kio.Backend",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendNominal.lean",
        namespace: "Kio.Backend.Typed.Nominal",
        cases: &[
            Mutation {
                name: "nominal-ignore-bridge",
                old: "bridge && exported d.outer",
                new: "bridge || exported d.outer",
                witness: r#"example : select false ⟨.all, .all, .all⟩ = some .both := rfl
"#,
                theorem: "theorem exactSurface",
                until: "abbrev Inventory",
            },
            Mutation {
                name: "nominal-scoped-export",
                old: "| .all => true",
                new: "| .all | .only _ => true",
                witness: r#"example : select true ⟨.all, .only [0], .hidden⟩ = some .make := rfl
"#,
                theorem: "theorem exactSurface",
                until: "abbrev Inventory",
            },
            Mutation {
                name: "nominal-expose-both",
                old: "| true, false => some .make",
                new: "| true, false => some .both",
                witness: r#"example : select true ⟨.all, .all, .hidden⟩ = some .both := rfl
"#,
                theorem: "theorem exactSurface",
                until: "abbrev Inventory",
            },
            Mutation {
                name: "nominal-wrong-method",
                old: "nativeOp (constructor s) 0",
                new: "nativeOp (constructor s) 1",
                witness: r#"example : provided (V := Nat) (some .make) =
      .pair (.host 1) .unit := rfl
"#,
                theorem: "theorem supports",
                until: "theorem client",
            },
            Mutation {
                name: "alias-bridge-owner",
                old: "site bridge decls r.1.1 r.1.2",
                new: "site bridge decls [] r.1.2",
                witness: r#"example :
    let w : Kio.Prime.AliasMembers.Table := fun k =>
      if k.2 = 0 then some (.alias ([1],1) []) else some (.nominal [])
    via (some (.imported [0] 0 ⟨.all,0,0,false⟩)) w [([0],0)]
      (fun p => p.isEmpty) (fun _ _ => some ⟨.all,.all,.all⟩) =
      some (([1],1),.both) := by
  dsimp only
  simp only [via, Kio.Prime.AliasMembers.through, Kio.Prime.AliasMembers.terminal,
    Kio.Prime.AliasMembers.populate, List.foldl_cons, List.foldl_nil]
  rw [Kio.Prime.AliasMembers.walk]
  simp [Kio.Prime.AliasMembers.walk, Kio.Prime.AliasMembers.save,
    Kio.Prime.AliasMembers.retain, Option.filter, site, select, exported]"#,
                theorem: "theorem terminalSurface",
                until: "theorem sameOwner",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendNumbers.lean",
        namespace: "Kio.Backend.Numbers",
        cases: &[
            Mutation {
                name: "unsigned-negative-zero",
                old: "minus && m != 0",
                new: "minus",
                witness: "example : fits false true 256 0 = false := rfl",
                theorem: "theorem integral ",
                until: "def digits ",
            },
            Mutation {
                name: "decimal-shift",
                old: "(p.1 * 10^t, p.2 - t)",
                new: "(p.1 * 10^t, p.2 + t)",
                witness: "example : extend (1, 0) 1 = (10, 1) := rfl",
                theorem: "theorem point ",
                until: "def clamp ",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendObservations.lean",
        namespace: "Kio.Backend.Observations",
        cases: &[
            Mutation {
                name: "omit-forwarded-alternative",
                old: "if u then [b.1, b.2]",
                new: "if u then [b.2]",
                witness: "example : walk (.sum (0,1) (2,3) .callable) = (true, [0,1,3]) := rfl",
                theorem: "theorem fields",
                until: "theorem detects",
            },
            Mutation {
                name: "forget-original-payload",
                old: "[a.1, a.2] ++ xs ++ if u",
                new: "[a.1] ++ xs ++ if u",
                witness: "example : walk (.sum (0,1) (2,3) .callable) = (true, [0,2,3]) := rfl",
                theorem: "theorem fields",
                until: "theorem detects",
            },
            Mutation {
                name: "lose-nested-replacement",
                old: "(u || v, [a.1",
                new: "(u, [a.1",
                witness: r#"example : (walk (.visible 5 6
    (.product (0,1) (2,3) .leaf .callable))).2 = [5,0,1,2,3] := rfl"#,
                theorem: "theorem fields",
                until: "theorem detects",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendOpening.lean",
        namespace: "Kio.Backend.Opening",
        cases: &[
            Mutation {
                name: "omit-opening-stage",
                old: "stages n (.force f)",
                new: "stages n f",
                witness: "example : stages 2 (.var 1) = .var 1 := rfl",
                theorem: "theorem applied",
                until: "theorem fused",
            },
            Mutation {
                name: "advance-opening-payload",
                old: "Code.app (stages n h) x",
                new: "Code.app h (stages n x)",
                witness: "example : direct 1 (.var 1) .unit = .app (.var 1) (.force .unit) := rfl",
                theorem: "theorem fused",
                until: "theorem replayOpening",
            },
            Mutation {
                name: "discard-opening-argument",
                old: "Code.app (stages n h) x",
                new: "Code.app (stages n h) (if n == 0 then x else .unit)",
                witness: "example : direct 1 (.var 1) (.var 2) = .app (.force (.var 1)) .unit := rfl",
                theorem: "theorem fused",
                until: "theorem replayOpening",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendPackage.lean",
        namespace: "Kio.Backend.Package",
        cases: &[
            Mutation {
                name: "confuse-key-with-owner",
                old: "(table p.2).map",
                new: "(table p.1).map",
                witness: "example : render some id [(3,8)] = [(3,3)] := rfl",
                theorem: "theorem retrieve ",
                until: "theorem pair ",
            },
            Mutation {
                name: "exchange-public-domain-and-result",
                old: "Shape.arrow d.input d.output",
                new: "Shape.arrow d.output d.input",
                witness: r#"example :
    declare ⟨_,_,first⟩ = .arrow (.param 0) (.pair (.param 0) (.param 1)) := rfl"#,
                theorem: "theorem checked ",
                until: "theorem retained ",
            },
            Mutation {
                name: "return-wrong-export-slot",
                old: "(d : Export) := lower d.body",
                new: "(_d : Export) := Code.snd .env",
                witness: "example : compileBody ⟨_,_,first⟩ = .snd .env := rfl",
                theorem: "theorem checked ",
                until: "theorem retained ",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendPackets.lean",
        namespace: "Kio.Backend.Typed.Packets",
        cases: &[
            Mutation {
                name: "packet-delay-left",
                old: "(flatten b y).map (x :: ·)",
                new: "(flatten b y).map (fun xs => xs ++ [x])",
                witness: r#"example : flatten (.pair .unit (.param 0)) (.pair .unit (.opaque 7)) =
      some [.opaque 7, .unit] := rfl
"#,
                theorem: "theorem represented",
                until: "def adapt",
            },
            Mutation {
                name: "packet-reverse-parameters",
                old: "(adapt (n+1) rest).map (x :: ·)",
                new: "(adapt (n+1) rest).map (fun xs => xs ++ [x])",
                witness: r#"example : adapt 2 [.opaque 1, .opaque 2] = some [.opaque 2, .opaque 1] := rfl
"#,
                theorem: "theorem repack",
                until: "theorem noSlots",
            },
            Mutation {
                name: "packet-discard-trailing",
                old: "1, inputs => some [packet inputs]",
                new: "1, inputs => some [packet (inputs.take 1)]",
                witness: r#"example : adapt 1 [.opaque 0, .opaque 1] = some [.opaque 0] := rfl
"#,
                theorem: "theorem repack",
                until: "theorem noSlots",
            },
            Mutation {
                name: "packet-lost-first-binder",
                old: "(binders (n + 1) xs).map (x :: ·)",
                new: "(binders (n + 1) xs).map (fun ys => ys ++ [x])",
                witness: r#"example : binders 2 (.pair (.opaque 1) (.opaque 2)) =
      some [.opaque 2, .opaque 1] := rfl
"#,
                theorem: "theorem recover",
                until: "theorem staging",
            },
            Mutation {
                name: "projection-truncate-tail",
                old: "| 0, 1 => p",
                new: "| 0, 1 => .fst p",
                witness: r#"example : selector .env 1 2 = .fst (.snd .env) := rfl
"#,
                theorem: "theorem projection",
                until: "end Kio.Backend.Typed.Packets",
            },
            Mutation {
                name: "projection-wrong-path",
                old: "selector (.snd p) i",
                new: "selector (.fst p) i",
                witness: r#"example : selector .env 1 2 = .fst .env := rfl
"#,
                theorem: "theorem projection",
                until: "end Kio.Backend.Typed.Packets",
            },
            Mutation {
                name: "projection-wrong-type",
                old: "| .pair a _, 0, _ + 2 => some a",
                new: "| .pair _ b, 0, _ + 2 => some b",
                witness: r#"example : slot (.pair .unit (.param 0)) 0 2 = some (.param 0) := rfl
"#,
                theorem: "theorem projection",
                until: "end Kio.Backend.Typed.Packets",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendPlans.lean",
        namespace: "Kio.Backend.Plans",
        cases: &[
            Mutation {
                name: "reuse-on-hash-alone",
                old: "(plans[i]?.map identity) = some (identity p)",
                new: "(plans[i]?.map identity).isSome",
                witness: r#"example :
    intern id [2] [0] (3 : Nat) = ([2], 0) := rfl"#,
                theorem: "theorem fetch ",
                until: "theorem stable ",
            },
            Mutation {
                name: "drop-node-from-factory-key",
                old: "4294967296 + node",
                new: "4294967296 + (node % 128)",
                witness: "example : key 1 0 = key 1 128 := rfl",
                theorem: "theorem unique ",
                until: "abbrev Entry ",
            },
            Mutation {
                name: "register-at-wrong-plan",
                old: "k = key e.1 e.2.1",
                new: "k = key (e.1 + 1) e.2.1",
                witness: r#"example :
    register (fun _ => none) (0, 3, true) (key 0 3) = none := rfl"#,
                theorem: "theorem retrieve ",
                until: "theorem divided ",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendPrefix.lean",
        namespace: "Kio.Backend.Prefix",
        cases: &[
            Mutation {
                name: "observe-final-payload",
                old: "| 0, i, x => (i, x, [])",
                new: "| 0, i, x => (i, x, [x])",
                witness: r#"example (c : Encoding V) (v : V) :
    inspect c 0 3 v = (3, v, [v]) := rfl
"#,
                theorem: "theorem reads",
                until: "theorem selected",
            },
            Mutation {
                name: "skip-later-factory",
                old: "(g.start x) g.ready (compiled",
                new: "(.ready last) g.ready (compiled",
                witness: r#"private inductive Packet where
  | atom | l (x : Packet) | r (x : Packet)
private def codec : Encoding Packet :=
  ⟨.l, .r, fun v => match v with
    | .l x => .inl x
    | .r x => .inr x
    | .atom => .inl .atom, fun _ => rfl, fun _ => rfl⟩
private def finish : Arm Unit Nat Packet Unit := fun _ => ret ()
private def stage : Group Unit Nat Packet Unit :=
  ⟨fun _ => .compute (fun s => ⟨[7], s, .ok finish⟩), []⟩
example : (compiled codec (ret ()) finish [stage] (.l .atom) ()).trace = [] ∧
    (calls codec finish [stage] (.l .atom) ()).trace = [7] := ⟨rfl, rfl⟩
"#,
                theorem: "theorem factories",
                until: "theorem complete",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendReceivers.lean",
        namespace: "Kio.Backend.Receivers",
        cases: &[
            Mutation {
                name: "disjoint-unrestricted",
                old: "a.nominal.isNone || b.nominal.isNone ||",
                new: "a.nominal.isNone && b.nominal.isNone ||",
                witness: "example : compete ⟨⟨2, false⟩, none⟩ ⟨⟨2, false⟩, some 4⟩ = false := rfl",
                theorem: "theorem shared",
                until: "theorem stable",
            },
            Mutation {
                name: "disjoint-siblings",
                old: "!a.left && decide",
                new: "a.left && decide",
                witness: "example : ancestor ⟨0, true⟩ ⟨1, false⟩ = true := rfl",
                theorem: "theorem outside",
                until: "theorem free",
            },
            Mutation {
                name: "getter-overshoot",
                old: "hops (p.rights - 1)",
                new: "hops p.rights",
                witness: r#"example : rendered (.product .other .other) (locate 1 2) = none := by
  simp [rendered, locate, rights, along, show hops 1 = [1] from by rw [hops]; decide +kernel]"#,
                theorem: "theorem getter",
                until: "def row",
            },
            Mutation {
                name: "split-last-product",
                old: "decide (i + 1 < arity)",
                new: "decide (i < arity)",
                witness: "example : locate 1 2 = ⟨1, true⟩ := rfl",
                theorem: "theorem slot",
                until: "theorem projected",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendReferences.lean",
        namespace: "Kio.Backend.References",
        cases: &[
            Mutation {
                name: "reference-binder-captures-global",
                old: "key ∉ env.map Prod.fst → Emit",
                new: "True → Emit",
                witness: r#"example : Emit [(0, 17)] [] (.lam (.global 17)) (.lam 0 (.ref 0)) ∧
    link [(0, 17)] [] (.lam 0 (.ref 0)) = some (.lam (.bound 0)) :=
    ⟨.lam (by simp) trivial (.global (by simp)), rfl⟩
"#,
                theorem: "theorem resolves_used",
                until: "theorem resolves (",
            },
            Mutation {
                name: "reference-stops-one-level-early",
                old: "=> .bound (i + 1)",
                new: "=> .bound i",
                witness: r#"example : lookup [] 19 [23, 19] = some (.bound 0) := rfl
"#,
                theorem: "theorem inner",
                until: "def Scoped",
            },
            Mutation {
                name: "reference-wrong-owner",
                old: "(key, owner) ∈ env → Emit",
                new: "(key, owner + 1) ∈ env → Emit",
                witness: r#"example : Emit [(0, 17)] [] (.global 16) (.ref 0) ∧
    link [(0, 17)] [] (.ref 0) = some (.global 17) :=
    ⟨.global (by decide), rfl⟩
"#,
                theorem: "theorem resolves_used",
                until: "theorem resolves (",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendSignatures.lean",
        namespace: "Kio.Backend.Signatures",
        cases: &[
            Mutation {
                name: "publish-the-parameter-as-the-result",
                old: ": Signature := (d.parameters, d.result)",
                new: ": Signature := (d.parameters, .param 0)",
                witness: r#"example :
    (declare (P := Unit) ⟨[.param 1], .param 1, .read 0⟩).2 = .param 0 := rfl"#,
                theorem: "theorem published ",
                until: "inductive Action ",
            },
            Mutation {
                name: "publish-the-argument-instead-of-the-call",
                old: "(tag : P → Q) (d : Export P) : Code Q := emit tag d.value",
                new: "(_tag : P → Q) (_d : Export P) : Code Q := .load 0",
                witness: r#"example :
    compileBody (P := Unit) id ⟨[], .unit, .apply () .nil⟩ = .load 0 := rfl"#,
                theorem: "theorem published ",
                until: "inductive Action ",
            },
            Mutation {
                name: "reverse-generic-callback-slots",
                old: "invoke (.read 0) (.read 1)⟩",
                new: "invoke (.read 1) (.read 0)⟩",
                witness: "example : via.value = invoke (.read 1) (.read 0) := rfl",
                theorem: "theorem applyVia ",
                until: "theorem applyTwice ",
            },
            Mutation {
                name: "retain-result-before-specialization",
                old: "subst σ sig.2)",
                new: "sig.2)",
                witness: r#"example :
    (specialize (fun _ => .unit) ([], .param 0)).2 = .param 0 := rfl"#,
                theorem: "theorem published ",
                until: "inductive Action ",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendSpelling.lean",
        namespace: "Kio.Backend.Spelling",
        cases: &[
            Mutation {
                name: "escape-in-ordinary-alphabet",
                old: "then tag :: exact full",
                new: "then (tag + 32) :: exact full",
                witness: "example : keyed 75 id [97] [97] true = keyed 75 id [107,97] [107,97] false := rfl",
                theorem: "private theorem origin ",
                until: "theorem member ",
            },
            Mutation {
                name: "drop-readable-module-boundaries",
                old: "keyed 75 exact ([95].intercalate ys)",
                new: "keyed 75 exact (ys.flatten)",
                witness: r#"example : moduleKey id [[97,98],[99]] [[97,98],[99]] =
    moduleKey id [[97],[98,99]] [[97],[98,99]] := rfl"#,
                theorem: "theorem modules ",
                until: "end Kio.Backend.Spelling",
            },
            Mutation {
                name: "drop-word-boundary",
                old: "(y - 32) :: ·",
                new: "y :: ·",
                witness: r#"example : render false [97, 95, 98] = some [97, 98] := rfl
"#,
                theorem: "theorem undoRest",
                until: "theorem undoBody",
            },
            Mutation {
                name: "drop-initial-underscore",
                old: "| 95 :: xs => (body typeName xs).map (95 :: ·)",
                new: "| 95 :: xs => body typeName xs",
                witness: r#"example : render false [95, 97] = some [97] := rfl
"#,
                theorem: "theorem inverse",
                until: "theorem injective",
            },
            Mutation {
                name: "drop-final-underscore",
                old: "then some (95 :: xs)",
                new: "then some xs",
                witness: r#"example : render false [97, 95] = some [97] := rfl
"#,
                theorem: "theorem undoRest",
                until: "theorem undoBody",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendStages.lean",
        namespace: "Kio.Backend.Stages",
        cases: &[
            Mutation {
                name: "drop-nullary-invocation",
                old: "args.map Op.read ++ .invoke :: code later",
                new: "if args.isEmpty then code later else args.map Op.read ++ .invoke :: code later",
                witness: r#"example : (target (σ := Nat) (E := Nat) (fun v _ s => ⟨[9], s, .ok v⟩)
    (ret 0) [[]] 0).trace = [] := rfl
"#,
                theorem: "theorem ordered",
                until: "theorem append",
            },
            Mutation {
                name: "invoke-with-reversed-arguments",
                old: "apply v acc.reverse",
                new: "apply v acc",
                witness: r#"example : (target (σ := Nat) (E := Nat) (fun v args s => ⟨args, s, .ok v⟩)
    (ret 0) [[ret 1, ret 2]] 0).trace = [2, 1] := rfl
"#,
                theorem: "theorem reads",
                until: "theorem ordered",
            },
            Mutation {
                name: "read-next-group-early",
                old: "args.map Op.read ++ .invoke :: code later",
                new: "args.map Op.read ++ code later ++ [.invoke]",
                witness: r#"example : (target (σ := Nat) (E := Nat) (fun v _ s => ⟨[9], s, .ok v⟩)
    (ret 0) [[], [fun s => ⟨[1], s, .ok 2⟩]] 0).trace = [1, 9, 9] := rfl
"#,
                theorem: "theorem ordered",
                until: "theorem append",
            },
        ],
    },
    Module {
        file: "KioSurface/BackendTyped.lean",
        namespace: "Kio.Backend.Typed",
        cases: &[Mutation {
            name: "swap-parameter-slots",
            old: "| _, _, .env, slots => slots",
            new: r#"| .pair (.param _) (.param _), _, .env, slots => (slots.2, slots.1)
  | _, _, .env, slots => slots"#,
            witness: r#"example :
    let ctx := Shape.pair (.param 0) (.param 1)
    target Nat (.left (.env : Expr ctx ctx)) ((1 : Nat), (2 : Nat)) = (2 : Nat) := rfl
"#,
            theorem: "theorem agreement",
            until: "end Kio.Backend.Typed",
        }],
    },
    Module {
        file: "KioSurface/BackendWrappers.lean",
        namespace: "Kio.Backend",
        cases: &[
            Mutation {
                name: "outer-result-first",
                old: "descend body bs (b.exit :: pending) x",
                new: "descend body bs (pending ++ [b.exit]) x",
                witness: r#"example :
    let log (n : Nat) : Boundary Unit Nat Unit :=
      ⟨ret, fun v s => ⟨[n], s, .ok v⟩⟩
    (descend ret [log 1, log 2] [] () ()).trace = [1, 2] := rfl
"#,
                theorem: "theorem boundary_order",
                until: "theorem forwarded_call",
            },
            Mutation {
                name: "forget-later-visit",
                old: "frame ++ collectReads owner rest",
                new: "frame",
                witness: r#"example :
    let layers := [(1, []), (2, []), (1, [(0, 1)])]
    agrees (fun _ => 0) [collectReads 1 layers] = true := rfl
"#,
                theorem: "theorem grouped_reads",
                until: "end Kio.Backend",
            },
            Mutation {
                name: "include-another-instance",
                old: "if owner = key then frame ++",
                new: "if owner ≤ key then frame ++",
                witness: r#"example :
    agrees (fun _ => 0) [collectReads 1 [(2, [(0, 1)])]] = false := rfl
"#,
                theorem: "theorem grouped_reads",
                until: "end Kio.Backend",
            },
        ],
    },
];
