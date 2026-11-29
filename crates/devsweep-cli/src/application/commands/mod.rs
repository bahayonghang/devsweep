//! Frozen command-dispatch root.
//!
//! Downstream mode tasks fill these compiler-registered modules. Until a
//! handler is wired, dispatch fails explicitly and cannot fall through to one
//! of the removed legacy commands.

use clap::CommandFactory;
use clap_complete::Generator;

use super::{
    cli::{Cli, Command},
    output::{ApplicationError, classify_write_error},
};
use crate::i18n::{Locale, catalogue};

mod analyze;
mod clean;
mod doctor;
mod history;
mod optimize;
mod protect;
mod rules;
mod software;
mod status;

#[cfg(test)]
pub(super) fn lock_process_env() -> std::sync::MutexGuard<'static, ()> {
    use std::sync::Mutex;
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn dispatch(cli: &Cli, locale: Locale) -> Result<(), ApplicationError> {
    if let Some(Command::Completion { shell }) = &cli.command {
        let mut tree = Cli::command().bin_name("devsweep");
        tree.build();
        return clap_complete::Shell::from(*shell)
            .try_generate(&tree, &mut std::io::stdout().lock())
            .map_err(classify_write_error);
    }
    let command = cli
        .command_name()
        .expect("bare invocation is routed before command dispatch");
    if command == "doctor" {
        return doctor::run(cli, locale);
    }
    if command.starts_with("clean.") {
        return clean::run(cli, locale);
    }
    if command.starts_with("analyze.") {
        return analyze::run(cli, locale);
    }
    if command.starts_with("software.") {
        return software::run(cli, locale);
    }
    if command.starts_with("optimize.") {
        return optimize::run(cli, locale);
    }
    if command.starts_with("status.") {
        return status::run(cli, locale);
    }
    if command.starts_with("history.") {
        return history::run(cli, locale);
    }
    let message = catalogue(locale)
        .render("error.mode_unavailable", &[("command", command)], None)
        .map_err(|error| {
            ApplicationError::failed(
                "catalogue_render_failed",
                format!("failed to render unavailable-mode message: {error}"),
            )
        })?;
    Err(ApplicationError::unavailable(message))
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::application::cli::Cli;

    #[test]
    fn frozen_module_tree_is_compiler_registered() {
        let _ = analyze::Route;
        let _ = clean::Route;
        let _ = history::Route;
        let _ = optimize::Route;
        let _ = protect::Route;
        let _ = rules::Route;
        let _ = software::Route;
        let _ = status::Route;
        software::assert_leaf_routes_registered();
        let _ = software::run;
        let _ = status::run;
    }

    #[test]
    fn history_commands_reach_the_owned_handler() {
        let cli = Cli::try_parse_from(["devsweep", "history", "list", "--format", "json"])
            .expect("parses");
        match dispatch(&cli, Locale::En) {
            Ok(()) => {}
            Err(error) => assert_ne!(error.code, "mode_unavailable", "{}", error.code),
        }
    }

    #[test]
    fn status_commands_reach_the_owned_handler() {
        let cli = Cli::try_parse_from(["devsweep", "status", "snapshot", "--format", "json"])
            .expect("frozen command parses");
        match dispatch(&cli, Locale::En) {
            Ok(()) => {}
            Err(error) => assert!(
                error.exit == crate::application::output::ExitClass::Partial
                    || error.code == "broken_pipe",
                "{}",
                error.code
            ),
        }
    }

    #[test]
    fn optimize_commands_reach_the_owned_handler() {
        let temp = tempfile::TempDir::new().unwrap();
        let output = temp.path().join("plan.json");
        let cli = Cli::try_parse_from([
            "devsweep",
            "optimize",
            "plan",
            "--operation",
            "cmd.exe /c calc",
            "--output",
            output.to_str().unwrap(),
        ])
        .expect("frozen command parses");
        let error = dispatch(&cli, Locale::En).expect_err("hostile selection fails closed");
        assert_eq!(error.code, "invalid_optimize_selection");
    }

    #[test]
    fn software_commands_reach_the_owned_handler() {
        let cli = Cli::try_parse_from([
            "devsweep",
            "software",
            "plan",
            "--inventory",
            "missing-inventory.json",
            "--select",
            "software:v1:msix:missing",
            "--output",
            "unused-plan.json",
        ])
        .expect("frozen command parses");
        let error = dispatch(&cli, Locale::En).expect_err("missing inventory fails");
        assert_eq!(error.code, "inventory_read_failed");
    }
}
