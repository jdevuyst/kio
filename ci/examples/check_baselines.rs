//! Check the full compiler inventory independently of the installed backend pool.
use kio_ci::{
    plan::{Endpoints, witness},
    toolchain::CATALOG,
};
use std::{env, process::Command};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let compiler = env::args_os()
        .nth(1)
        .ok_or("expected a compiler executable")?;
    let output = Command::new(compiler)
        .args(["debug", "baselines"])
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "debug baselines failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    CATALOG.check_compiler(std::str::from_utf8(&output.stdout)?)?;
    for witness in witness::catalog(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap(),
    )? {
        for pin in witness.pins(Endpoints::Both) {
            println!(
                "baseline-compatibility: backend={} baseline={} environment={} witness={}/{} driver={}",
                pin.host, witness.generation.name, pin.id, pin.host, witness.case, witness.driver
            );
        }
    }
    Ok(())
}
