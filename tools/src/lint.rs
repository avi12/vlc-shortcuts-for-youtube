//! `devtool lint` and `devtool oxlint`: the project's checks, and type-aware oxlint.

use std::io::Write;
use std::time::Instant;

use tokio::task::JoinSet;

use crate::error::{Error, Result};
use crate::process::Invocation;

/// The package scripts `lint` runs, side by side.
const STEPS: [&str; 5] = [
    "lint:oxlint",
    "lint:stylelint",
    "typecheck",
    "fallow",
    "lint:rust",
];
const BUN_COMMAND: &str = "bun";
const OXLINT_SCRIPT: &str = "node_modules/oxlint/bin/oxlint";
/// Type-aware oxlint runs the linter this names, and tsrs's `tsrs-lint` answers that protocol with
/// its Rust port of the type-aware rules.
const TYPE_AWARE_LINTER_VARIABLE: &str = "OXLINT_TSGOLINT_PATH";
const TYPE_AWARE_LINTER: &str = if cfg!(windows) {
    "node_modules/.bin/tsrs-lint.exe"
} else {
    "node_modules/.bin/tsrs-lint"
};

struct StepReport {
    name: &'static str,
    is_passing: bool,
}

/// Runs one step and prints its output whole when it ends, so the lines of two never interleave.
async fn report_step(name: &'static str) -> Result<StepReport> {
    let started = Instant::now();
    let (is_passing, output) = Invocation::new(BUN_COMMAND)
        .args(["run", name])
        .capture_all()
        .await?;
    let verdict = if is_passing { "passed" } else { "FAILED" };
    let seconds = started.elapsed().as_secs();
    writeln!(
        std::io::stdout().lock(),
        "\n==> {name}: {verdict} in {seconds} s\n{output}"
    )?;
    Ok(StepReport { name, is_passing })
}

/// Every check, whether or not another failed, so a single run lists everything to fix.
pub(crate) async fn run_all() -> Result<()> {
    let mut steps: JoinSet<Result<StepReport>> = STEPS.into_iter().map(report_step).collect();
    let mut failed = Vec::new();
    while let Some(joined) = steps.join_next().await {
        let report = joined.map_err(|error| Error::Lint(error.to_string()))??;
        if !report.is_passing {
            failed.push(report.name);
        }
    }
    if !failed.is_empty() {
        return Err(Error::Lint(format!("failed steps: {}", failed.join(", "))));
    }
    writeln!(std::io::stdout().lock(), "\nlint: every step passed")?;
    Ok(())
}

/// Type-aware oxlint with `args`, so `--fix` and file paths work; returns whether it passed.
pub(crate) async fn run_oxlint(args: Vec<String>) -> Result<()> {
    let project_root = std::env::current_dir()?;
    let code = Invocation::new(BUN_COMMAND)
        .args([OXLINT_SCRIPT, "--type-aware"])
        .args(args)
        .env(
            TYPE_AWARE_LINTER_VARIABLE,
            project_root.join(TYPE_AWARE_LINTER),
        )
        .run_inherited()
        .await?;
    if code == Some(0) {
        return Ok(());
    }
    Err(Error::Lint("oxlint found problems".to_owned()))
}
