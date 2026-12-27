//! Run the match renderers on symbolic subexpressions. Tokens describe
//! only the recursive calls, local environment and ready scrutinee.
//! The enclosing statements, traversal and lookup come from the compiler.
use std::collections::{HashMap, HashSet};

type Routed = usize;
type EmitError = ();
trait Witness {
    type Expr;
}
impl Witness for Routed {
    type Expr = String;
}
type Expr<P = Routed> = <P as Witness>::Expr;
type EnrichedArm = ast::EnrichedArm<Routed>;
#[derive(Clone)]
enum Type<P> {
    Sum { left: Box<Self>, right: Box<Self> },
    Payload(P),
}

mod ast {
    pub struct EnrichedArm<P> {
        pub param: String,
        pub body: super::Expr,
        pub body_index: std::marker::PhantomData<P>,
    }
}

impl Type<Routed> {
    fn witness(&self, name: &str) {
        assert!(matches!(self, Self::Payload(i) if name == format!("p{i}")));
    }
}

fn render(body: &str, locals: &[String]) -> String {
    if let [name] = locals {
        assert_eq!(name, &body.replace('x', "p"));
    } else {
        assert!(locals.is_empty() && body == "input");
    }
    body.to_owned()
}

#[derive(Default)]
struct Locals {
    values: Vec<String>,
}

#[derive(Default)]
struct Js {
    locals: Locals,
}
type ExprLowerCtx<'a, 'b> = Js;
impl Js {
    fn lower_expr(&mut self, e: &Expr, out: &mut String) -> Result<(), ()> {
        out.push_str(&render(e, &self.locals.values));
        Ok(())
    }
}

#[derive(Default)]
struct Recon(HashMap<String, Type<Routed>>);
impl Recon {
    fn bind(&mut self, n: &str, t: Type<Routed>) -> Option<Type<Routed>> {
        t.witness(n);
        self.0.insert(n.into(), t)
    }
    fn restore(&mut self, n: &str, t: Option<Type<Routed>>) {
        self.0.remove(n).unwrap();
        if let Some(old) = t {
            self.0.insert(n.into(), old);
        }
    }
}

type Effect = ();
type GoDestination<'a> = ();
#[derive(Default)]
struct GoBlock(Vec<String>);
impl GoBlock {
    fn line(&mut self, text: impl Into<String>) {
        self.0.push(text.into());
    }
    fn open(&mut self, text: String) {
        self.line(text + " {");
    }
    fn close(&mut self) {
        self.line("}");
    }
    fn indent(&mut self) {}
    fn dedent(&mut self) {}
}

#[derive(Default)]
struct RustContext {
    local_types: HashMap<String, Type<Routed>>,
    free_locals: std::collections::BTreeSet<String>,
}

impl RustContext {
    fn crate_root(&self) -> &'static str {
        "crate"
    }

    fn emit_expr(&mut self, e: &Expr) -> Result<String, EmitError> {
        assert!(self.free_locals.is_empty());
        if e == "input" {
            assert!(self.local_types.is_empty());
        } else {
            let name = e.replace('x', "p");
            assert_eq!(self.local_types.len(), 1);
            self.local_types[&name].witness(&name);
            self.local_value(&name);
            assert!(self.free_locals.contains(&name));
        }
        Ok(e.clone())
    }
}

