use super::{Module, Mutation};

pub(super) const MODULES: &[Module] = &[
    Module {
        file: "KioSurface/Admission.lean",
        namespace: "Kio.Admission",
        cases: &[
            Mutation {
                name: "skip-input-claims",
                old: "p.inputs.all (fun node => (p.claim node).isNone)",
                new: "true",
                witness: r#"example : checked ⟨[1], fun _ => false, fun _ => some 0, [1], fun _ => []⟩ = true := rfl
"#,
                theorem: "theorem protects_inputs",
                until: "theorem separate",
            },
            Mutation {
                name: "skip-ancestor-claims",
                old: "(p.ancestors root).all",
                new: "([ ] : List Nat).all",
                witness: r#"example : checked ⟨[1, 2], fun _ => false, fun n => some (n-1),
  [], fun n => if n = 2 then [1] else []⟩ = true := rfl
"#,
                theorem: "theorem claim_at",
                until: "theorem protects_inputs",
            },
            Mutation {
                name: "restore-foreign-directory",
                old: "if inspect owner now then [.prepare, .copy] else fresh owner now",
                new: "[.prepare, .copy]",
                witness: r#"example : restore 0 .foreign .foreign .hit = [.prepare, .copy] := rfl
"#,
                theorem: "theorem first_write",
                until: "theorem current_owner",
            },
            Mutation {
                name: "reuse-first-inspection",
                old: "++ fresh owner retry",
                new: "++ fresh owner (if inspect owner now then now else retry)",
                witness: r#"example : restore 5 (.marked 5) (.marked 6) .copyFailed =
  [.prepare, .copy, .prepare, .emit] := rfl
"#,
                theorem: "theorem retry_check",
                until: "end Kio.Admission",
            },
        ],
    },
    Module {
        file: "KioSurface/AliasArguments.lean",
        namespace: "Kio.AliasArguments",
        cases: &[
            Mutation {
                name: "reverse-argument-tree",
                old: "collect out (a :: b :: rest)",
                new: "collect out (b :: a :: rest)",
                witness: "example : collect [] [.concat (.leaf [1]) (.leaf [2])] = [2, 1] := by simp [collect]",
                theorem: "theorem collect_exact",
                until: "def finish",
            },
            Mutation {
                name: "lose-right-sibling",
                old: "split a n out (b :: siblings)",
                new: "split a n out siblings",
                witness: r#"example : items (split (.concat (.leaf [1, 2]) (.leaf [3])) 1 [] []).2 =
    [2] := by simp [split, count, finish, items]"#,
                theorem: "theorem split_exact",
                until: "def formal",
            },
        ],
    },
    Module {
        file: "KioSurface/AliasExpansion.lean",
        namespace: "Kio.AliasExpansion",
        cases: &[
            Mutation {
                name: "alias-use-caller",
                old: "next (.close d.body (xs.take d.params.length))",
                new: "next (.close d.body env)",
                witness: r#"example :
    observe [⟨[.base], .base, .formal 0⟩] 5
      (.close (.alias 0) [.close .neutral []]) [.close .rigid []] = some .neutral := rfl
"#,
                theorem: "theorem sound",
                until: "theorem eventually",
            },
            Mutation {
                name: "alias-lose-suffix",
                old: "next (.close d.body (xs.take d.params.length)) (xs.drop d.params.length)",
                new: "next (.close d.body (xs.take d.params.length)) []",
                witness: r#"example :
    observe [⟨[], .arrow .base .base, .rigid⟩] 4
      (.close (.alias 0) []) [.close .rigid []] = some (.branch []) := rfl
"#,
                theorem: "theorem sound",
                until: "theorem eventually",
            },
            Mutation {
                name: "alias-reverse-application",
                old: "next (.close f env) (.close x env :: xs)",
                new: "next (.close f env) (xs ++ [.close x env])",
                witness: r#"example :
    observe [] 5 (.close (.app .rigid .neutral) []) [.close .rigid []] =
      some (.branch [.branch [], .neutral]) := rfl
"#,
                theorem: "theorem sound",
                until: "theorem eventually",
            },
            Mutation {
                name: "alias-partial-at-saturation",
                old: "if xs.length < d.params.length then",
                new: "if xs.length ≤ d.params.length then",
                witness: r#"example :
    observe [⟨[], .base, .neutral⟩] 4 (.close (.alias 0) []) [] = some (.branch []) := rfl
"#,
                theorem: "theorem sound",
                until: "theorem eventually",
            },
        ],
    },
    Module {
        file: "KioSurface/AliasRelocation.lean",
        namespace: "Kio.AliasExpansion.Relocation",
        cases: &[
            Mutation {
                name: "alias-old-position",
                old: ".alias i => .alias (slot i)",
                new: ".alias i => .alias i",
                witness: r#"example :
    observe [⟨[],.base,.neutral⟩, ⟨[],.base,.rigid⟩] 4
      (.close (term Nat.succ (.alias 0)) []) [] = some .neutral := rfl
"#,
                theorem: "theorem expansion",
                until: "theorem agreement",
            },
            Mutation {
                name: "alias-move-formal",
                old: ".formal i => .formal i",
                new: ".formal i => .formal (slot i)",
                witness: r#"example :
    observe [] 4 (.close (term Nat.succ (.formal 0))
      [.close .rigid [], .close .neutral []]) [] = some .neutral := rfl
"#,
                theorem: "theorem expansion",
                until: "theorem agreement",
            },
            Mutation {
                name: "alias-stale-environment",
                old: "(env.map (saved slot))",
                new: "env",
                witness: r#"example :
    observe [⟨[],.base,.neutral⟩, ⟨[],.base,.rigid⟩] 5
      (saved Nat.succ (.close (.formal 0) [.close (.alias 0) []])) [] =
      some .neutral := rfl
"#,
                theorem: "theorem expansion",
                until: "theorem agreement",
            },
        ],
    },
    Module {
        file: "KioSurface/Annotation.lean",
        namespace: "Kio.Surface.Annotation",
        cases: &[Mutation {
            name: "reverse-source-hole-priority",
            old: "map (fun b => (h, b))) written",
            new: "map (fun b => (h, b))) written.reverse",
            witness: "example : diagnose [10, 20] (.binary (.binder 40 (.slot 20)) (.binder 30 (.slot 10))) = some (20, 40) := rfl",
            theorem: "theorem diagnose_iff",
            until: "theorem admitted_iff",
        }],
    },
    Module {
        file: "KioSurface/Blocks.lean",
        namespace: "Kio.Surface.Blocks",
        cases: &[
            Mutation {
                name: "product-order",
                old: "| x :: y :: rest => .tuple x y rest",
                new: "| x :: y :: rest => .tuple y x rest",
                witness: "example : unpack (pack [1,2]) = [2,1] := rfl",
                theorem: "theorem lossless ",
                until: "theorem independent ",
            },
            Mutation {
                name: "block-application-order",
                old: "earlier.foldl",
                new: "earlier.reverse.foldl",
                witness: r#"example : project (P := Nat) false [.expr 1,.expr 2,.expr 3] =
    some (.discard 2 (.discard 1 (.finish 3))) := rfl"#,
                theorem: "theorem trailing ",
                until: "structure Ops ",
            },
            Mutation {
                name: "step-as-let",
                old: "| .action p x false => .sourceLet p x body",
                new: "| .action p x false => .localBind p x body",
                witness: r#"example : project true [.action 0 1 false,.expr 2] =
    some (.localBind 0 1 (.finish 2)) := rfl"#,
                theorem: "theorem order ",
                until: "theorem correct ",
            },
        ],
    },
    Module {
        file: "KioSurface/Discharge.lean",
        namespace: "Kio.Equiv.Discharge",
        cases: &[
            Mutation {
                name: "equiv-blame-first-arm",
                old: ".error (.arm i e)",
                new: ".error (.arm (i * 0) e)",
                witness: "example : evaluate 0 [.ok 1, .error 3] = .error (.arm 0 3) := rfl",
                theorem: "theorem armAt ",
                until: "theorem fault_first ",
            },
            Mutation {
                name: "equiv-blame-comparison-on-arm",
                old: r#".error (.comparison e)
    | .ok gs"#,
                new: r#".error (.arm 0 e)
    | .ok gs"#,
                witness: "example : run (fun _ _ => .error 3) [.ok 1, .ok 2] = .error (.arm 0 3) := rfl",
                theorem: "theorem comparison ",
                until: "theorem success ",
            },
        ],
    },
    Module {
        file: "KioSurface/Editor.lean",
        namespace: "Kio.Editor",
        cases: &[
            Mutation {
                name: "edit-every-spelling",
                old: "if s.resolve names = some key then fresh else s.text",
                new: "if s.resolve names = some key then fresh else fresh",
                witness: "example : spelling (fun _ => \"x\") 1 \"y\" ⟨0, [0], \"x\"⟩ = \"y\" := rfl",
                theorem: "theorem preserves_iff",
                until: "theorem all_bindings",
            },
            Mutation {
                name: "rename-unrelated-type-parameter",
                old: "| some k => if k ∈ keys then fresh else s.text",
                new: "| some k => if k ∈ keys then fresh else fresh",
                witness: "example : groupWord (fun _ => \"A\") [1, 2] \"B\" ⟨0, [3], \"A\"⟩ = \"B\" := rfl",
                theorem: "theorem group_bindings",
                until: "/- Scalar boundaries",
            },
        ],
    },
    Module {
        file: "KioSurface/Editor.lean",
        namespace: "Kio.Editor.Completion",
        cases: &[
            Mutation {
                name: "discard-unresolved-candidate",
                old: "| hole, _ | _, hole => true",
                new: "| hole, _ | _, hole => false",
                witness: "example : matchesType hole (atom 1) = false := rfl",
                theorem: "theorem common",
                until: "/-- After explicit specialization",
            },
            Mutation {
                name: "skip-ordinary-argument",
                old: "matchesType packet domain && accepts rest packets goal",
                new: "matchesType packet packet && matchesType domain domain && accepts rest packets goal",
                witness: "example : accepts (join 1 (atom 1) (atom 2)) [atom 2] (atom 2) = true := rfl",
                theorem: "theorem stages",
                until: "def ordinaryMenu",
            },
        ],
    },
    Module {
        file: "KioSurface/Editor.lean",
        namespace: "Kio.Editor.Ranges",
        cases: &[Mutation {
            name: "cut-one-unit-per-scalar",
            old: "cut (n - width a) rest",
            new: "cut (n - 1) rest",
            witness: "example : cut (fun _ : Nat => 2) 2 [1] = none := rfl",
            theorem: "theorem split_at",
            until: "def change",
        }],
    },
    Module {
        file: "KioSurface/Editor.lean",
        namespace: "Kio.Editor.Rewrite",
        cases: &[Mutation {
            name: "put-last-receiver-first",
            old: "if step.first then inner :: others else others ++ [inner]",
            new: "if step.first then inner :: others else inner :: others",
            witness: r#"example : lowered (fun _ args => args.headD 0) 2
    (⟨0, [1], [], false⟩ : Frame Nat Nat) = 2 := rfl"#,
            theorem: "theorem endpoint",
            until: "theorem chain",
        }],
    },
    Module {
        file: "KioSurface/EditorShared.lean",
        namespace: "Kio.Editor.Completion.Shared",
        cases: &[
            Mutation {
                name: "ignore-partial-before-complete",
                old: "xs.all (matchesType t)",
                new: "(xs.filter complete).all (matchesType t)",
                witness: r#"example : solve [join 0 hole (atom 1), atom 1] = true := rfl
"#,
                theorem: "theorem solve_iff",
                until: "theorem order",
            },
            Mutation {
                name: "merge-different-scheme-variables",
                old: "if i = j then [actual] else []",
                new: "if i = j then [actual] else [actual]",
                witness: r#"example : collect 1 (.bind 2) (atom 0) = [atom 0] := rfl
"#,
                theorem: "theorem project",
                until: "def Eligible",
            },
            Mutation {
                name: "lose-second-scheme-constraint",
                old: "collect i a x ++ collect i b y",
                new: "collect i a x ++ (collect i b y).drop 1",
                witness: r#"example : collect 0 (.node 1 (.bind 0) (.bind 0))
    (join 1 (atom 1) (atom 2)) = [atom 1] := rfl
"#,
                theorem: "theorem project",
                until: "def Eligible",
            },
        ],
    },
    Module {
        file: "KioSurface/Enrichment.lean",
        namespace: "Kio.Enrichment",
        cases: &[
            Mutation {
                name: "range-admits-child",
                old: "row < owner ++ [0]",
                new: "row < owner ++ [98]",
                witness: r#"example : selected [97] [97, 47, 97] = true := rfl
"#,
                theorem: "theorem interval",
                until: "abbrev Table",
            },
            Mutation {
                name: "drop-purity",
                old: "(all.purity.lookup path, all.fields.filter",
                new: "(none, all.fields.filter",
                witness: r#"example :
  (scope [97] (⟨[([97], 1)], [], []⟩ : Facts Nat Nat Nat)).1 = none := rfl
"#,
                theorem: "theorem complete",
                until: "theorem reuse",
            },
            Mutation {
                name: "drop-qualified-members",
                old: "all.members.filter fun r => selected path r.1.1",
                new: "all.members.filter fun r => selected path r.1.1 && r.1.2.length == 1",
                witness: r#"example :
  (scope [97] (⟨[], [], [(([97], [[112], [65]]), 1)]⟩ : Facts Nat Nat Nat)).2.2 = [] := rfl
"#,
                theorem: "theorem complete",
                until: "theorem reuse",
            },
        ],
    },
    Module {
        file: "KioSurface/Equations.lean",
        namespace: "Kio.Surface.Equations",
        cases: &[
            Mutation {
                name: "ignore-link",
                old: "if previous i = previous a then previous b else previous i",
                new: "if previous i = previous a then previous i else previous b",
                witness: "example : representative [(0,1)] 0 ≠ representative [(0,1)] 1 := by decide",
                theorem: "theorem representative_links",
                until: "theorem representative_factors",
            },
            Mutation {
                name: "invent-child-view",
                old: "(header i).map knownView",
                new: "some (knownView ((header i).getD .unit))",
                witness: "example : (view (fun _ => none) (.slot 0)).isSome = true := rfl",
                theorem: "theorem view_agrees",
                until: "def consistent",
            },
        ],
    },
    Module {
        file: "KioSurface/Equiv.lean",
        namespace: "Kio.Equiv",
        cases: &[
            Mutation {
                name: "equiv-drop-later-member",
                old: "ok true => .ok ({g with rest := g.rest ++ [a]} :: gs)",
                new: "ok true => .ok (g :: gs)",
                witness: r#"example : place (E := Unit) (same (fun x : Nat => x)) ⟨1, 7⟩
    [⟨⟨0, 7⟩, []⟩] = .ok [⟨⟨0, 7⟩, []⟩] := rfl
"#,
                theorem: "theorem insert",
                until: "def ordered",
            },
            Mutation {
                name: "equiv-lose-comparison-fault",
                old: r#"| .error e => .error e
    | .ok next"#,
                new: r#"| .error _ => .ok gs
    | .ok next"#,
                witness: r#"example : group (fun _ _ : Nat => Except.error 2)
    [⟨1, 3⟩] [⟨⟨0, 1⟩, []⟩] = .ok [⟨⟨0, 1⟩, []⟩] := rfl
"#,
                theorem: "theorem first_error",
                until: "variable [DecidableEq K]",
            },
            Mutation {
                name: "equiv-skip-nonfinal-argument",
                old: "some (x, .args (y :: ys))",
                new: "some (y, .args (x :: ys))",
                witness: r#"example : step (.args [.atom 0, .atom 1]) =
    some (.atom 1, .args [.atom 0]) := rfl
"#,
                theorem: "theorem read",
                until: "inductive Walk",
            },
        ],
    },
    Module {
        file: "KioSurface/EquivReplay.lean",
        namespace: "Kio.Equiv.Replay",
        cases: &[
            Mutation {
                name: "equiv-only-first-reference",
                old: "sites.filterMap",
                new: "(sites.take 1).filterMap",
                witness: r#"example : scan (fun _ _ => none) [(1,.localItem 1)] []
    (fun _ => some 1) [(fun _ => none, .bare 0), (fun _ => none, .bare 1)] = [] := rfl"#,
                theorem: "theorem found ",
                until: "theorem retain ",
            },
            Mutation {
                name: "equiv-lose-transitive-callee",
                old: "j ∈ refs i (s i) ∨ j ∈ rest",
                new: "j ∈ rest",
                witness: r#"example : Walk (fun _ => ()) (fun _ _ => [1]) [] [0] [0] :=
  .visit (by simp) (fun _ => Iff.rfl) .stop"#,
                theorem: "theorem finish ",
                until: "def record ",
            },
            Mutation {
                name: "equiv-swap-recorded-body",
                old: "then some (s i) else none",
                new: "then some (s 0) else none",
                witness: "example : record id [1] 1 = some 0 := rfl",
                theorem: "theorem replay ",
                until: "end Kio.Equiv.Replay",
            },
        ],
    },
    Module {
        file: "KioSurface/Extraction.lean",
        namespace: "Kio.Fold.Extraction",
        cases: &[
            Mutation {
                name: "pending-product-tail",
                old: "known .product r",
                new: "known .sum r",
                witness: r#"example : collect .product (.product 0 1 (.product 2 3 .unknown)) [] =
      some ⟨[1, 3, 0], none⟩ := rfl
"#,
                theorem: "theorem order",
                until: "theorem emptyStart",
            },
            Mutation {
                name: "reverse-fold-arguments",
                old: "acc ++ args, none",
                new: "acc ++ args.reverse, none",
                witness: r#"example : collect .arguments (.path 0 [1, 2]) [] =
      some ⟨[2, 1], none⟩ := rfl
"#,
                theorem: "theorem order",
                until: "theorem emptyStart",
            },
            Mutation {
                name: "replace-binder",
                old: "walk .binders r (acc ++ [x])",
                new: "walk .binders r (acc ++ [x+1])",
                witness: r#"example : collect .binders (.binder 0 1 (.atom 2)) [] =
      some ⟨[2], some 2⟩ := rfl
"#,
                theorem: "theorem order",
                until: "theorem emptyStart",
            },
            Mutation {
                name: "drop-fold-remainder",
                old: "v, acc => ⟨acc, some (identity v)",
                new: "_, acc => ⟨acc, none",
                witness: r#"example : collect .binders (.atom 0) [] =
      some ⟨[], none⟩ := rfl
"#,
                theorem: "theorem order",
                until: "theorem emptyStart",
            },
        ],
    },
    Module {
        file: "KioSurface/Fold.lean",
        namespace: "Kio.Fold",
        cases: &[
            Mutation {
                name: "count-zero-extra-step",
                old: "| .values [] | .count 0 => none",
                new: r#"| .values [] => none
  | .count 0 => some (none, .count 0)"#,
                witness: r#"example : (next (.count 0 : Items Nat)).isSome = true := rfl
"#,
                theorem: "theorem cursor",
                until: "structure Reply",
            },
            Mutation {
                name: "fold-overwrite-first",
                old: "(seen.or reply.first)",
                new: "(reply.first.or seen)",
                witness: r#"example :
    (resume (fun (s : Nat) (_ : Option Nat) => some ⟨s, some .recursive⟩)
      (some .initial) 2 (.count 1)).map Reply.first = some (some .recursive) := by decide +kernel
"#,
                theorem: "theorem agrees",
                until: "theorem order",
            },
            Mutation {
                name: "fold-omit-current",
                old: "calls := (acc, arg) :: later.calls",
                new: "calls := later.calls",
                witness: r#"example :
    (resume (fun (s : Nat) (_ : Option Nat) => ret s)
      none 2 (.count 1)).map (fun r => r.calls.length) = some 0 := by decide +kernel
"#,
                theorem: "theorem order",
                until: "theorem total",
            },
        ],
    },
    Module {
        file: "KioSurface/Formation.lean",
        namespace: "Kio.Backend.Formation",
        cases: &[
            Mutation {
                name: "wrong-slot",
                old: "env[i]? = some t",
                new: "env[i+1]? = some t",
                witness: r#"private def native : Layout Shape := ⟨id, .arrow, .choice, fun _ _ => rfl, fun _ _ => rfl⟩
private def empty : NativeOps Nat Shape := fun _ _ _ => False
example : ¬ accepts native empty [.unit] (.load 0) .unit := by
  simp [accepts]"#,
                theorem: r#"mutual
  theorem formed"#,
                until: "def arity",
            },
            Mutation {
                name: "drop-operand",
                old: "| .done, ts => ts = []",
                new: "| .done, _ => True",
                witness: r#"private def native : Layout Shape := ⟨id, .arrow, .choice, fun _ _ => rfl, fun _ _ => rfl⟩
private def empty : NativeOps Nat Shape := fun _ _ _ => False
example : supplies native empty [] .done [.unit] := by
  simp [supplies]"#,
                theorem: "theorem complete",
                until: "open Delivery Files",
            },
            Mutation {
                name: "extra-operand",
                old: "| .store _ _, [] => False",
                new: "| .store _ _, [] => True",
                witness: r#"private def native : Layout Shape := ⟨id, .arrow, .choice, fun _ _ => rfl, fun _ _ => rfl⟩
private def empty : NativeOps Nat Shape := fun _ _ _ => False
example : supplies native empty [.unit] (.store (.load 0) .done) [] := by
  simp [supplies]"#,
                theorem: "theorem complete",
                until: "open Delivery Files",
            },
            Mutation {
                name: "index-by-key",
                old: "if owner = i then some key",
                new: "if owner = key then some i",
                witness: "example : keyAt 2 [(2,5),(7,2)] = some 5 := rfl",
                theorem: "theorem inverse",
                until: "def Exact",
            },
            Mutation {
                name: "missing-issued-owner",
                old: "↔ site i = true ∧ i ∈ g.active.map Request.owner",
                new: "→ site i = true ∧ i ∈ g.active.map Request.owner",
                witness: r#"example : Exact ⟨[⟨4,9,[],[]⟩],[]⟩ (fun _ => true)
    (P := Nat) (fun _ => none) := by simp [Exact]"#,
                theorem: "theorem assign",
                until: "theorem linked",
            },
            Mutation {
                name: "other-body",
                old: "readKey key (ps.flatMap Page.code)",
                new: "readKey (key+1) (ps.flatMap Page.code)",
                witness: r#"private def native : Layout Shape := ⟨id, .arrow, .choice, fun _ _ => rfl, fun _ _ => rfl⟩
private def empty : NativeOps Nat Shape := fun _ _ _ => False
private def one : Page (Nat ⊕ Nat) :=
  ⟨[(0, ([.unit], .unit))], [(0, .load 0)]⟩
example : ¬ hosted native empty [one] (.inr 0) [.unit] .unit := by
  simp [hosted, one, readKey]"#,
                theorem: "theorem linked",
                until: "end Kio.Backend.Formation",
            },
        ],
    },
    Module {
        file: "KioSurface/GoalCommits.lean",
        namespace: "Kio.Surface.Ordinary.Selecting.GoalCommits",
        cases: &[
            Mutation {
                name: "write-sibling-goal",
                old: "if i = e.1 then some",
                new: "if i = e.1 + 1 then some",
                witness: r#"private def zero : Store :=
  ⟨fun _ => none, id, by intro x y h; simp [children] at h⟩
example : write zero (0, .unit) 1 = some .unit := rfl"#,
                theorem: "theorem edge",
                until: "theorem usable",
            },
            Mutation {
                name: "compute-using-other-goal",
                old: "rebuild (expand s.table s.rank) v",
                new: "rebuild (fun i => expand s.table s.rank (i+1)) v",
                witness: r#"private def zero : Store :=
  ⟨fun _ => none, id, by intro x y h; simp [children] at h⟩
example : rhs zero (.goal 0) = .goal 1 := rfl"#,
                theorem: "theorem current",
                until: "theorem solution",
            },
            Mutation {
                name: "substitute-an-unknown-early",
                old: "knownForall (rhs s v)",
                new: "knownForall (rebuild (fun _ => .unit) (rhs s v))",
                witness: r#"private def zero : Store :=
  ⟨fun _ => none, id, by intro x y h; simp [children] at h⟩
example : observe zero (.all .star (.goal 1)) = some (.all .star .unit) := rfl
"#,
                theorem: "theorem witness",
                until: "theorem kept",
            },
            Mutation {
                name: "publish-failed-goal",
                old: r#"GoalUnion.rollback
    ((changes i)"#,
                new: r#"GoalUnion.Entry.now
    ((changes i)"#,
                witness: r#"private def zero : Store :=
  ⟨fun _ => none, id, by intro x y h; simp [children] at h⟩
example : undo zero (fun _ => [.bottom]) 2 = some .bottom := rfl"#,
                theorem: "theorem restored",
                until: "theorem retry",
            },
        ],
    },
    Module {
        file: "KioSurface/GoalOccurs.lean",
        namespace: "Kio.Surface.GoalOccurs",
        cases: &[
            Mutation {
                name: "goal-direct-only",
                old: "(g x).any (search g needle n (x :: path))",
                new: "(g x).any (search g needle n (x :: path)) && false",
                witness: "example : search (fun _ => [0]) 0 1 [] 1 = false := rfl",
                theorem: "theorem path ",
                until: "def assign ",
            },
            Mutation {
                name: "goal-wrong-slot",
                old: "if x = needle then refs else g x",
                new: "if x = needle+1 then refs else g x",
                witness: "example : assign (fun i => if i = 1 then [0] else []) 0 [] 1 = [] := rfl",
                theorem: "theorem necessary ",
                until: "theorem sufficient ",
            },
        ],
    },
    Module {
        file: "KioSurface/GoalUnion.lean",
        namespace: "Kio.Surface.GoalUnion",
        cases: &[
            Mutation {
                name: "goal-younger-owner",
                old: "link s (min (s.root a) (s.root b)) (max (s.root a) (s.root b))",
                new: "link s (max (s.root a) (s.root b)) (min (s.root a) (s.root b))",
                witness: "example : (join (start fun _ => false) 1 0).root 0 = 1 := rfl",
                theorem: "theorem valid ",
                until: "variable {T",
            },
            Mutation {
                name: "goal-weaken",
                old: "then s.mono x || s.mono y",
                new: "then s.mono x && s.mono y",
                witness: "example : (join (start fun i => i == 1) 1 0).mono 0 = false := rfl",
                theorem: "theorem combine ",
                until: "theorem equation ",
            },
            Mutation {
                name: "goal-late-snapshot",
                old: "e.undo.or (some e.now)",
                new: "some e.now",
                witness: "example : rollback ([1, 2].foldl write ⟨none, none⟩) = some 1 := rfl",
                theorem: "theorem restore ",
                until: "theorem transaction ",
            },
        ],
    },
    Module {
        file: "KioSurface/GoalWork.lean",
        namespace: "Kio.Surface.Ordinary.Selecting.GoalWork",
        cases: &[
            Mutation {
                name: "cross-equality-arguments",
                old: "(x,a) :: (y,b) :: rest",
                new: "(x,b) :: (y,a) :: rest",
                witness: r#"example : parts .unit .bottom .unit .bottom [] =
  [(.unit,.bottom),(.bottom,.unit)] := rfl"#,
                theorem: "theorem exactSolutions",
                until: "theorem sameAnswer",
            },
            Mutation {
                name: "reflexive-flip",
                old: "then e.swap else e",
                new: "then (e.1,e.1) else e",
                witness: "example : orient (fun _ => true) (.unit,.bottom) = (.unit,.unit) := rfl",
                theorem: "theorem reorder",
                until: "theorem independent",
            },
            Mutation {
                name: "treat-unsolved-as-unit",
                old: "| .goal _ | .infer _ => none",
                new: "| .goal _ => some .unit | .infer _ => none",
                witness: "example : rigid (.goal 1) = some .unit := rfl",
                theorem: "theorem fixed",
                until: "inductive Conflict",
            },
            Mutation {
                name: "reflexive-occurrence",
                old: "v ≠ .goal i → Conflict",
                new: "v = .goal i → Conflict",
                witness: "example : Conflict (.goal 2,.goal 2) := .cycle (by simp [refs]) rfl",
                theorem: "theorem rejected",
                until: "theorem exclusive",
            },
        ],
    },
    Module {
        file: "KioSurface/Implementation.lean",
        namespace: "Kio.Surface.Implementation",
        cases: &[
            Mutation {
                name: "ignore-discarded-observation",
                old: "chain (analyze env rhs) fun v => analyze (v :: env) body",
                new: "(analyze env rhs).bind fun entry => analyze (entry.1 :: env) body",
                witness: "example : analyze [.primitive .typeView, .proof, .type (.candidate .target)] (.letE (.app (.var 0) (.pair (.var 1) (.var 2))) .unit) = some (.unit, false) := rfl",
                theorem: "theorem evaluates_iff",
                until: "theorem discarded_observation",
            },
            Mutation {
                name: "return-parent-from-fill",
                old: "yieldVal (.context (base ++ [c]))",
                new: "yieldVal (.context (base ++ List.replicate 0 c))",
                witness: "example : applyPrimitive (.primitive .fillResult) (.pair .proof (.pair (.context []) (.type (.candidate .target)))) = some (.context [], false) := rfl",
                theorem: "theorem select_context",
                until: "end Kio.Surface.Implementation",
            },
        ],
    },
    Module {
        file: "KioSurface/LocalEvaluation.lean",
        namespace: "Kio.Backend.Purity",
        cases: &[
            Mutation {
                name: "capture-type-slot",
                old: ".tlam _ b => .fn (translate (Nat.succ ∘ pos) b)",
                new: ".tlam _ b => .fn (translate pos b)",
                witness: r#"example : analyze true (fun _ => false)
    (translate id (.tlam .star (.var 0))) = true := rfl"#,
                theorem: "theorem strong",
                until: "inductive Ready",
            },
            Mutation {
                name: "ignore-specialization",
                old: ".tapp f _ => .call (translate pos f) .literal",
                new: ".tapp f _ => .pair (translate pos f) .literal",
                witness: r#"example : analyze false (fun _ => false)
    (translate id (.tapp (.tlam .star (.app (.var 0) .unit)) .unit)) = true := rfl"#,
                theorem: "theorem ready",
                until: "theorem Ready.substitute",
            },
            Mutation {
                name: "trust-provider-label",
                old: "(!flag || admitted scope (refs (translate id d.body)))",
                new: "true",
                witness: r#"example : certify [⟨.binary .arrow .unit .unit,
    .lam .unit (.app (.var 1) (.var 0))⟩] [true] (fun _ => false) =
      some (push true (fun _ => false)) := rfl"#,
                theorem: "private theorem definitions",
                until: "theorem delivered",
            },
            Mutation {
                name: "trust-import-position",
                old: "(locate needs ports)",
                new: "(locate needs (needs ++ ports))",
                witness: r#"private def fn := Ty.binary .arrow .unit .unit
example : inspect (push false (push true (fun _ => false)))
    [(1, fn), (2, fn)] [(2, fn), (1, fn)] (.app (.var 1) .unit) = true := rfl"#,
                theorem: "theorem delivered",
                until: "end Kio.Backend.Purity",
            },
        ],
    },
    Module {
        file: "KioSurface/Loop.lean",
        namespace: "Kio.Surface.Loop",
        cases: &[
            Mutation {
                name: "loop-lose-resume",
                old: "fun v => .yield (.inl (.later fun _ => (p.resume f v, k)))",
                new: "fun v => let _ := p.resume f v; k v",
                witness: r#"private def p : Program Nat Nat Nat Nat :=
  ⟨fun q => (q, .give q), fun f v => f+v⟩
example : finish (turn p (lower p (.member 1 [2]))).2 = .inr 1 := rfl
"#,
                theorem: "theorem one",
                until: "def observe",
            },
            Mutation {
                name: "loop-grow-stack",
                old: "| .give v => .enter fun _ => k v",
                new: "| .give v => .enter fun _ => .enter fun _ => k v",
                witness: r#"private def p : Program Nat Nat Nat Nat :=
  ⟨fun q => (q, .give q), fun f v => f+v⟩
example : let s := lower p (.resume 2 1 [])
          kind s + depth (turn p s).2 = 3 := rfl
"#,
                theorem: "theorem one",
                until: "def observe",
            },
            Mutation {
                name: "loop-hold-driver",
                old: "max used peak",
                new: "used + peak",
                witness: r#"private def p : Program Nat Nat Nat Nat :=
  ⟨fun q => (q, .give q), fun f v => f+v⟩
example : (drive p 2 (lower p (.member 1 [2]))).2.2 = 3 := rfl
"#,
                theorem: "theorem prefixSafe",
                until: "inductive Activity",
            },
            Mutation {
                name: "loop-miss-wait",
                old: "| .wait a => peak p (base + 1) a",
                new: "| .wait a => peak p base a",
                witness: r#"private def p : Program Nat Nat Nat Nat :=
  ⟨fun q => (q, .give q), fun f v => f+v⟩
example : peak p 0 (.wait (.run 0 (.member 0 []))) = 0 := rfl
"#,
                theorem: "theorem nesting",
                until: "end Kio.Surface.Loop",
            },
        ],
    },
    Module {
        file: "KioSurface/Schedule.lean",
        namespace: "Kio.Surface.Schedule",
        cases: &[
            Mutation {
                name: "discard-failing-level",
                old: "min limit (failedLevel + 1)",
                new: "min limit failedLevel",
                witness: "example : stop 3 1 = 1 := rfl\n",
                theorem: "theorem keep",
                until: "variable {M : Type}",
            },
            Mutation {
                name: "admit-level-after-failure",
                old: "min limit (failedLevel + 1)",
                new: "min limit (failedLevel + 2)",
                witness: "example : stop 3 1 = 3 := rfl\n",
                theorem: "theorem keep",
                until: "variable {M : Type}",
            },
        ],
    },
    Module {
        file: "KioSurface/MacroReuse.lean",
        namespace: "Kio.Surface.Reuse",
        cases: &[
            Mutation {
                name: "lose-macro-slot-number",
                old: "| .slot i t => .slot i t.toPresented",
                new: "| .slot _ t => .slot 0 t.toPresented",
                witness: r#"example (t : Reflected) : field (.slot 0 t) = field (.slot 1 t) := rfl
"#,
                theorem: "private theorem split",
                until: "theorem guarded",
            },
            Mutation {
                name: "lose-captured-macro-term",
                old: "t n => some (.capture t.bindings n)",
                new: "t _ => some (.capture t.bindings 0)",
                witness: r#"example (t : Reflected) :
    guard (.capture t 1) = guard (.capture t 2) := rfl
"#,
                theorem: "private theorem split",
                until: "theorem guarded",
            },
            Mutation {
                name: "replay-consumes-earlier-sibling",
                old: "s.take n ++ [.node tag (s.drop n)]",
                new: "[.node tag s]",
                witness: r#"example (c : Caller) :
    Run c [.finish 2 1] [.argument 7] [.node 2 [.argument 7]] :=
  .finish .done
"#,
                theorem: r#"mutual
  theorem prepare"#,
                until: "theorem unique",
            },
            Mutation {
                name: "reuse-wrong-macro-import",
                old: "x.imports = y.imports",
                new: "x.imports.length = y.imports.length",
                witness: r#"example : agrees ⟨0, [(0, 1)], [], []⟩ ⟨0, [(0, 2)], [], []⟩ :=
  ⟨rfl, rfl, rfl, rfl, rfl⟩
"#,
                theorem: "theorem reuse",
                until: "theorem caller_replay",
            },
        ],
    },
    Module {
        file: "KioSurface/Macros.lean",
        namespace: "Kio.Surface",
        cases: &[
            Mutation {
                name: "invent-callback-result",
                old: "(complete atoms ks (.unit :: ctx) none body).map Prod.snd",
                new: "((complete atoms ks (.unit :: ctx) none body).map Prod.snd).orElse fun _ => some .unit",
                witness: "example : (Body.lambda (.explicit (.var 0))).independentResult (fun _ => none) [] [] = some .unit := rfl",
                theorem: "theorem Body.independentResult_iff",
                until: "inductive Failure",
            },
            Mutation {
                name: "eager-fill",
                old: "let x ← execute header next",
                new: "let x ← execute (match c with | .target => header | .fixed t => some t) next",
                witness: "example : (execute none (.relate (.fixed .unit) (.inspect (.give .unit) (.give .unit)))).isSome = true := rfl",
                theorem: "theorem execute_characterization",
                until: "theorem read_after_relations",
            },
            Mutation {
                name: "dropped-fill",
                old: "let some expect := adopt (anchors header x.fills)",
                new: "let some expect := adopt header.toList",
                witness: "example : (match prepareMacro none (.relate (.fixed .bottom) (.give .unit)) with | .ok (_, none) => true | _ => false) = true := rfl",
                theorem: "theorem prepareMacro_iff",
                until: "def elaborate",
            },
            Mutation {
                name: "manufacture-first-header",
                old: "let a ← execute header first",
                new: "let a ← execute (some (header.getD .unit)) first",
                witness: "example : sequenceSharedActions none strictReader (resultSupplier .unit) = some (some .unit) := rfl",
                theorem: "private theorem strict_first_without_evidence",
                until: "private theorem returned_evidence_before_read",
            },
        ],
    },
    Module {
        file: "KioSurface/MatchFusion.lean",
        namespace: "Kio.Backend.Fusion",
        cases: &[Mutation {
            name: "miss-inner-binder",
            old: "(outer j).body.free (inner i).param",
            new: "(outer j).body.free ((inner i).param + 1)",
            witness: r#"private def inside : Arms Unit Nat Nat (fun _ : Unit => Nat)
    (Sigma (fun _ : Unit => Nat)) :=
  fun _ => ⟨0, id, leaf [] fun _ => ret ⟨(), 0⟩⟩
private def outside : Arms Unit Nat Nat (fun _ : Unit => Nat) Nat :=
  fun _ => ⟨1, id, leaf [0] fun xs => ret xs.head!⟩
example : safe inside outside ∧
    (choose (distribute inside outside) (fun _ => 7) ⟨(), 8⟩ ()).answer = .ok 8 ∧
    (choose outside (fun _ => 7) ⟨(), 0⟩ ()).answer = .ok 7 :=
  ⟨by intro i j; simp [inside, outside, leaf], rfl, rfl⟩
"#,
            theorem: "theorem no_capture",
            until: "theorem preserves",
        }],
    },
    Module {
        file: "KioSurface/NominalKey.lean",
        namespace: "Kio.Backend.NominalKey",
        cases: &[
            Mutation {
                name: "omit-name-width",
                old: "header tag word.length ++ word",
                new: "header tag 0 ++ word",
                witness: "example : piece 67 [97] ++ [98] = piece 67 [97,98] ++ [] := rfl",
                theorem: "theorem component",
                until: "theorem exactName",
            },
            Mutation {
                name: "omit-first-module",
                old: "modules.flatMap (piece 67)",
                new: "modules.tail.flatMap (piece 67)",
                witness: "example : encode [[97]] [84] = encode [[98]] [84] := rfl",
                theorem: "theorem exactName",
                until: "private theorem recovered",
            },
        ],
    },
    Module {
        file: "KioSurface/Operation.lean",
        namespace: "Kio.Operation",
        cases: &[
            Mutation {
                name: "keep-newest-fault",
                old: "s.first.or (some f)",
                new: "(some f).or s.first",
                witness: r#"example : (advance ⟨1, some .initial⟩ (.fault .recursive)).1.first =
    some .recursive := rfl"#,
                theorem: "theorem exact",
                until: "def run",
            },
            Mutation {
                name: "retain-fault-after-exit",
                old: "⟨0, none⟩, s.first",
                new: "⟨0, s.first⟩, s.first",
                witness: r#"example : (advance ⟨1, some .initial⟩ .leave).1.first =
    some .initial := rfl"#,
                theorem: "theorem exact",
                until: "def run",
            },
            Mutation {
                name: "publish-to-other-thread",
                old: "if j = i then",
                new: "if j ≠ i then",
                witness: r#"example : (dispatch (fun _ => ⟨1, none⟩) 5 (.fault .initial) 6).first =
    some .initial := rfl"#,
                theorem: "theorem isolation",
                until: "theorem finish_root",
            },
            Mutation {
                name: "undercount-successor",
                old: "| .succ :: rest => count rest + 1",
                new: "| .succ :: rest => count rest",
                witness: "example : count [.succ] = 0 := rfl",
                theorem: "theorem sufficient",
                until: "theorem tight",
            },
        ],
    },
    Module {
        file: "KioSurface/Optimization.lean",
        namespace: "Kio.Backend.Optimization",
        cases: &[
            Mutation {
                name: "forget-trailing-effect",
                old: "chosen.pure || after.all Operand.pure",
                new: "chosen.pure || after.length == 1",
                witness: r#"private def tick (i : Nat) : Operand Unit Nat Nat :=
  ⟨fun s => ⟨[i], s, .ok i⟩, false, by simp⟩
example : canPick (tick 1) [tick 2] = true ∧
    (skip [tick 2] (tick 1).run ()).trace = [2, 1] ∧
    (project [] (tick 1) [tick 2] ()).trace = [1, 2] := ⟨rfl, rfl, rfl⟩
"#,
                theorem: "theorem pick",
                until: "theorem width",
            },
            Mutation {
                name: "lose-leading-effect",
                old: "items.filter fun x => !x.pure",
                new: "items.filter fun x => x.pure",
                witness: r#"example :
    let tick : Operand Unit Nat Nat := ⟨fun s => ⟨[1], s, .ok 1⟩, false, by simp⟩
    (skip [tick] (ret 3) ()).trace = [] := rfl
"#,
                theorem: "theorem drop",
                until: "theorem quiet",
            },
        ],
    },
    Module {
        file: "KioSurface/Nested.lean",
        namespace: "Kio.Surface.Ordinary.Nested",
        cases: &[Mutation {
            name: "link-open-result",
            old: "def link : Option Ty → Bool\n  | some (.all ..) => true",
            new: "def link : Option Ty → Bool\n  | none => true\n  | some (.all ..) => true",
            witness: "example : link none = true := rfl",
            theorem: "private theorem visits",
            until: "theorem fromSelection",
        }],
    },
    Module {
        file: "KioSurface/Ordinary.lean",
        namespace: "Kio.Surface.Ordinary",
        cases: &[
            Mutation {
                name: "treat-free-result-slot-as-fixed",
                old: "| none, .slot _ => false",
                new: "| none, .slot _ => true",
                witness: r#"example : resultHasNoReturnedForall (.slot 0) none = true := rfl

example : hasNonForallHead ((Shape.slot 0).value
    (fun _ => .all .star (.binary .arrow (.bound 0) (.bound 0)))) = false := rfl
"#,
                theorem: "theorem resultHasNoReturnedForall_iff",
                until: "theorem resolvedResultHasNoReturnedForall_iff",
            },
            Mutation {
                name: "guess-universal-argument",
                old: "supplied == some t && admissibleSchemes t",
                new: "(supplied.isNone || supplied == some t) && admissibleSchemes t",
                witness: "example : supportedArgument none (.all .star (.binary .arrow (.bound 0) (.bound 0))) = true := rfl",
                theorem: "theorem supportedArgument_iff",
                until: "def argumentShape",
            },
            Mutation {
                name: "let-inherits-tail",
                old: "let (rhs,t) ← elaborate atoms ks ctx written init",
                new: "let (rhs,t) ← elaborate atoms ks ctx (written.orElse (fun _ => expected)) init",
                witness: "example : (elaborate (fun _ => none) [] [] (some (.binary .arrow .unit .unit)) (.letE none (.body (.lambda (.explicit (.var 0)))) (.body (.explicit (.var 0))))).isOk = true := rfl",
                theorem: "theorem elab_sound",
                until: "theorem elab_complete",
            },
            Mutation {
                name: "missing-specialization",
                old: ".ok (.app (.tapp f t) q, result)",
                new: ".ok (.app f q, result)",
                witness: "example : (match elaborate (fun _ => none) [] [.all .star (.binary .arrow (.bound 0) (.bound 0))] none (.call (.var 0) none (.body (.explicit .unit))) with | .ok (.app (.var 0) .unit, .unit) => true | _ => false) = true := rfl",
                theorem: "theorem elab_sound",
                until: "theorem elab_complete",
            },
            Mutation {
                name: "ignore-callback-equations",
                old: "elaborate atoms ks (.unit :: ctx) goal body",
                new: "elaborate atoms ks (.unit :: ctx) (goal.bind (fun _ => header)) body",
                witness: "example : (match elaborate (fun _ => none) [] [] none (.callback (.marked callbackScheme (.relate (.fixed (.binary .arrow .unit .unit)) (.give .invoke))) none (.body (.lambda (.explicit (.var 0))))) with | .error .typing => true | _ => false) = true := rfl",
                theorem: "theorem elab_sound",
                until: "theorem elab_complete",
            },
            Mutation {
                name: "capture-type-lambda-argument",
                old: "elaborate atoms (k :: ks) (ctx.map (liftAt 0)) target body",
                new: "elaborate atoms (k :: ks) ctx target body",
                witness: "example : (match elaborate (fun _ => none) [.star] [.bound 0] none (.typeLambda .star none (.body (.explicit (.var 0)))) with | .ok (_, .all .star (.bound 0)) => true | _ => false) = true := rfl",
                theorem: "theorem elab_sound",
                until: "theorem elab_complete",
            },
        ],
    },
    Module {
        file: "KioSurface/PackageCalls.lean",
        namespace: "Kio.Backend.PackageCalls",
        cases: &[
            Mutation {
                name: "reverse-type-substitution",
                old: "subst outer (inner i)",
                new: "subst inner (outer i)",
                witness: "example : compose (fun _ => .unit) (fun _ => .pair .unit .unit) 1 = .unit := rfl",
                theorem: "theorem twice",
                until: "def bindArgs",
            },
            Mutation {
                name: "transpose-forwarded-values",
                old: "xs.foldr push",
                new: "xs.reverse.foldr push",
                witness: "example : bindArgs 0 [7, 11] 0 = 11 := rfl",
                theorem: "theorem bindings",
                until: "theorem forward",
            },
            Mutation {
                name: "adjacent-function",
                old: "readKey k (ps.flatMap Page.code)",
                new: "readKey (k+1) (ps.flatMap Page.code)",
                witness: r#"private def machine : Output Nat Nat Nat Nat :=
  ⟨fun _ _ => 0, fun x => (true, x), fun _ _ => stop⟩
private def page : Page (Nat ⊕ Nat) := ⟨[], [(5, .load 0), (6, .load 1)]⟩
example :
    ((native machine 0 [page] 1).op (.inr 5) [8, 4] 0).answer = .ok 4 := rfl"#,
                theorem: "theorem entered",
                until: "theorem rules",
            },
            Mutation {
                name: "suppress-both-calls",
                old: "match lookup key with",
                new: "match (lookup key).filter (fun _ => false) with",
                witness: r#"private def machine : Output Nat Nat Nat Nat :=
  ⟨fun _ _ => 0, fun x => (true, x), fun _ _ => stop⟩
private def page : Page (Nat ⊕ Nat) := ⟨[], [(5, .load 0), (6, .load 1)]⟩
example :
    ((native machine 0 [page] 1).op (.inr 5) [8, 4] 0).answer = .error none := rfl"#,
                theorem: "theorem entered",
                until: "theorem rules",
            },
        ],
    },
    Module {
        file: "KioSurface/ProjectionExamples.lean",
        namespace: "ProjectionExamples",
        cases: &[
            Mutation {
                name: "projection-reuse-first-value",
                old: "| n + 2, i + 1, e => readSlot (n + 1) i (.snd e)",
                new: "| n + 2, i + 1, e => readSlot (n + 1) i (.fst e)",
                witness: "example : readSlot 2 1 .env = some (.fst .env) := rfl",
                theorem: "private theorem observe ",
                until: "private theorem item ",
            },
            Mutation {
                name: "projection-accept-only-types",
                old: "some body => verify term (.arrow (domain args) (.param ret)) body",
                new: "some _ => verify term (.arrow (domain args) (.param ret)) (lower term)",
                witness: "example : entry [0,0] 0 1 [0,0] 0 1 = true := by decide",
                theorem: "theorem selected ",
                until: "theorem invoked ",
            },
        ],
    },
    Module {
        file: "KioSurface/Propagation.lean",
        namespace: "Kio.Backend.Propagation",
        cases: &[
            Mutation {
                name: "invent-at-leaf",
                old: "row.2.any (consult view start now)",
                new: "row.2.all (consult view start now)",
                witness: r#"private def empty : Facts := ⟨fun _ => false⟩
example : sweep .live [(0, [])] empty 0 = true := rfl"#,
                theorem: "private theorem soundVisit",
                until: "private theorem soundRows",
            },
            Mutation {
                name: "lose-caller",
                old: "i == row.1 || now i",
                new: "i == row.1 + 1 || now i",
                witness: r#"private def second : Facts := ⟨fun i => i == 1⟩
example : sweep .snapshot [(0,[1])] second 0 = false := rfl"#,
                theorem: "private theorem soundVisit",
                until: "def stable",
            },
            Mutation {
                name: "premature-stability",
                old: "a r.1 == b r.1",
                new: "a r.1 == b (r.1 + 2)",
                witness: r#"private def second : Facts := ⟨fun i => i == 1⟩
example : stable [(0,[1])] second (sweep .snapshot [(0,[1])] second) = true := rfl"#,
                theorem: "theorem fixed",
                until: "def missing",
            },
        ],
    },
    Module {
        file: "KioSurface/Purity.lean",
        namespace: "Kio.Backend.Purity",
        cases: &[
            Mutation {
                name: "forget-closure-capture",
                old: "!strong || analyze true (push true scope) b",
                new: "!strong || analyze true (fun _ => true) b",
                witness: "example : analyze true (fun _ => false) (.fn (.ref 1)) = true := rfl",
                theorem: "theorem free",
                until: "inductive Value",
            },
            Mutation {
                name: "trust-let-host",
                old: "scope x && analyze strong (push strong scope) b",
                new: "scope x && analyze strong (push true scope) b",
                witness: r#"example : analyze false (fun _ => false) (.bind (.ref 0) (.call (.ref 0) .literal)) = true := rfl
example : run 5 (fun _ => .host) (.bind (.ref 0) (.call (.ref 0) .literal)) = .request := rfl"#,
                theorem: "theorem quiet",
                until: "inductive Evaluates",
            },
            Mutation {
                name: "trust-callback-argument",
                old: "analyze true scope f && analyze true scope x",
                new: "analyze true scope f && analyze strong scope x",
                witness: r#"example : analyze false (fun _ => false) (.call (.fn (.call (.ref 0) .literal)) (.ref 0)) = true := rfl
example : run 5 (fun _ => .host) (.call (.fn (.call (.ref 0) .literal)) (.ref 0)) = .request := rfl"#,
                theorem: "theorem quiet",
                until: "inductive Evaluates",
            },
            Mutation {
                name: "trust-callee",
                old: "analyze true scope f && analyze true scope x",
                new: "analyze strong scope f && analyze true scope x",
                witness: r#"example : analyze false (fun _ => false) (.call (.ref 0) .literal) = true := rfl
example : run 5 (fun _ => .host) (.call (.ref 0) .literal) = .request := rfl"#,
                theorem: "theorem quiet",
                until: "inductive Evaluates",
            },
        ],
    },
    Module {
        file: "KioSurface/Recovery.lean",
        namespace: "Kio.Backend.Recovery",
        cases: &[
            Mutation {
                name: "ignore-outer-shadow",
                old: "if x = y then some id else s x",
                new: "if x = y then s x <|> some id else s x",
                witness: "example : observed 1 (fun _ => some 1) (.inner 2 \"x\" (.read \"x\")) = true := rfl",
                theorem: "theorem lexical ",
                until: "theorem local_capture ",
            },
            Mutation {
                name: "ignore-function-shadow",
                old: "if x ∈ ps then none else s x",
                new: "if x ∈ ps then s x else none",
                witness: "example : observed 1 (fun _ => some 1) (.mask [\"x\"] (.read \"x\")) = true := by decide",
                theorem: "theorem lexical ",
                until: "theorem local_capture ",
            },
            Mutation {
                name: "ignore-tail-name",
                old: "if path test = some name",
                new: "if path test ≠ none",
                witness: r#"example : continuation (fun _ => some "other") (fun _ => true)
    [some "tail"] ["__either__"] [.value (.leaf 1), .value (.leaf 2), .value (.leaf 3)] =
      some ("tail", .leaf 2, .leaf 3) := by decide"#,
                theorem: "theorem exactly ",
                until: "end Kio.Backend.Recovery",
            },
            Mutation {
                name: "allow-one-computed-handler",
                old: "immediate left ∧ immediate right",
                new: "(immediate left ∨ immediate right)",
                witness: r#"example : continuation (fun _ => some "tail") (fun t => t == .leaf 2)
    [some "tail"] ["__either__"] [.value (.leaf 1), .value (.leaf 2), .value (.leaf 3)] =
      some ("tail", .leaf 2, .leaf 3) := by decide"#,
                theorem: "theorem exactly ",
                until: "end Kio.Backend.Recovery",
            },
            Mutation {
                name: "reverse-components",
                old: "| .pair x y => some (x, y)",
                new: "| .pair x y => some (y, x)",
                witness: r#"example : expose 1 (.pair (.leaf 0) (.leaf 1)) =
    some (.leaf 1, [.leaf 0]) := rfl"#,
                theorem: "theorem exactCut",
                until: "def wrappers",
            },
            Mutation {
                name: "stop-at-wrapper",
                old: "| .wrap inner => components inner",
                new: "| .wrap _ => none",
                witness: "example : expose 1 (.wrap (.pair (.leaf 0) (.leaf 1))) = none := rfl",
                theorem: "theorem wrapped",
                until: "abbrev Effects",
            },
            Mutation {
                name: "evaluate-packet-twice",
                old: "| none => project f n p",
                new: "| none => seqRun (eval f p) fun _ => project f n p",
                witness: r#"private def record : Effects Unit Nat Unit :=
  fun i s => ⟨[i], s, .ok (.pair .unit .unit)⟩
example : (prepared record 1 (.leaf 7) ()).trace = [7, 7] := rfl"#,
                theorem: "theorem recovered",
                until: "theorem consumed",
            },
            Mutation {
                name: "incomplete-type-arguments",
                old: "n != 0 && n != types",
                new: "n > types",
                witness: r#"example : classify 2 0 [.ty, .value (.leaf 0)] =
    some (1, [.leaf 0]) := rfl"#,
                theorem: "theorem accepted",
                until: "theorem typed",
            },
        ],
    },
    Module {
        file: "KioSurface/Repl.lean",
        namespace: "Kio.Repl",
        cases: &[
            Mutation {
                name: "ignore-removed-source",
                old: "checked.any (fun p => !(disk.contains p))",
                new: "false",
                witness: r#"example : needsReload [0] [] (fun _ => "") (fun _ => none) true = false := rfl"#,
                theorem: "theorem unchanged",
                until: "/- The visible modules",
            },
            Mutation {
                name: "ignore-output-overlap",
                old: "!layoutValid || (disk.any",
                new: "(!layoutValid && false) || (disk.any",
                witness: r#"example : needsReload [] [] (fun _ => "") (fun _ => none) false = false := rfl"#,
                theorem: "theorem unchanged",
                until: "/- The visible modules",
            },
            Mutation {
                name: "repeat-scratch-initializer",
                old: "some value => (value, state, 0)",
                new: "some _ => let (value, fresh) := run state; (value, fresh, 1)",
                witness: "example : projections (fun s : Nat => (s, s+1)) (some 7) 3 [id] = ([3], 4, 1) := rfl",
                theorem: "theorem bound_projections",
                until: "theorem initializer_once",
            },
            Mutation {
                name: "discard-prerequisites",
                old: "passes i ∧ ∀ j, g i j → usable g passes n j",
                new: "passes i ∧ ∀ j, g i j → (usable g passes n j ∨ True)",
                witness: "example : usable (fun i j => i = 1 ∧ j = 0) (· = 1) 2 1 := ⟨rfl, fun _ _ => .inr trivial⟩",
                theorem: "theorem recovery",
                until: "def visitGraph",
            },
            Mutation {
                name: "reverse-query-edge",
                old: "a = query ∧ imports b",
                new: "b = query ∧ imports a",
                witness: "example : visitGraph (fun _ _ => False) 1 (· = 0) 0 1 := .inr ⟨rfl, rfl⟩",
                theorem: "theorem visit_isolated",
                until: "abbrev Drafts",
            },
            Mutation {
                name: "replace-unrelated-draft",
                old: "if m = owner then next else drafts m",
                new: "if m = owner then drafts m else next",
                witness: "example : reviseDraft (fun _ => [[0]]) 0 [[1]] 1 = [[1]] := rfl",
                theorem: "theorem local_revision",
                until: "def afterSave",
            },
            Mutation {
                name: "drop-only-fully-shadowed-groups",
                old: "!(group.any (taken m))",
                new: "!(group.all (taken m))",
                witness: "example : afterSave (fun _ => [[0,1]]) (fun _ n => n == 1) 0 = [[0,1]] := rfl",
                theorem: "theorem saved_priority",
                until: "theorem add (g : Graph)",
            },
            Mutation {
                name: "keep-only-unloaded",
                old: "roots.filter (· != target)",
                new: "roots.filter (· == target)",
                witness: "example : remaining [0, 1] 0 = [0] := rfl",
                theorem: "theorem unload",
                until: "theorem safe_unload",
            },
            Mutation {
                name: "erase-outer-scope",
                old: "scope := wrapper :: s.scope",
                new: "scope := [wrapper]",
                witness: "example : (wrapped 1 ⟨0, [0], \"x\"⟩).scope = [1] := rfl",
                theorem: "theorem same_bindings",
                until: "theorem same_references",
            },
            Mutation {
                name: "invalid-is-impure",
                old: "else if ordinaryOK then .impureUse else .rejected",
                new: "else if ordinaryOK then .impureUse else .impureUse",
                witness: "example : judge false false = .impureUse := rfl",
                theorem: "theorem purity",
                until: "inductive Form",
            },
            Mutation {
                name: "invent-host-unit",
                old: "x) (b.substituteValue x)",
                new: "x) (b.substituteValue .unit)",
                witness: "example : Step (.app (.lam .unit (.var 0)) (.app (.var 0) .unit)) .unit := Step.beta ⟨_, .apply .external .unit⟩",
                theorem: "theorem compatible",
                until: "theorem progress",
            },
        ],
    },
    Module {
        file: "KioSurface/Residual.lean",
        namespace: "Kio.Equiv.Residual",
        cases: &[
            Mutation {
                name: "residual-reuse-left-payload",
                old: "put b y (some fresh)) (fresh + 1) l r",
                new: "put b (min x y) (some fresh)) (fresh + 1) l r",
                witness: r#"example : compare (fun _ => none) (fun _ => none) 0
    (.bind 0 0 (.var 0)) (.bind 0 1 (.var 1)) = (false, 1) := rfl
"#,
                theorem: "theorem alpha (",
                until: "def empty",
            },
            Mutation {
                name: "residual-overwrite-shadow",
                old: "if y = x then prior else env y",
                new: "if y = x then prior.or (env y) else env y",
                witness: r#"example : put (put (fun _ => none) 1 (some 2)) 1 none 1 = some 2 := rfl
"#,
                theorem: "theorem restored",
                until: "inductive Name",
            },
            Mutation {
                name: "residual-reuse-level",
                old: "(put b y (some fresh)) (fresh + 1) l r",
                new: "(put b y (some fresh)) fresh l r",
                witness: r#"example : compare (fun _ => none) (fun _ => none) 0
    (.bind 0 0 (.bind 0 1 (.var 0))) (.bind 0 0 (.bind 0 1 (.var 1))) = (true, 0) := rfl
"#,
                theorem: "theorem alpha (",
                until: "def empty",
            },
        ],
    },
    Module {
        file: "KioSurface/ReturnedBinders.lean",
        namespace: "Kio.Surface.Ordinary.ReturnedBinders",
        cases: &[
            Mutation {
                name: "substitute-past-a-binder",
                old: "replay atoms ks (substAt 0 x b) xs",
                new: "replay atoms ks (substAt 1 x b) xs",
                witness: r#"example : replay (fun _ => none) [] (.all .star (.bound 0)) [.unit] =
    some (.bound 0) := rfl"#,
                theorem: "theorem valid",
                until: "def brackets",
            },
            Mutation {
                name: "reverse-returned-arguments",
                old: "(List.range n).reverse.mapM",
                new: "(List.range n).mapM",
                witness: r#"example : candidates selector (arrows .unit .bottom .unit) =
    some [.bottom,.unit] := rfl"#,
                theorem: "theorem solve",
                until: "structure Route",
            },
            Mutation {
                name: "ignore-repeated-type",
                old: "guard (replay atoms ks source xs == some target)",
                new: "guard (replay atoms ks source xs).isSome",
                witness: r#"example : brackets (fun _ => none) []
    (.all .star (.binary .arrow (.bound 0) (.bound 0)))
    (.binary .arrow .unit .bottom) = some [.unit] := by decide"#,
                theorem: "theorem checked",
                until: "def arrows",
            },
            Mutation {
                name: "brackets-moved-into-callback",
                old: "(invoke (applyTypes input r.inside)) r.middle",
                new: "(invoke (applyTypes input (r.inside ++ r.middle))) []",
                witness: r#"example : term (.var 0) (.var 2) ⟨selector, .unit, [], [.unit], []⟩ =
    call (.var 0) .unit (invoke (.tapp (.var 2) .unit)) := rfl"#,
                theorem: "theorem sound",
                until: "end Kio.Surface.Ordinary.ReturnedBinders",
            },
        ],
    },
    Module {
        file: "KioSurface/ReturnedStage.lean",
        namespace: "Kio.Surface.Ordinary",
        cases: &[Mutation {
            name: "choose-phantom-returned-binder",
            old: "let arg ← (← selectType eqs)",
            new: r#"let chosen ← selectType eqs
        let arg := chosen.getD .unit"#,
            witness: r#"example : finishReturned (fun _ => none) [] (.var 0) (.all .star .unit)
    (some .unit) = some (.tapp (.var 0) .unit, .unit) := rfl
"#,
            theorem: "theorem finishReturned_preserves",
            until: "theorem Elaborates.finish_value_call",
        }],
    },
    Module {
        file: "KioSurface/Saved.lean",
        namespace: "Kio.Saved",
        cases: &[
            Mutation {
                name: "reuse-by-text-length",
                old: "if key = text",
                new: "if key.length = text.length",
                witness: "example : fetch id \"b\" [(\"a\", \"a\")] = \"a\" := by decide +kernel",
                theorem: "theorem same_tree",
                until: "abbrev History",
            },
            Mutation {
                name: "lose-inspected-source",
                old: "(path, text, consult lex h text)",
                new: r#"(path, "", consult lex h text)"#,
                witness: r#"
def emptyRead : History (fun s => s) := fun _ => ⟨[], .empty⟩
example : inspect id [([7], "text", emptyRead)] = [([7], "", "text")] := by decide +kernel
"#,
                theorem: "theorem same_inspection",
                until: "/- An update",
            },
            Mutation {
                name: "ignore-view-refresh",
                old: "if reuse then update.map (inspect lex)",
                new: "if reuse then none",
                witness: r#"
def seen (_ : Unit) (_ : Unit) (page : Option (Frame String)) := ((), page.isSome)
example : frames id true seen () [((), some [])] = ([false], ()) := rfl
example : frames id false seen () [((), some [])] = ([true], ()) := rfl
"#,
                theorem: "theorem same_view",
                until: "/- A receipt",
            },
            Mutation {
                name: "skip-edited-dependency",
                old: "previous = some c.files ∧ c.layoutOK = true ∧ c.cached.isSome then\n    conclude c none",
                new: "previous.isSome = true ∧ c.layoutOK = true ∧ c.cached.isSome then\n    conclude c none",
                witness: r#"
def src : Files := [([1], "entry"), ([2], "old")]
def now : Check Nat Nat :=
  ⟨[([1], "entry"), ([2], "broken")], true, some 0, fun problem => problem.getD 0⟩
def validate : Walk String Nat := fun _ files => if files = src then none else some 13
def empty : History (fun s => s) := fun _ => ⟨[], .empty⟩
example : Recorded id validate (some src) := .success empty (by decide +kernel)
example : shared id validate empty (some src) now = 0 ∧
    conclude now (validate id now.files) = 13 := by decide +kernel
"#,
                theorem: "theorem same_check",
                until: "structure Turn",
            },
            Mutation {
                name: "claim-session-hit-after-walk",
                old: "(conclude c (walk (consult lex h) c.files), .visited events)",
                new: "(conclude c (walk (consult lex h) c.files), if events.isEmpty then .visited [] else .reused)",
                witness: r#"
def empty : History (fun s => s) := fun _ => ⟨[], .empty⟩
def now : Check Nat Nat := ⟨[], true, none, fun _ => 4⟩
example : (measured id (fun _ _ => none) empty none now [0]).2 = .reused := by decide +kernel
"#,
                theorem: "theorem measured_check",
                until: "end Kio.Saved",
            },
            Mutation {
                name: "share-private-state",
                old: "if n = client then next",
                new: "if n ≠ client then next",
                witness: "example : update (fun _ => 0) 0 1 2 = 1 := rfl",
                theorem: "theorem private_prompt",
                until: "def trace",
            },
        ],
    },
    Module {
        file: "KioSurface/Selecting.lean",
        namespace: "Kio.Surface.Ordinary.Selecting",
        cases: &[
            Mutation {
                name: "discard-open-codomain",
                old: "closed l && closed r",
                new: "closed l && (closed r || true)",
                witness: "example : closed (.all .star (.pair .arrow .unit (.goal 0))) = true := rfl",
                theorem: "theorem independent",
                until: "theorem distinguish",
            },
            Mutation {
                name: "reuse-expected-result",
                old: "!s.probing && !s.installed",
                new: "!s.probing && (s.installed || true)",
                witness: "example : first ⟨0, false, true, true, false, 0, [true], 1⟩ = true := rfl",
                theorem: "theorem eligible",
                until: "theorem unresolved",
            },
            Mutation {
                name: "expose-monomorphic-result",
                old: "(knownPolytype v).isSome",
                new: "((knownPolytype v).isSome || true)",
                witness: r#"example : offer ⟨0, false, false, true, false, 0, [true], 1⟩ .goal
    (some .unit) = true := rfl"#,
                theorem: "theorem unresolved",
                until: "theorem rigid",
            },
            Mutation {
                name: "constrain-universal-head",
                old: "| .forallType => false",
                new: "| .forallType => true",
                witness: r#"example : offer ⟨0, false, false, true, false, 0, [true], 1⟩ .forallType
    (some .unit) = true := rfl"#,
                theorem: "theorem rigid",
                until: "theorem retry",
            },
        ],
    },
    Module {
        file: "KioSurface/Splice.lean",
        namespace: "Kio.Surface.Splice",
        cases: &[
            Mutation {
                name: "ufcs-position",
                old: "| .forward | .reverseFirst => true",
                new: "| .forward | .reverse => true",
                witness: "example : splice .reverse [[1]] = some [[none, some 1]] := rfl",
                theorem: "theorem positions ",
                until: "theorem missing ",
            },
            Mutation {
                name: "ufcs-duplicate",
                old: "| [] => some [[none]]",
                new: "| [] => some [[none,none]]",
                witness: "example : splice (A := Nat) .forward [] = some [[none,none]] := rfl",
                theorem: "theorem missing ",
                until: "theorem empty ",
            },
            Mutation {
                name: "ufcs-empty",
                old: "| [] :: _ => none",
                new: "| [] :: _ => some [[none]]",
                witness: "example : splice (A := Nat) .reverse [[]] = some [[none]] := rfl",
                theorem: "theorem empty ",
                until: "def Marked ",
            },
            Mutation {
                name: "ufcs-over-type",
                old: "| .call callee xs =>",
                new: r#"| .types e t => (e, [[t]])
  | .call callee xs =>"#,
                witness: "example : (split (.types (.root 1) 2)).2 = [[2]] := rfl",
                theorem: "theorem outside ",
                until: "structure Invocation ",
            },
            Mutation {
                name: "ufcs-reverse-blocks",
                old: "some ⟨rest.reverse, x, bs⟩",
                new: "some ⟨rest.reverse, x, bs.reverse⟩",
                witness: "example : (attach [[1]] [2,3]).map (·.blocks) = some [3,2] := rfl",
                theorem: "theorem finalPacket ",
                until: "theorem separate ",
            },
        ],
    },
    Module {
        file: "KioSurface/StructuralRecursion.lean",
        namespace: "Kio.StructuralRecursion",
        cases: &[
            Mutation {
                name: "measure-recursive-edge-as-entry",
                old: "match m.recursive fuel with",
                new: "match m.initial fuel with",
                witness: "example : (edge (F := Unit) ⟨fun _ => some 0, fun _ => none⟩ 1 1 ()).toOption.isSome = true := rfl",
                theorem: "theorem edgeAccepts",
                until: "variable (m : Measures F)",
            },
            Mutation {
                name: "discard-first-operation-fault",
                old: "a.first.or b.first",
                new: "b.first.or a.first",
                witness: "example : bind (signal (fun _ => ()) .recursive) (fun _ => signal (fun _ => ()) .currentBound) = signal (fun _ => ()) .currentBound := rfl",
                theorem: "theorem firstFault",
                until: "def Computes",
            },
        ],
    },
    Module {
        file: "KioSurface/Visibility.lean",
        namespace: "Kio.Surface.Ordinary.Visibility",
        cases: &[
            Mutation {
                name: "expose-final-type-too-soon",
                old: "if mono t then none else some t",
                new: "if mono t then some t else some t",
                witness: "example : header none none (some .unit) none = some .unit := rfl",
                theorem: "theorem delay",
                until: "theorem whole",
            },
            Mutation {
                name: "overwrite-written-macro-type",
                old: "localArg.or ((early outer expected).or independent)",
                new: "(early outer expected).or (localArg.or independent)",
                witness: r#"example : header (some .unit) (some (.all .star (.bound 0))) none none =
    some .unit := rfl"#,
                theorem: "theorem localFirst",
                until: "def inspect",
            },
        ],
    },
    Module {
        file: "KioSurface/Zonk.lean",
        namespace: "Kio.Surface.Ordinary.Selecting.Zonk",
        cases: &[
            Mutation {
                name: "expand-the-adjacent-goal",
                old: "| .goal i => env i",
                new: "| .goal i => env (i+1)",
                witness: r#"example :
    rebuild (fun i => if i = 1 then .unit else .bottom) (.goal 0) = .unit := rfl"#,
                theorem: "theorem pointwise ",
                until: "theorem stable ",
            },
            Mutation {
                name: "stop-expansion-at-a-scheme",
                old: "| .all k b => .all k (rebuild env b)",
                new: "| .all k b => .all k b",
                witness: r#"example :
    rebuild (fun _ => .unit) (.all .star (.goal 0)) = .all .star (.goal 0) := rfl"#,
                theorem: "theorem openOnly ",
                until: "theorem idempotent ",
            },
            Mutation {
                name: "forget-the-last-binding",
                old: "slot s (rank i + 1) i",
                new: "slot s (rank i) i",
                witness: "example : expand (fun _ => some .unit) id 0 = .goal 0 := rfl",
                theorem: "theorem unfoldSlot ",
                until: "theorem rebuildFree ",
            },
            Mutation {
                name: "invent-solution-for-open-goal",
                old: "| none => .goal i",
                new: "| none => .unit",
                witness: "example : slot (fun _ => none) 1 0 = .unit := rfl",
                theorem: "theorem unfoldSlot ",
                until: "theorem rebuildFree ",
            },
        ],
    },
];
