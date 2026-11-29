#![warn(unreachable_pub)]

//! Command-line and terminal user interfaces for devsweep.

use devsweep_core::{execution, inventory, model, plan, process, rules, scan};

mod application;
mod i18n;
mod tui;

/// Runs the command-line application using process arguments.
pub fn run() -> anyhow::Result<()> {
    run_with_args(std::env::args_os().collect())
}

/// Runs the same CLI dispatcher with an explicit argument vector, including argv[0].
pub fn run_with_args(args: Vec<std::ffi::OsString>) -> anyhow::Result<()> {
    application::run(args)
}
