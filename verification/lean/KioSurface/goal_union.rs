//! Two nested owners, each with two live slots. Only open representatives
//! are joined. The adapter supplies identity, ancestry and lookup.
use std::{collections::BTreeMap, io::BufRead};

include!("solver.rs");

type TypeGoalOwner = u8;
type Span = u8;
type Error = ();
type GoalBinding = TypeGoalRef;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct TypeGoalRef(u8);

impl TypeGoalRef {
    fn owner(self) -> TypeGoalOwner {
        self.0 / 2
    }
    fn slot(self) -> u8 {
        self.0 % 2
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct GoalPolicyMeet {
    policy: GoalSolutionPolicy,
    span: Span,
}

#[derive(Default)]
struct EquationUndo {
    writes: BTreeMap<TypeGoalRef, Option<GoalBinding>>,
    policy_meets: BTreeMap<TypeGoalRef, Option<GoalPolicyMeet>>,
}

#[derive(Default)]
struct GoalDelta {
    equation_undo: Option<EquationUndo>,
    writes: BTreeMap<TypeGoalRef, GoalBinding>,
    policy_meets: BTreeMap<TypeGoalRef, GoalPolicyMeet>,
}

struct Store(u8);

impl Store {
    fn goal_state(&self, g: TypeGoalRef, _: Span) -> Result<(), Error> {
        assert!(g.0 < 4);
        Ok(())
    }

    fn require_goal_usable_in_delta(
        &self,
        _: &GoalDelta,
        g: TypeGoalRef,
        span: Span,
    ) -> Result<(), Error> {
        self.goal_state(g, span)
    }

    fn is_ancestor_or_same(&self, a: u8, b: u8, _: Span) -> Result<bool, Error> {
        Ok(a <= b)
    }
    fn is_strict_ancestor(&self, a: u8, b: u8, _: Span) -> Result<bool, Error> {
        Ok(a < b)
    }

    fn effective_solution_policy(
        &self,
        g: TypeGoalRef,
        d: Option<&GoalDelta>,
        _: Span,
    ) -> Result<GoalSolutionPolicy, Error> {
        let policy = if self.0 & (1 << g.0) != 0 {
            GoalSolutionPolicy::Monotype
        } else {
            GoalSolutionPolicy::PolytypeAllowed
        };
        Ok(d.and_then(|d| d.policy_meets.get(&g))
            .map_or(policy, |p| policy.meet(p.policy)))
    }

    fn snapshot(&self, d: &GoalDelta) -> String {
        (0..4)
            .map(|i| {
                let goal = root(d, i);
                let policy = self.effective_solution_policy(goal, Some(d), 0).unwrap();
                char::from(b'0' + goal.0 + 4 * u8::from(policy == GoalSolutionPolicy::Monotype))
            })
            .collect()
    }

    fn join(&self, d: &mut GoalDelta, pair: usize, span: Span) {
        let a = root(d, (pair % 4) as u8);
        let b = root(d, (pair / 4 % 4) as u8);
        if a == b {
            return;
        }
        self.meet_goal_policies(d, a, b, span).unwrap();
        let (key, value) = self.orient_goal_pair(a, b, 1, span).unwrap();
        d.write_solution(key, value);
    }
}

fn root(d: &GoalDelta, n: u8) -> TypeGoalRef {
    let mut goal = TypeGoalRef(n);
    for _ in 0..4 {
        match d.writes.get(&goal) {
            Some(next) => goal = *next,
            None => return goal,
        }
    }
    panic!("cycle in the goal bindings");
}

fn main() {
    let mut count = 0;
    for line in std::io::stdin().lock().lines() {
        let row = line.unwrap();
        let mut parts = row.split_whitespace();
        let word = parts.next().unwrap().parse::<usize>().unwrap();
        let mask = parts.next().unwrap().parse::<u8>().unwrap();
        let answer = parts.next().unwrap();
        assert_eq!((word, mask), (count / 16, (count % 16) as u8));
        let s = Store(mask);
        let mut d = GoalDelta::default();
        d.begin_equation();
        s.join(&mut d, word, 0);
        d.finish_equation(true);
        let before = (d.writes.clone(), d.policy_meets.clone());
        for success in [false, true] {
            d.begin_equation();
            s.join(&mut d, word / 16, 1);
            s.join(&mut d, word / 256, 2);
            assert_eq!(s.snapshot(&d), answer, "{row}");
            d.finish_equation(success);
            if !success {
                assert_eq!((&d.writes, &d.policy_meets), (&before.0, &before.1));
            }
        }
        assert_eq!(s.snapshot(&d), answer);
        count += 1;
    }
    assert_eq!(count, 65536);
    println!("Lean and Rust agree on {count} goal unions with rollback and retry");
}