#[derive(Default)]
struct Context {
    locals: Vec<String>,
    uses: BodyUses,
    local_types: HashMap<String, Type<Routed>>,
    recon: Recon,
    ranked: bool,
}
impl Context {
    fn emit_expr(&mut self, e: &Expr) -> Result<String, ()> {
        if let Some(name) = self.locals.last() {
            self.local_types[name].witness(name);
        }
        Ok(render(e, &self.locals))
    }
    fn crate_root(&self) -> &'static str {
        "crate"
    }
    fn take_projection_aliases(&mut self, _: &str) {}
    fn restore_projection_aliases(&mut self, _: ()) {}
    fn render_rank_n_type(&self, _: &Type<Routed>) -> Result<Option<String>, ()> {
        Ok(self.ranked.then(|| "Rank".into()))
    }
    fn emit(&mut self, e: &Expr, _: Effect) -> Result<String, ()> {
        let name = e.replace('x', "p");
        self.recon.0[&name].witness(&name);
        assert!(self.uses.values.is_empty());
        assert_eq!(self.value_reference(&name), format!("k_{name}"));
        Ok(render(e, &self.locals))
    }
    fn emit_value(&mut self, e: &Expr, _: &mut GoBlock) -> Result<String, ()> {
        Ok(render(e, &self.locals))
    }
    fn fresh_name(&self, n: &str) -> String {
        format!("_{n}")
    }
    fn bind_local(&mut self, n: &str) -> String {
        self.locals.push(n.into());
        n.into()
    }
    fn emit_into(&mut self, e: &Expr, _: GoDestination, out: &mut GoBlock) -> Result<(), ()> {
        out.line(render(e, &self.locals));
        Ok(())
    }
    fn clean(&self) {
        assert!(self.locals.is_empty() && self.recon.0.is_empty() && self.local_types.is_empty());
        assert!(self.uses.values.is_empty() && self.uses.types.borrow().is_empty());
    }
}

mod wire {
    use super::*;
    use std::cell::RefCell;
    #[derive(Default)]
    struct Scope(RefCell<Vec<String>>);
    impl Scope {
        fn with_value(
            &self,
            n: &str,
            t: Option<Type<Routed>>,
            f: impl FnOnce() -> RuntimeExpr,
        ) -> RuntimeExpr {
            t.unwrap().witness(n);
            self.0.borrow_mut().push(n.into());
            let out = f();
            self.0.borrow_mut().pop();
            out
        }
    }
    struct Types;
    impl Types {
        fn canonical(&self, t: &Type<Routed>) -> Type<Routed> {
            t.clone()
        }
    }
    enum RuntimeExpr {
        Token(String),
        EnrichedMatch {
            scrutinee: Box<Self>,
            arms: Vec<RuntimeArm>,
        },
    }
    impl RuntimeExpr {
        fn token(self) -> String {
            let Self::Token(s) = self else {
                panic!("expected leaf")
            };
            s
        }
    }
    include!("wire.rs");
    pub fn vector(s: &Expr, arms: &[EnrichedArm], t: &Type<Routed>) -> String {
        let scope = Scope::default();
        let RuntimeExpr::EnrichedMatch { scrutinee, arms } = emit(s, arms, t, &scope) else {
            panic!("expected a match")
        };
        assert_eq!(scrutinee.token(), "input");
        assert!(scope.0.borrow().is_empty());
        arms.into_iter()
            .map(|r| format!("{}={}", r.param, r.body.token()))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

include!("renderers.rs");

fn main() {
    for n in 2..=33 {
        let s = "input".to_owned();
        let mut ty = Type::Payload(n);
        for i in (1..n).rev() {
            ty = Type::Sum {
                left: Box::new(Type::Payload(i)),
                right: Box::new(ty),
            };
        }
        let arms = (1..=n)
            .map(|i| EnrichedArm {
                param: format!("p{i}"),
                body: format!("x{i}"),
                body_index: std::marker::PhantomData,
            })
            .collect::<Vec<_>>();
        let mut js = Js::default();
        let mut out = String::new();
        lower_enriched_match(
            MatchEmit {
                scrutinee: &s,
                arms: &arms,
            },
            &mut js,
            &mut out,
        )
        .unwrap();
        assert!(js.locals.values.is_empty());
        println!("{n} js {out}");
        let mut c = Context::default();
        let mut g = GoBlock::default();
        c.emit_go(&s, &arms, (), &mut g).unwrap();
        c.clean();
        println!("{n} go {}", g.0.join(" "));
        let mut rust = RustContext::default();
        println!("{n} rs {}", rust.emit_match(&s, &arms, &ty).unwrap());
        assert!(rust.local_types.is_empty() && rust.free_locals.is_empty());
        println!("{n} sw {}", c.emit_sw(&s, &arms, &ty).unwrap());
        c.clean();
        for (language, ranked) in [("hs", false), ("rank", true)] {
            c.ranked = ranked;
            println!("{n} {language} {}", c.emit_hs(&s, &arms, &ty, ()).unwrap());
            c.clean();
        }
        println!("{n} wire {}", wire::vector(&s, &arms, &ty));
    }
}
