use super::*;
use num_bigint::BigUint;
use std::io::{BufWriter, Write};

pub(super) fn check(w: &Workspace<'_>) -> Result {
    let src = w.source("pass/optimize.rs")?;
    let code = constant(&src, "const MATCH_FUSION_OUTER_BUDGET:")?
        + &definitions(
            &src,
            &[
                "fn can_fuse_matches(",
                "fn match_fusion(",
                "fn can_pick_with_leading_effects(",
                "fn pick_with_leading_effects(",
                "fn sequence_effects(",
            ],
        )?;
    w.compare("optimizer", "optimization", "rules.rs", &code, &[])?;
    let faults = w.source("normalization/structural_recursion.rs")?;
    let code = range(
        &faults,
        "#[derive(Debug)]\npub(super) struct EvalOperationState",
        "    pub(super) fn enter_structural_recur_helper(",
    )?
    .to_owned()
        + "}\n"
        + range(
            &faults,
            "pub(super) struct EvalOperationGuard<",
            "pub(super) struct StructuralRecurHelperGuard<",
        )?;
    w.compare("operations", "operations", "guards.rs", &code, &[])?;
    let core = w.source("normalization.rs")?;
    let reflection = w.source("normalization/execution/reflection.rs")?;
    let code = definitions(
        &core,
        &[
            "fn neutral_type_observation_is_known(",
            "fn reflected_type_carrier(",
            "fn reflection_runtime_args(",
            "fn projected_spine(",
            "pub(crate) fn projected_value(",
        ],
    )? + "mod reflection {\n    use super::*;\n"
        + &definitions(
            &reflection,
            &[
                "pub(super) struct TypeFold",
                "pub(super) fn type_fold_items(",
                "pub(super) fn primitive_type_fold_items(",
            ],
        )?
        + "}\n";
    w.compare("extraction", "extraction", "walk.rs", &code, SURFACE)?;
    let engine = w.source("normalization/execution.rs")?;
    let code = "mod reflection {\n    use super::*;\n".to_owned()
        + &definitions(
            &reflection,
            &[
                "pub(super) struct Fold<'code>",
                "pub(super) enum FoldItems",
                "impl FoldItems",
                "pub(super) struct TypeFold",
            ],
        )?
        + "}\nimpl<'code> Engine<'code> {\n"
        + section(&engine, "    fn type_fold(\n", "    fn direct(\n")?
        + r#"
    fn resume(&mut self, mut result: Value) -> (Value, Control<'code>) {
        let control = match self.frames.pop() {
"# + section(
        &engine,
        "                    Some(Frame::FoldRemainder) =>",
        "                    Some(Frame::LetValue(body)) =>",
    )? + r#"
            None => panic!("resumed an empty stack"),
        };
        (result, control)
    }
}
mod fault {
    use super::*;
    impl Engine<'_> {
"# + section(
        &faults,
        "    pub(super) fn record_operation_fault(",
        "    pub(super) fn operation_has_fault(",
    )? + "    }\n}\n";
    w.compare("fold", "fold", "engine.rs", &code, &[])?;
    numbers(w)
}

// Form exact halfway values in decimal and bracket each by one decimal
// unit. Never round a witness through the floating-point type under test.
fn numbers(w: &Workspace<'_>) -> Result {
    let mut out = BufWriter::new(fs::File::create(w.table("midpoints"))?);
    for (width, bias, frac) in [(32, 127_i32, 23), (64, 1023, 52)] {
        for field in 0..=2 * bias {
            let exponent = field.max(1) - bias - frac - 1;
            let places = (-exponent).max(0) as usize + 2;
            let scale =
                BigUint::from(5_u8).pow(places as u32) << (exponent + places as i32) as usize;
            for tail in [0_u64, 1, (1 << frac) - 1] {
                let lower = ((field as u64) << frac) + tail;
                let significand = tail + if field == 0 { 0 } else { 1 << frac };
                let mid = &scale * (2 * significand + 1);
                for (exact, bits) in [
                    (&mid - 1_u8, lower),
                    (mid.clone(), lower + (lower & 1)),
                    (&mid + 1_u8, lower + 1),
                ] {
                    let mut digits = format!("{exact:0width$}", width = places + 1);
                    digits.insert(digits.len() - places, '.');
                    writeln!(out, "{width} {digits} {bits}")?;
                    writeln!(out, "{width} -{digits} {}", bits | (1_u64 << (width - 1)))?;
                }
            }
        }
    }
    out.flush()?;
    let code = definitions(
        &w.source("numeric_literal.rs")?,
        &["pub(crate) fn float_decimal(", "fn scientific_decimal("],
    )?;
    w.compare("numbers", "midpoints", "numeric.rs", &code, &["-O"])
}
