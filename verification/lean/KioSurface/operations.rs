//! Each value stands for a distinct returned value or recorded error.
use std::collections::HashMap;
use std::sync::Mutex;
use std::thread::{self, ThreadId};

mod evaluator {
    use super::*;

    type Value = u8;

    #[derive(Default)]
    pub(super) struct EvalCtx<'m> {
        pub(super) operations: Mutex<HashMap<ThreadId, EvalOperationState>>,
        marker: std::marker::PhantomData<&'m ()>,
    }

    include!("guards.rs");
}

use evaluator::EvalCtx;

fn observe(ctx: &EvalCtx<'_>, mut n: usize, checked: bool) -> String {
    let mut stack = Vec::new();
    let mut row = String::new();
    for _ in 0..6 {
        let digit = (n % 5) as u8;
        n /= 5;
        let mut reported = 0;
        match digit {
            0 => stack.push(ctx.enter_eval_operation()),
            1 | 2 => ctx.record_operation_fault(&digit),
            3 => {
                if let Some(guard) = stack.pop() {
                    reported = if checked {
                        match guard.finish_checked(0) {
                            Ok(0) => 0,
                            Ok(other) => panic!("unexpected result {other}"),
                            Err(f) => f,
                        }
                    } else {
                        guard.finish(0)
                    };
                }
            }
            _ => drop(stack.pop()),
        }
        row.push(char::from(b'0' + reported));
    }
    let (depth, first) = {
        let states = ctx.operations.lock().unwrap();
        match states.get(&thread::current().id()) {
            Some(s) => (s.depth, s.first_fault.unwrap_or(0)),
            None => (0, 0),
        }
    };
    let active = stack.len();
    let recorded = ctx.operation_has_fault();
    while let Some(guard) = stack.pop() {
        drop(guard);
    }
    assert_eq!(depth, active);
    assert_eq!(recorded, first != 0);
    assert!(ctx.operations.lock().unwrap().is_empty());
    format!("{row} {depth} {first}")
}

fn main() {
    let ctx = EvalCtx::default();
    let mut rows = std::io::stdin().lines();
    for n in 0..15625 {
        let row = rows.next().unwrap().unwrap();
        for checked in [false, true] {
            assert_eq!(
                observe(&ctx, n, checked),
                row,
                "trace {n}, checked={checked}"
            );
        }
    }
    assert!(rows.next().is_none());

    // Keep the outer operation live while the other thread finishes.
    // Join establishes the order independently of the OS scheduler.
    let outer = ctx.enter_eval_operation();
    ctx.record_operation_fault(&1);
    thread::scope(|s| {
        s.spawn(|| {
            let inner = ctx.enter_eval_operation();
            assert!(!ctx.operation_has_fault());
            ctx.record_operation_fault(&2);
            assert_eq!(inner.finish_checked(0), Err(2));
        })
        .join()
        .unwrap();
    });
    assert_eq!(outer.finish(0), 1);
    assert!(ctx.operations.lock().unwrap().is_empty());
}
