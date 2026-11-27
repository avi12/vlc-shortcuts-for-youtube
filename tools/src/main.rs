//! Developer tooling of the extension: the shared dev server (ext-dev-server) plus this project's
//! checks.

mod lint;

use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "devtool", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Builds the extension, sideloads it into an isolated browser and hot swaps every rebuild
    /// into the open `YouTube` pages.
    Dev(devtool::DevArgs),
    /// Runs every check side by side.
    Lint,
    /// Runs type-aware oxlint, passing the arguments on.
    Oxlint {
        /// Flags and files for oxlint.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Packs the Chrome production build into a signed `.crx`.
    Crx,
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let outcome = match Cli::parse().command {
        Command::Dev(args) => Box::pin(devtool::run_dev(args)).await,
        Command::Lint => lint::run_all().await,
        Command::Oxlint { args } => lint::run_oxlint(args).await,
        Command::Crx => devtool::crx::run().await,
    };
    match outcome {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            devtool::log_event(&format!("Fatal: {error}"));
            std::process::ExitCode::FAILURE
        }
    }
}
