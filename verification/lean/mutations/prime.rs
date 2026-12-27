use super::{Module, Mutation};

pub(super) const MODULES: &[Module] = &[
    Module {
        file: "KioPrime/AliasMembers.lean",
        namespace: "Kio.Prime.AliasMembers",
        cases: &[
            Mutation {
                name: "count-kinds-only",
                old: "decide (pair.2 = params)",
                new: "decide (pair.2.length = params.length)",
                witness: r#"example : retain [.star] (some (([0],1),[.constructor .star])) =
    some (([0],1),[.constructor .star]) := rfl"#,
                theorem: "private theorem edge",
                until: "private inductive Ends",
            },
            Mutation {
                name: "alias-leaf-only",
                old: "if k = x then some a",
                new: "if k.2 = x.2 then some a",
                witness: "example : save (fun _ => none) ([0],1) none ([1],1) = some none := rfl",
                theorem: "private theorem publish",
                until: "private theorem correct",
            },
            Mutation {
                name: "accept-alias-cycle",
                old: "else (none, m)",
                new: "else (some (x,bs), m)",
                witness: r#"example :
    let x : Key := ([0],1)
    let w : Table := fun _ => some (.alias x [])
    (walk w x (fun _ => none) []).1 = some (x,[]) := by
  dsimp only
  rw [walk]
  simp"#,
                theorem: "private theorem correct",
                until: "theorem resolve",
            },
            Mutation {
                name: "skip-alias-entry",
                old: "todo.foldl (fun acc",
                new: "todo.tail.foldl (fun acc",
                witness: r#"example :
    let x : Key := ([0],1)
    let w : Table := fun _ => some (.alias x [])
    populate w [x] (fun _ => none) [x] x = none := rfl"#,
                theorem: "private theorem complete",
                until: "def terminal",
            },
        ],
    },
    Module {
        file: "KioPrime/AliasScope.lean",
        namespace: "Kio.Prime.AliasMembers.Scope",
        cases: &[
            Mutation {
                name: "positional-count",
                old: "n == m && positional ps args",
                new: "(n == m || n != m) && positional ps args",
                witness: "example : positional [(0,.star),(1,.star)] [.bare 1,.bare 0] = true := rfl",
                theorem: "theorem identity",
                until: "inductive Head",
            },
            Mutation {
                name: "alias-renamed-source",
                old: ".bare _, .item p s => some (p,s)",
                new: ".bare n, .item p _ => some (p,n)",
                witness: "example : target ⟨[(3,.item [1] 2)],[]⟩ [0] (.bare 3) = some ([1],3) := rfl",
                theorem: "theorem lookup",
                until: "theorem localTarget",
            },
            Mutation {
                name: "alias-late-type",
                old: "k.1 != c || k.2 ∈ env.localTypes",
                new: "k.1 != c || k.1 == c || k.2 ∈ env.localTypes",
                witness: r#"example : target ⟨[(4,.qualifier [0])],[]⟩ [0] (.qualified 4 [] 2) =
    some ([0],2) := rfl"#,
                theorem: "theorem localTarget",
                until: "structure Extension",
            },
        ],
    },
    Module {
        file: "KioPrime/CompatibleReduction.lean",
        namespace: "Kio.Prime",
        cases: &[
            Mutation {
                name: "swap-pair-children-on-right-step",
                old: "CompatibleStep (.pair l r) (.pair l r')",
                new: "CompatibleStep (.pair l r) (.pair r' l)",
                witness: r#"def left : Term := .lam .unit (.var 0)
def source : Term := .pair left (.letE .unit (.var 0))
def wrong : Term := .pair .unit left
def arrow : Ty := .binary .arrow .unit .unit
example : CompatibleStep source wrong := .pairRight (.valueHead .letE)
example : infer (fun _ => none) [] [] source = some (.binary .product arrow .unit) := rfl
example : infer (fun _ => none) [] [] wrong = some (.binary .product .unit arrow) := rfl
"#,
                theorem: "theorem CompatibleStep.preserves",
                until: "inductive PureValue",
            },
            Mutation {
                name: "require-value-inside-lambda",
                old: "| lam : PureValue (.lam a body)",
                new: "| lam : PureValue body → PureValue (.lam a body)",
                witness: r#"def identity : Term := .lam .unit (.var 0)
example : infer (fun _ => none) [] [] identity = some (.binary .arrow .unit .unit) := rfl
example : ¬ PureValue identity ∧ ∀ reduct, ¬ CompatibleStep identity reduct := by
  constructor
  · intro value
    change PureValue (.lam .unit (.var 0)) at value
    cases value with
    | lam body => cases body
  · intro reduct step
    change CompatibleStep (.lam .unit (.var 0)) reduct at step
    cases step with
    | valueHead head => cases head
    | typeHead head => cases head
    | lamBody body =>
      cases body with
      | valueHead head => cases head
      | typeHead head => cases head
"#,
                theorem: "theorem HasType.progress",
                until: "end Kio.Prime",
            },
        ],
    },
    Module {
        file: "KioPrime/Component.lean",
        namespace: "Kio.Prime.Normalization.Component",
        cases: &[
            Mutation {
                name: "covariant-arrow-input",
                old: ".node .arrow (shape slots a) (shape slots b)",
                new: ".node .components (shape slots a) (shape slots b)",
                witness: r#"example :
    let s : SlotsOf (fun _ : Unit => 0) := fun _ _ => .unknown
    shape (P := Unit) s (.arrow (.param ()) (.bound 0)) =
      .node .components (.member (.inr ())) (.fixed 0) := rfl
"#,
                theorem: "theorem ordered",
                until: "def marked",
            },
            Mutation {
                name: "covariant-abstract-argument",
                old: ".node (.argument .unknown)",
                new: ".node (.argument (.imported .pos))",
                witness: r#"example :
    let s : SlotsOf (fun _ : Unit => 0) := fun _ _ => .unknown
    shape (P := Unit) s (.apply (.bound 0) (.param ())) =
      .node (.argument (.imported .pos))
        (.node .abstractHead (.fixed 0) (.fixed 0)) (.member (.inr ())) := rfl
"#,
                theorem: "theorem ordered",
                until: "def marked",
            },
            Mutation {
                name: "forget-constructor-arguments",
                old: "x ⟨m, fun i => evaluate x params ρ (args i)⟩",
                new: "x ⟨m, fun i _ => evaluate x params ρ (args i) []⟩",
                witness: r#"example :
    let x : Index (fun _ : Unit => 1) → Candidate :=
      fun t => t.2 0 [both top top]
    let p : Unit → Family := fun _ args => args.headD top
    evaluate x p (fun _ => trivial) (.member () fun _ => .param ()) [] = top := rfl
"#,
                theorem: "theorem forward",
                until: "theorem spine_head",
            },
            Mutation {
                name: "reverse-constructor-prefix",
                old: "xs.foldl Tree.apply head",
                new: "xs.reverse.foldl Tree.apply head",
                witness: r#"example :
    let x : Index (fun _ : Unit => 1) → Candidate := fun _ => top
    let p : Unit → Family := fun _ args => args.headD top
    let args := [.constant trivial, .product (.constant trivial) (.constant trivial)]
    evaluate x p (fun _ => trivial) (specializeHead (.param ()) args) [] =
      both top top := rfl
"#,
                theorem: "theorem specialized",
                until: "theorem forward",
            },
        ],
    },
    Module {
        file: "KioPrime/Components.lean",
        namespace: "Kio.Prime.Normalization.Components",
        cases: &[
            Mutation {
                name: "lose-later-payload-dependency",
                old: "Within used a ∧ Within used b",
                new: "Within used a ∨ Within used b",
                witness: r#"example : Within (fun _ => False) (.binary .product .unit (.atom 7)) :=
  .inl True.intro"#,
                theorem: "theorem unchanged ",
                until: "structure Ready ",
            },
            Mutation {
                name: "forget-prior-nominal",
                old: "used i ∨ ∃ m, pick i = some m",
                new: "used i ∧ ∃ m, pick i = some m",
                witness: r#"example : ¬ add (fun i => i = 0) (fun _ => (none : Option Unit)) 0 := by
  simp [add]"#,
                theorem: "theorem preserve ",
                until: "inductive Supply ",
            },
            Mutation {
                name: "overwrite-prior-nominal",
                old: "∀ i, used i → pick i = none",
                new: "∀ i, ¬ used i → pick i = none",
                witness: r#"example : Fresh (fun i => i = 0) (fun i => if i = 0 then some () else none) :=
  fun _ h => by simp [h]"#,
                theorem: "theorem preserve ",
                until: "inductive Supply ",
            },
        ],
    },
    Module {
        file: "KioPrime/Declarations.lean",
        namespace: "Kio.Prime.Normalization.Declarations",
        cases: &[
            Mutation {
                name: "forget-signature",
                old: "decide (infer k [] ctx d.body = some d.signature)",
                new: "(infer k [] ctx d.body).isSome",
                witness: r#"example : accepts (fun _ => none) [] [⟨.bottom, .unit⟩] = true := rfl
"#,
                theorem: "theorem linked",
                until: "theorem imports",
            },
            Mutation {
                name: "lose-older-binding",
                old: "cons ((erase d.body).sub prev) prev",
                new: "cons ((erase d.body).sub prev) var",
                witness: r#"example : link var [⟨.unit, .unit⟩, ⟨.unit, .unit⟩] 1 = var 0 := rfl
"#,
                theorem: "theorem stable",
                until: "def slot",
            },
        ],
    },
    Module {
        file: "KioPrime/ExecutableReferences.lean",
        namespace: "Kio.Prime.Execution.RefTree",
        cases: &[Mutation {
            name: "introduce-host-in-projector",
            old: "(.binder (.both (.localVar 0) (rename Nat.succ payload)))",
            new: "(.binder (.both (.decl 77) (rename Nat.succ payload)))",
            witness: "example : Contracts .inert (.binder (.both (.decl 77) .inert)) := .projectExists",
            theorem: "theorem Contracts.derives",
            until: "inductive Move",
        }],
    },
    Module {
        file: "KioPrime/Growth.lean",
        namespace: "Kio.Prime.Normalization.Modules",
        cases: &[
            Mutation {
                name: "forget-provider-relocation",
                old: "(locate needs now))).sub b",
                new: "(locate needs old))).sub b",
                witness: r#"example :
    let needs : Layout := [(1,.unit)]
    let env := cons (.var 9) (.var)
    (erase ((Term.var 0).renameValue (locate needs needs))).sub env = .var 9 := rfl"#,
                theorem: "theorem client ",
                until: "theorem block ",
            },
            Mutation {
                name: "insert-at-the-wrong-end",
                old: "Preserves old a (p :: now) (cons value b)",
                new: "Preserves old a (p :: now) (fun i => if i = 0 then value else b i)",
                witness: r#"example :
    let b : Nat → Expr := .var
    let shifted := fun i => if i = 0 then Expr.var 9 else b i
    shifted ([(2,Ty.unit),(1,Ty.unit)].idxOf (1,Ty.unit)) = .var 1 := rfl"#,
                theorem: "theorem fresh ",
                until: "theorem shared ",
            },
            Mutation {
                name: "reuse-old-import-slots",
                old: "e.renameValue (locate needs more)",
                new: "(let _ := (needs, more); e)",
                witness: r#"example :
    let t := Ty.binary .arrow .unit .unit
    let old : Layout := [(0,t)]
    let added : Layout := [(1,t), (0,t)]
    let e := Term.lam .unit (.app (.var 1) (.var 0))
    let wrong := widen old added e
    infer (fun _ => none) [] (types added) wrong = some t ∧
      wrong = .lam .unit (.app (.var 1) (.var 0)) := by
  constructor <;> rfl"#,
                theorem: "theorem consumerExtension ",
                until: "def reindex ",
            },
            Mutation {
                name: "reuse-module-import-slots",
                old: "(ds.map Prod.fst).zip (move f ds)",
                new: "(ds.map Prod.fst).zip (move (let _ := f; id) ds)",
                witness: r#"example :
    let t := Ty.binary .arrow .unit .unit
    let widened : Layout := [(1,t), (0,t)]
    let ds : Code := [(2, ⟨t, .var 0⟩), (3, ⟨t, .var 1⟩)]
    let wrong := reindex (locate [(0,t)] widened) ds
    accepts (fun _ => none) (types widened) (wrong.map Prod.snd) = true ∧
      (wrong[1]?).map (fun d => d.2.body) = some (.var 1) := by
  constructor <;> rfl"#,
                theorem: "private theorem relocateBlock ",
                until: "inductive AddsImports ",
            },
        ],
    },
    Module {
        file: "KioPrime/Header.lean",
        namespace: "Kio.Prime.Header",
        cases: &[
            Mutation {
                name: "header-not-a-prefix",
                old: "| .only p => p.isPrefixOf consumer",
                new: "| .only p => consumer.isPrefixOf p",
                witness: r#"example : visible [0, 1] (.only [0]) = false := rfl
"#,
                theorem: "theorem intersects",
                until: "theorem exposure",
            },
            Mutation {
                name: "header-admit-duplicate",
                old: "| _ => false)) && admit more",
                new: "| _ => decide (origin = other))) && admit more",
                witness: r#"example : admit [(2, .item [0] 4), (2, .item [0] 4)] = true := by decide
"#,
                theorem: "theorem admission",
                until: "def find",
            },
            Mutation {
                name: "header-skip-last-entry",
                old: "if n = m then some o else find n rest",
                new: "if n = m then some o else if rest.length > 1 then find n rest else none",
                witness: r#"example : find 1 [(2, .localItem 0), (1, .qualifier [2])] = none := rfl
"#,
                theorem: "theorem member",
                until: "theorem keep",
            },
            Mutation {
                name: "header-fetch-private",
                old: "visible consumer d.access",
                new: "visible consumer d.access || decide (d.access = .hidden)",
                witness: r#"example : fetch (fun _ _ => some ⟨.hidden, 3, 2, true⟩) [0] [1] 0 =
    some ⟨.hidden, 3, 2, true⟩ := rfl
"#,
                theorem: "theorem imported",
                until: "theorem exported",
            },
            Mutation {
                name: "header-drop-provider",
                old: "List Nat := p ++ [n]",
                new: "List Nat := p.take 0 ++ [n]",
                witness: r#"example : hostKey [0] 7 = hostKey [1] 7 := rfl
"#,
                theorem: "theorem sameHost",
                until: "def residual",
            },
            Mutation {
                name: "header-use-caller",
                old: "some (hostKey p n)",
                new: "some (hostKey (p.take 0 ++ c) n)",
                witness: r#"example :
    residual (fun _ _ => some ⟨.all, 3, 2, true⟩) [(1, .item [0] 4)]
      (fun _ => none) [7] (.bare 1) = some [7, 4] := rfl
"#,
                theorem: "theorem aliases",
                until: "theorem shadow",
            },
        ],
    },
    Module {
        file: "KioPrime/Host.lean",
        namespace: "Kio.Prime.Host",
        cases: &[Mutation {
            name: "resume-inside-the-let-body",
            old: "Context (fun x => .letE (c x) b)",
            new: "Context (fun x => .letE b (c x))",
            witness: r#"example : Context (fun x => .letE .unit x) := .rhs .hole
example : infer (fun _ => none) [] [] (.letE .unit (.var 0)) = some .unit := rfl
example : infer (fun _ => none) [] [] (.var 0) = none := rfl
"#,
            theorem: "theorem Context.extract",
            until: "private def Active",
        }],
    },
    Module {
        file: "KioPrime/Imports.lean",
        namespace: "Kio.Prime.Normalization.Modules",
        cases: &[
            Mutation {
                name: "lose-import-on-growth",
                old: r#"  sites.mapM (port decode w env c)
"#,
                new: r#"  if env.length > 1 then none else sites.mapM (port decode w env c)
"#,
                witness: r#"example :
    let world : Header.World := fun _ _ => some ⟨.all, 7, 0, false⟩
    let env : Header.Header := [(2, .item [1] 0)]
    let larger : Header.Header := (3, .qualifier [4]) :: env
    let sites : List Site := [(fun _ => none, .bare 2)]
    Header.admit env = true ∧ Header.admit larger = true ∧
      importSlots Ty.atom world env [] sites = some [(7, .atom 0)] ∧
      importSlots Ty.atom world larger [] sites = none := ⟨rfl,rfl,rfl,rfl⟩"#,
                theorem: "theorem preservedImports ",
                until: "theorem slotAt ",
            },
            Mutation {
                name: "identify-import-by-signature",
                old: "=> some (d.identity, decode d.signature)",
                new: "=> some (d.signature, decode d.signature)",
                witness: r#"example :
    let world : Header.World := fun _ _ => some ⟨.all, 7, 0, false⟩
    let env : Header.Header := [(3, .qualifier [2])]
    importSlots (fun _ => .unit) world env [] [(fun _ => none, .member 3 1)] =
      some [(0, .unit)] := rfl"#,
                theorem: "theorem slotAt ",
                until: "theorem retained ",
            },
            Mutation {
                name: "decode-import-by-identity",
                old: "=> some (d.identity, decode d.signature)",
                new: "=> some (d.identity, decode d.identity)",
                witness: r#"example :
    let world : Header.World := fun _ _ => some ⟨.all, 7, 0, false⟩
    let env : Header.Header := [(2, .item [1] 0)]
    importSlots Ty.atom world env [] [(fun _ => none, .bare 2)] =
      some [(7, .atom 7)] := rfl"#,
                theorem: "theorem slotAt ",
                until: "theorem retained ",
            },
        ],
    },
    Module {
        file: "KioPrime/Installation.lean",
        namespace: "Kio.Prime.Normalization.Installation",
        cases: &[
            Mutation {
                name: "drop-witness-stage",
                old: "makeBox (table r.member).witnesses.length",
                new: "makeBox ((table r.member).witnesses.length - 1)",
                witness: r#"private def findSlot (n : Nat) := if n = 0 then some () else none
private abbrev count (_ : Unit) := 0
private def table : Payloads.Table count findSlot :=
  fun _ => ⟨0, rfl, [.star], .bound ⟨0, by decide⟩⟩
private def make : Request count := ⟨3, (), Fin.elim0, .construct⟩
private def get : Request count := ⟨4, (), Fin.elim0, .project⟩
example : operation table make = operation table get := rfl"#,
                theorem: "theorem block",
                until: "theorem shapeIndependent",
            },
            Mutation {
                name: "reverse-installed-slots",
                old: "rs.foldr",
                new: "rs.reverse.foldr",
                witness: r#"private def findSlot (n : Nat) := if n = 0 then some () else none
private abbrev count (_ : Unit) := 0
private def table : Payloads.Table count findSlot :=
  fun _ => ⟨0, rfl, [.star], .bound ⟨0, by decide⟩⟩
private def make : Request count := ⟨3, (), Fin.elim0, .construct⟩
private def get : Request count := ⟨4, (), Fin.elim0, .project⟩
example : install table [make, get] Expr.var 0 =
    operation table get := rfl"#,
                theorem: "theorem block",
                until: "theorem shapeIndependent",
            },
            Mutation {
                name: "omit-projector-handler",
                old: ".binary .arrow t (view p)",
                new: ".binary .arrow t t",
                witness: r#"private def findSlot (n : Nat) := if n = 0 then some () else none
private abbrev count (_ : Unit) := 0
private def table : Payloads.Table count findSlot :=
  fun _ => ⟨0, rfl, [.star], .bound ⟨0, by decide⟩⟩
private def make : Request count := ⟨3, (), Fin.elim0, .construct⟩
private def get : Request count := ⟨4, (), Fin.elim0, .project⟩
example : (port table get).2 =
    .binary .arrow (.atom 0) (.atom 0) := rfl"#,
                theorem: "theorem block",
                until: "theorem shapeIndependent",
            },
        ],
    },
    Module {
        file: "KioPrime/Instantiation.lean",
        namespace: "Kio.Prime.Normalization.Instantiation",
        cases: &[
            Mutation {
                name: "reverse-caller-application",
                old: ".apply (argument a f) (argument a t)",
                new: ".apply (argument a t) (argument a f)",
                witness: r#"example :
  argument (fun _ => trivial) (.binary .apply (.bound 1) (.bound 0)) =
    (.apply (.bound 0) (.bound 1) : Tree (fun _ : Unit => 1) Unit) := rfl"#,
                theorem: "theorem meaning ",
                until: "theorem explicitArgs ",
            },
            Mutation {
                name: "forget-caller-parameter",
                old: "| .bound i => .bound i",
                new: "| .bound _ => .bound 0",
                witness: r#"example :
  argument (fun _ => trivial) (.all .star (.bound 1)) =
    (.all (.bound 0) : Tree (fun _ : Unit => 1) Unit) := rfl"#,
                theorem: "theorem meaning ",
                until: "theorem explicitArgs ",
            },
            Mutation {
                name: "force-caller-atom",
                old: ".constant (a i)",
                new: ".constant (fun _ => a i [])",
                witness: r#"example :
  let a : Env := fun _ xs => xs.headD top
  let x : Index (fun _ : Unit => 1) → Candidate := fun _ => top
  evaluate x (fun _ : Unit => trivial) (fun _ => trivial)
    (argument a (.atom 0)) [both top top] = top := rfl"#,
                theorem: "theorem meaning ",
                until: "theorem explicitArgs ",
            },
            Mutation {
                name: "capture-outer-constructor",
                old: "if i < d then i else i+n",
                new: "if i ≤ d then i else i+n",
                witness: r#"example :
    lift 2 (.bound 0 : Tree (fun _ : Unit => 1) Unit) = .bound 0 := rfl"#,
                theorem: "theorem lifted ",
                until: "def supply ",
            },
            Mutation {
                name: "lose-local-witness",
                old: "if i < d then i else i+n",
                new: "if i < d then i+n else i+n",
                witness: r#"example :
    lift 1 (.hide 2 (.bound 0) : Tree (fun _ : Unit => 1) Unit) =
      .hide 2 (.bound 1) := rfl"#,
                theorem: "theorem lifted ",
                until: "def supply ",
            },
            Mutation {
                name: "skip-hidden-binders",
                old: "replace arg localIndex (d+n) a",
                new: "replace arg localIndex d a",
                witness: r#"example :
    replace (fun n (_ : Unit) => .bound n) (fun _ i => i) 0
      (.hide 2 (.param ()) : Tree (fun _ : Unit => 1) Unit) =
        (.hide 2 (.bound 0) : Tree (fun _ : Unit => 1) Unit) := rfl"#,
                theorem: "private theorem across ",
                until: "private theorem past ",
            },
        ],
    },
    Module {
        file: "KioPrime/IntrinsicValues.lean",
        namespace: "Kio.Prime.Normalization.Intrinsic",
        cases: &[
            Mutation {
                name: "forget-saved-result-type",
                old: "delay (delay (delay (lam (choose (var 0)))))",
                new: "delay (delay (lam (choose (var 0))))",
                witness: "example : eitherValue = delay branchValue := rfl",
                theorem: "theorem Binding.typed",
                until: "theorem injection_call",
            },
            Mutation {
                name: "always-demand-on-true",
                old: "logicalValue (on : Sums.Side) := lam (short on",
                new: "logicalValue (_on : Sums.Side) := lam (short .left",
                witness: "example : logicalValue .right = logicalValue .left := rfl",
                theorem: "theorem logical_call",
                until: "end Kio.Prime.Normalization.Intrinsic",
            },
        ],
    },
    Module {
        file: "KioPrime/Kinding.lean",
        namespace: "Kio.Prime",
        cases: &[Mutation {
            name: "skip-nested-scheme",
            old: "| .binary _ l r => admissibleSchemes l && admissibleSchemes r",
            new: "| .binary _ l _ => admissibleSchemes l",
            witness: "example : admissibleSchemes (.binary .product .unit (.all (.constructor .star) .unit)) = true := rfl",
            theorem: "theorem admissibleSchemes_iff",
            until: "end Kio.Prime",
        }],
    },
    Module {
        file: "KioPrime/Linkage.lean",
        namespace: "Kio.Prime.Normalization.Linkage",
        cases: &[
            Mutation {
                name: "leak-constructor-witness",
                old: "(lam (wrap (n+1) (var 0)))",
                new: "(lam (var 0))",
                witness: "example : makeBox 2 = delays 2 Primitive.unit := rfl",
                theorem: "theorem constructor",
                until: "theorem expose",
            },
            Mutation {
                name: "skip-witness-stage",
                old: "delays (n+1) (lam (wrap",
                new: "delays n (lam (wrap",
                witness: "example : makeBox 1 = lam (wrap 1 (var 0)) := rfl",
                theorem: "theorem constructor",
                until: "theorem expose",
            },
            Mutation {
                name: "expose-payload-type",
                old: "p@(.bind _ _) => Nominal.answer p",
                new: "p@(.bind _ _) => inner p",
                witness: "example : view (.bind .star (.body (.bound 0))) = .bound 0 := rfl",
                theorem: "theorem constructor",
                until: "theorem expose",
            },
            Mutation {
                name: "capture-visible-parameter",
                old: "liftAt 0 (raiseBy n t)",
                new: "liftAt 1 (raiseBy n t)",
                witness: "example : raiseBy 2 (.bound 0) = .bound 0 := rfl",
                theorem: "private theorem skip",
                until: "theorem recent",
            },
            Mutation {
                name: "unlinked-import",
                old: "(cons e env)",
                new: "(cons (app (lam (app (var 0) (var 0))) (lam (app (var 0) (var 0)))) env)",
                witness: r#"example (pick : Nat → Option Unit) (b : Body (fun _ : Unit => 0))
    (other : Env) (h : Provides pick other b t e) :
    Bindings pick other b [t] (cons (app (lam (app (var 0) (var 0))) (lam (app (var 0) (var 0)))) var) :=
  .prepend (.external []) h"#,
                theorem: "theorem ready",
                until: "open Declarations Positivity",
            },
        ],
    },
    Module {
        file: "KioPrime/LinkedGrowth.lean",
        namespace: "Kio.Prime.Host",
        cases: &[Mutation {
            name: "wrong-typed-provider",
            old: "e.substituteValues slots",
            new: "e.substituteValues (fun i => slots (i+1))",
            witness: r#"example :
    read Term.var (.tlam .star (.lam .unit (.app (.var 1) (.var 0)))) =
      .tlam .star (.lam .unit (.app (.var 2) (.var 0))) := rfl"#,
            theorem: "private theorem reads ",
            until: "private theorem steps ",
        }],
    },
    Module {
        file: "KioPrime/Modules.lean",
        namespace: "Kio.Prime.Normalization.Modules",
        cases: &[
            Mutation {
                name: "same-type-wrong-import",
                old: "dst.idxOf port",
                new: "(dst.map Prod.snd).idxOf port.2",
                witness: "example : locate [(0,.unit)] [(1,.unit),(0,.unit)] 0 = 0 := rfl",
                theorem: "theorem origin ",
                until: "def Keeps ",
            },
            Mutation {
                name: "move-local-reference",
                old: "move (up f) ds",
                new: "move f ds",
                witness: r#"example :
    (move (fun _ => 1) [(0,⟨.unit,.unit⟩),(1,⟨.unit,.var 0⟩)]).map (·.body) =
      [.unit, .var 1] := rfl"#,
                theorem: "theorem accepted ",
                until: "def after ",
            },
        ],
    },
    Module {
        file: "KioPrime/Nominal.lean",
        namespace: "Kio.Prime.Nominal",
        cases: &[
            Mutation {
                name: "extra-hidden-stage",
                old: "| .body _ => 0",
                new: "| .body _ => 1",
                witness: "example : (Payload.bind .star (.body (.bound 0))).count = 2 := rfl",
                theorem: "theorem Opens.length",
                until: "private theorem typedHead",
            },
            Mutation {
                name: "capture-payload-in-projector",
                old: "(v.liftType 0).substituteValues (fun i => .var (i+1))",
                new: "(v.liftType 0).substituteValues (fun i => .var i)",
                witness: r#"example : infer (fun _ => none) [] [.unit]
    (expose (.bind .star (.body (.bound 0))) [.unit] (.var 0)) = none := rfl
"#,
                theorem: "theorem exposeTyped",
                until: "theorem projectPreserves",
            },
        ],
    },
    Module {
        file: "KioPrime/Opening.lean",
        namespace: "Kio.Prime.Nominal",
        cases: &[
            Mutation {
                name: "duplicate-type-application",
                old: "(head, u :: args)",
                new: "(head, u :: u :: args)",
                witness: "example : (peel (.tapp (.var 0) .unit)).2 = [.unit, .unit] := rfl",
                theorem: "theorem peelApplied",
                until: "theorem reassemble",
            },
            Mutation {
                name: "forget-witness-reversal",
                old: "some (args.take hidden).reverse",
                new: "some (args.take hidden)",
                witness: r#"example : collect (applyTypes (.var 0) [.unit, .bottom]) 2 2 =
    some [.bottom, .unit] := rfl"#,
                theorem: "theorem collected",
                until: "theorem focus",
            },
            Mutation {
                name: "premature-witness-collection",
                old: "if args.length = arity then",
                new: "if args.length ≤ arity then",
                witness: "example : collect (.tapp (.var 0) .unit) 2 1 = some [.unit] := rfl",
                theorem: "theorem collectAt",
                until: "theorem collected",
            },
            Mutation {
                name: "include-universal-in-hidden-list",
                old: "(spine.reverse.take arity).reverse",
                new: "spine.take arity",
                witness: "example : recover [.unit, .bottom] 1 = [.unit] := rfl",
                theorem: "theorem witnesses",
                until: "theorem constructorSuffix",
            },
            Mutation {
                name: "reverse-delivered-witnesses",
                old: "Term.app (applyTypes h us) v",
                new: "Term.app (applyTypes h us.reverse) v",
                witness: r#"example : delivered [.unit, .bottom] (.var 1) (.var 0) =
  .app (.tapp (.tapp (.var 0) .bottom) .unit) (.var 1) := rfl"#,
                theorem: "theorem opensExactly",
                until: "def pending",
            },
            Mutation {
                name: "replace-delivered-payload",
                old: "Term.app (applyTypes h us) v",
                new: "Term.app (applyTypes h us) (v.renameValue Nat.pred)",
                witness: r#"example : delivered [.unit] (.var 1) (.var 2) =
  .app (.tapp (.var 2) .unit) (.var 0) := rfl"#,
                theorem: "theorem opensExactly",
                until: "def pending",
            },
            Mutation {
                name: "drop-exposed-witness",
                old: "(expose p us v)",
                new: "(expose p us.tail v)",
                witness: r#"example : invoke (.bind .star (.body .unit)) [.unit] (.var 1) .unit (.var 0) =
  .app (.tapp (expose (.bind .star (.body .unit)) [] (.var 1)) .unit) (.var 0) := rfl"#,
                theorem: "theorem opensExactly",
                until: "def pending",
            },
        ],
    },
    Module {
        file: "KioPrime/Payloads.lean",
        namespace: "Kio.Prime.Normalization.Payloads",
        cases: &[
            Mutation {
                name: "payload-parameter-capture",
                old: "raiseBy n (args j)",
                new: "raiseBy 0 (args j)",
                witness: r#"example :
  let f : Field (fun _ : Unit => 0) (fun _ => none) Unit 1 0 := .param ()
  code (fun _ => .bound 0) f = .bound 0 := rfl"#,
                theorem: "theorem agrees ",
                until: "def hide ",
            },
            Mutation {
                name: "payload-member-drift",
                old: "application (.atom i)",
                new: "application (.atom (i+1))",
                witness: r#"example :
  let f : Field (fun _ : Unit => 0) (fun _ => some ()) Unit 0 0 :=
    .member 1 () rfl (fun i => Fin.elim0 i)
  code (fun _ => .unit) f = .atom 2 := rfl"#,
                theorem: "theorem agrees ",
                until: "def hide ",
            },
            Mutation {
                name: "payload-variance-direction",
                old: ".arrow (equation a l) (equation a r)",
                new: ".arrow (equation a r) (equation a l)",
                witness: r#"example :
  let f : Field (fun _ : Unit => 0) (fun _ => none) Bool 0 0 :=
    .arrow (.param true) (.param false)
  equation (fun _ => trivial) f = .arrow (.param false) (.param true) := rfl"#,
                theorem: "theorem agrees ",
                until: "def hide ",
            },
            Mutation {
                name: "payload-binder-kinds",
                old: "ks.foldr Nominal.Payload.bind",
                new: "ks.foldr (fun _ => Nominal.Payload.bind .star)",
                witness: r#"example : (hide [.constructor .star] .unit).scheme .unit =
  .all .star (.binary .arrow .unit .unit) := rfl"#,
                theorem: "theorem signature ",
                until: "structure Row ",
            },
        ],
    },
    Module {
        file: "KioPrime/PositivityRules.lean",
        namespace: "Kio.Prime.Positivity",
        cases: &[Mutation {
            name: "assume-unknown-covariant",
            old: "| .unknown => .inv",
            new: "| .unknown => .pos",
            witness: "example : check (positions []) .pos (.node (.argument .unknown) (.fixed 0) (.member 0)) = true := rfl",
            theorem: "theorem unknown_slot",
            until: "private theorem positions_mono",
        }],
    },
    Module {
        file: "KioPrime/Primitives.lean",
        namespace: "Kio.Prime.Normalization",
        cases: &[Mutation {
            name: "reverse-injection-handlers",
            old: "lam (lam (app (s.select (var 1) (var 0)",
            new: "lam (lam (app (s.select (var 0) (var 1)",
            witness: r#"example : inject .left unit = lam (lam (app (var 0) unit)) := rfl
end Primitive
"#,
            theorem: "theorem injection",
            until: "theorem dispatch",
        }],
    },
    Module {
        file: "KioPrime/Providers.lean",
        namespace: "Kio.Prime.Normalization.Modules.Providers",
        cases: &[
            Mutation {
                name: "wrong-provider-name",
                old: "r.name == (path, name)",
                new: "r.name == (path, name + 1)",
                witness: r#"example :
    let x : Row := ⟨([3],2), ⟨.all,7,0,false⟩, .unit⟩
    world [x] [3] 1 = some x.declaration := rfl"#,
                theorem: "theorem published ",
                until: "theorem grows ",
            },
            Mutation {
                name: "reverse-provider-block",
                old: "rows.map fun r => (r.declaration.identity, r.entry decode)",
                new: "(rows.map (fun r => r.declaration.identity)).zip (rows.reverse.map (Row.entry decode))",
                witness: r#"example :
    let x : Row := ⟨([3],2), ⟨.all,7,0,false⟩, .lam .unit (.var 0)⟩
    let y : Row := ⟨([3],3), ⟨.all,8,0,false⟩, .lam .unit .unit⟩
    let decode := fun (_ : Nat) => Ty.binary .arrow .unit .unit
    let entries := assemble [] [block decode [x,y]]
    accepts (fun _ => none) [] entries = true ∧
      available [] [block decode [x,y]] = [(8,decode 0), (7,decode 0)] ∧
      entries.map Entry.body = [y.body, x.body] := ⟨rfl, rfl, rfl⟩"#,
                theorem: "private theorem installed ",
                until: "theorem supplied ",
            },
        ],
    },
    Module {
        file: "KioPrime/Resumption.lean",
        namespace: "Kio.Prime.Host",
        cases: &[
            Mutation {
                name: "type-binder-hides-host",
                old: "| n, .tlam _ body | n, .tapp body _ => localOnly n body",
                new: r#"| n, .tlam _ body => localOnly (n+1) body
  | n, .tapp body _ => localOnly n body"#,
                witness: "example : localOnly 0 (.tlam .star (.var 0)) = true := rfl",
                theorem: "theorem trim ",
                until: "theorem localResult ",
            },
            Mutation {
                name: "skip-captured-host",
                old: "| n, .lam _ body => localOnly (n+1) body",
                new: "| _, .lam _ _ => true",
                witness: "example : localOnly 0 (.lam .unit (.var 1)) = true := rfl",
                theorem: "theorem trim ",
                until: "theorem localResult ",
            },
            Mutation {
                name: "omit-linked-substitution",
                old: "0 => d.body.substituteValues env",
                new: "0 => d.body",
                witness: r#"example :
    install (fun _ => .unit) ⟨.unit, .var 0⟩ 0 = .var 0 := rfl"#,
                theorem: "theorem installAll ",
                until: "def linked ",
            },
            Mutation {
                name: "shift-an-older-definition-twice",
                old: "i+1 => env i",
                new: "i+1 => env (i+1)",
                witness: "example : install Term.var ⟨.unit, .unit⟩ 1 = .var 1 := rfl",
                theorem: "theorem installAll ",
                until: "def linked ",
            },
            Mutation {
                name: "install-in-reverse",
                old: "ds.foldl install Term.var",
                new: "ds.reverse.foldl install Term.var",
                witness: r#"example :
    let op := Ty.binary .arrow .unit .unit
    let ports : Layout := [(10,op), (11,op)]
    let u : UnitPlan := ⟨ports, [(12,⟨op,.var 1⟩), (13,⟨op,.var 0⟩)]⟩
    let actual := linked ports [u] [(13,op)] (.app (.var 0) .unit)
    actual = .app (.var 0) .unit ∧
      infer (fun _ => none) [] (types ports) actual = some .unit := by
  constructor <;> rfl"#,
                theorem: "theorem eraseLinked ",
                until: "theorem freshClient ",
            },
            Mutation {
                name: "reverse-result-types",
                old: "answers.map (infer k [] ctx) = ts.map some",
                new: "answers.reverse.map (infer k [] ctx) = ts.map some",
                witness: r#"example :
    let pair := Ty.binary .product .unit .unit
    let ctx := [Ty.binary .arrow pair .unit, Ty.binary .arrow .unit pair]
    Responses (fun _ => none) ctx [(.var 1, .unit), (.var 0, .pair .unit .unit)]
      [.unit, .pair .unit .unit] := ⟨[_, .unit], rfl, rfl⟩"#,
                theorem: "theorem Responses.pair ",
                until: "theorem Responses.count ",
            },
            Mutation {
                name: "accept-a-reply-at-the-input-type",
                old: "Value r → HasType k [] imports r b",
                new: "Value r → HasType k [] imports r a",
                witness: r#"example :
    Exchange (fun _ => none) [.binary .arrow .unit .bottom] (.app (.var 0) .unit) .unit :=
  .answer (c := fun t => t) (a := .unit) (b := .bottom) .hole .item .unit (.var rfl) .unit .unit"#,
                theorem: "theorem maintained ",
                until: "inductive Endpoint ",
            },
        ],
    },
    Module {
        file: "KioPrime/Simulation.lean",
        namespace: "Kio.Prime.Normalization",
        cases: &[Mutation {
            name: "forget-type-stage",
            old: "def force (e : Expr) := app e (lam (var 0))",
            new: "def force (e : Expr) := e",
            witness: r#"example : erase (.tapp (.tlam .star .unit) .unit) =
    delay (lam (var 0)) := rfl
"#,
            theorem: "theorem simulation",
            until: "end Kio.Prime.Normalization",
        }],
    },
    Module {
        file: "KioPrime/Sums.lean",
        namespace: "Kio.Prime.Sums",
        cases: &[Mutation {
            name: "inactive-arm-result",
            old: "(product (arrow a c) (arrow b c))) c",
            new: "(product (arrow a c) (arrow b a))) c",
            witness: r#"example :
    let ctx := [eliminationScheme, sum .unit .bottom,
      arrow .unit .bottom, arrow .bottom .unit]
    infer (fun _ => none) [] ctx
      (eliminate (.var 0) .unit .bottom .bottom (.var 1) (.var 2) (.var 3)) = some .bottom := rfl
"#,
            theorem: "theorem elimination_iff",
            until: "theorem dispatch_preserves",
        }],
    },
    Module {
        file: "KioPrime/TypeReduction.lean",
        namespace: "Kio.Prime",
        cases: &[
            Mutation {
                name: "capture-type-beta-argument",
                old: "body.substituteType (slot + 1) (liftAt 0 arg)",
                new: "body.substituteType (slot + 1) arg",
                witness: r#"example :
    let body := Term.tlam .star (.lam (.bound 1) (.var 0))
    let captured := Ty.binary .arrow (.bound 0) (.bound 0)
    infer (fun _ => none) [.star] [] (body.substituteType 0 (.bound 0)) =
      some (.all .star captured) := rfl
"#,
                theorem: "theorem HasType.substituteType",
                until: "inductive TypeHeadStep",
            },
            Mutation {
                name: "ignore-type-beta-written-argument",
                old: ".tapp (f.substituteType slot arg) (substAt slot arg a)",
                new: ".tapp (f.substituteType slot arg) a",
                witness: r#"example :
    let identity := Term.tlam .star (.lam (.bound 0) (.var 0))
    let body := Term.tlam .star (.tapp identity (.bound 1))
    let stale := Ty.binary .arrow (.bound 1) (.bound 1)
    infer (fun _ => none) [.star] [] (body.substituteType 0 .unit) =
      some (.all .star stale) := rfl
"#,
                theorem: "theorem HasType.substituteType",
                until: "inductive TypeHeadStep",
            },
        ],
    },
    Module {
        file: "KioPrime/Types.lean",
        namespace: "Kio.Prime",
        cases: &[
            Mutation {
                name: "captured-index",
                old: "substAt (slot+1) (liftAt 0 arg) body",
                new: "substAt (slot+1) arg body",
                witness: "example : substAt 0 (.bound 0) (.all .star (.bound 1)) = .all .star (.bound 0) := rfl",
                theorem: "theorem subst_sound",
                until: "theorem subst_complete",
            },
            Mutation {
                name: "reversed-children",
                old: ".binary op (substAt slot arg l) (substAt slot arg r)",
                new: ".binary op (substAt slot arg r) (substAt slot arg l)",
                witness: "example : substAt 0 .unit (.binary .product (.atom 1) (.atom 2)) = .binary .product (.atom 2) (.atom 1) := rfl",
                theorem: "theorem subst_sound",
                until: "theorem subst_complete",
            },
        ],
    },
    Module {
        file: "KioPrime/Typing.lean",
        namespace: "Kio.Prime",
        cases: &[Mutation {
            name: "ignore-application-argument-kind",
            old: "if (← kindOf atoms kinds arg) = k then some (substAt 0 arg body) else none",
            new: "if (← kindOf atoms kinds arg) = k then some (substAt 0 arg body) else some (substAt 0 arg body)",
            witness: r#"example :
    let k := Kind.constructor .star
    let residual := Ty.all k (.binary .arrow (.binary .apply (.bound 0) .unit) .unit)
    infer (fun _ => none) [.star] [.all k residual] (.tapp (.var 0) (.bound 0)) = some residual := rfl
"#,
            theorem: "theorem infer_sound",
            until: "theorem infer_iff",
        }],
    },
    Module {
        file: "KioPrime/Unfolding.lean",
        namespace: "Kio.Prime.Normalization.Unfolding",
        cases: &[
            Mutation {
                name: "silent-definition-step",
                old: "def mark (e : Expr) := Normalization.force (delay e)",
                new: "def mark (e : Expr) := e",
                witness: "example : mark (var 0) = var 0 := rfl",
                theorem: "theorem unmark",
                until: "variable {c",
            },
            Mutation {
                name: "capture-prior-definition",
                old: "(cons value δ i).map (rename Nat.succ)",
                new: "cons value δ i",
                witness: "example : extendTable none (fun _ => some (var 0)) 1 = some (var 0) := rfl",
                theorem: "theorem enter",
                until: "theorem declare",
            },
            Mutation {
                name: "unfold-wrong-slot",
                old: "lookup : δ i = some e",
                new: "lookup : δ (i + 1) = some e",
                witness: r#"example : Reduce (cons none (fun _ => some Primitive.unit)) (var 0) Primitive.unit :=
  .lookup rfl
"#,
                theorem: "theorem simulate",
                until: "def definitions",
            },
            Mutation {
                name: "drop-previous-definition",
                old: "extendTable (some (erase d.body)) prev",
                new: "extendTable (some (erase d.body)) (fun i => prev (i+1))",
                witness: r#"example : definitions (cons (some Primitive.unit) (fun _ => none)) [⟨.unit, .unit⟩] 1 = none := rfl
"#,
                theorem: "theorem expansion_ok",
                until: "theorem normalizes",
            },
            Mutation {
                name: "host-unfolds-itself",
                old: "| .var _ => none",
                new: "| .var i => some (.var i)",
                witness: "example : imports var 0 = some (var 0) := rfl",
                theorem: "theorem ClosedImports.push",
                until: "theorem ClosedImports.initial",
            },
        ],
    },
    Module {
        file: "KioPrime/ValueReduction.lean",
        namespace: "Kio.Prime",
        cases: &[
            Mutation {
                name: "capture-term-type-variable",
                old: "body.substituteValues (fun i => (replace i).liftType 0)",
                new: "body.substituteValues replace",
                witness: r#"example :
    let body := Term.tlam .star (.var 0)
    let argument := Term.lam (.bound 0) (.var 0)
    let captured := Ty.binary .arrow (.bound 0) (.bound 0)
    infer (fun _ => none) [.star] [] (body.substituteValues (fun _ => argument)) =
      some (.all .star captured) := rfl
"#,
                theorem: "theorem HasType.substituteValues",
                until: "private def replaceHead",
            },
            Mutation {
                name: "capture-term-value-variable",
                old: "| i+1 => (replace i).renameValue Nat.succ",
                new: "| i+1 => replace i",
                witness: r#"example :
    let body := Term.lam .unit (.var 1)
    let captured := Ty.binary .arrow .unit .unit
    infer (fun _ => none) [] [.binary .product .unit .unit]
      (body.substituteValues (fun _ => Term.var 0)) = some captured := rfl
"#,
                theorem: "private theorem substitute_underValue",
                until: "theorem HasType.substituteValues",
            },
        ],
    },
    Module {
        file: "KioPrime/Variance.lean",
        namespace: "Kio.Prime.Positivity",
        cases: &[Mutation {
            name: "lose-double-reversal",
            old: r#"| .neg, .neg => .pos
  | _, _ => .inv"#,
            new: r#"| .neg, .neg => .neg
  | _, _ => .inv"#,
            witness: "example : compose .neg .neg = .neg := rfl",
            theorem: "theorem compose_iff",
            until: "theorem join_iff",
        }],
    },
];
