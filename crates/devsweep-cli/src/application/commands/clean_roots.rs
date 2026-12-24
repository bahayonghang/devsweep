use std::path::PathBuf;

use devsweep_core::scan_preferences::{
    ScanRootEdit, load_scan_roots, load_scan_roots_at, observe_saved_root, scan_roots_path,
    uncovered_root_suggestions, update_scan_roots_at,
};

use super::{
    ApplicationError, CleanScanCommand, CleanScope, Cli, ExitClass, Locale, ResultFormat,
    human_message, write_envelope, write_human,
};
use crate::application::{cli::PathListCommand, output::preflight_action_output};
use crate::i18n::sanitize_terminal_data;

fn store_error(locale: Locale, error: anyhow::Error) -> ApplicationError {
    ApplicationError::new(
        ExitClass::Unavailable,
        "scan_roots_unavailable",
        format!(
            "{} ({error:#})",
            human_message(locale, "clean.roots.error.store")
        ),
    )
}

pub(super) fn effective_roots(
    command: &CleanScanCommand,
    locale: Locale,
) -> Result<Vec<PathBuf>, ApplicationError> {
    if !command.saved_roots {
        return Ok(command.roots.clone());
    }
    let roots = load_scan_roots().map_err(|error| store_error(locale, error))?;
    if roots.is_empty() && command.scope != CleanScope::Global {
        return Err(ApplicationError::usage(
            "no_saved_roots",
            human_message(locale, "clean.roots.error.empty"),
        ));
    }
    if command.rescan_target.is_some() && roots.len() != 1 {
        return Err(ApplicationError::usage(
            "rescan_root_count",
            human_message(locale, "clean.roots.error.rescan"),
        ));
    }
    Ok(roots)
}

pub(super) fn run(
    cli: &Cli,
    locale: Locale,
    command: &PathListCommand,
) -> Result<(), ApplicationError> {
    let path = scan_roots_path().map_err(|error| store_error(locale, error))?;
    let edit = match command {
        PathListCommand::List(_) => None,
        PathListCommand::Add(args) => Some(ScanRootEdit::Add(&args.path)),
        PathListCommand::Remove(args) => Some(ScanRootEdit::Remove(&args.path)),
    };
    let roots = if let Some(edit) = edit {
        edit.validate_at(&path)
            .map_err(|error| store_error(locale, error))?;
        preflight_action_output(cli)?;
        update_scan_roots_at(&path, edit)
    } else {
        load_scan_roots_at(&path)
    }
    .map_err(|error| store_error(locale, error))?;
    let observations = roots
        .iter()
        .map(|root| observe_saved_root(root))
        .collect::<Vec<_>>();
    let suggestions = uncovered_root_suggestions(&roots);
    if cli.result_format() != ResultFormat::Human {
        return write_envelope(
            cli,
            cli.command_name().unwrap_or("clean.roots"),
            "succeeded",
            serde_json::json!({ "roots": observations, "suggestions": suggestions }),
        );
    }
    let tr = |key| human_message(locale, key);
    let state = |value| {
        tr(match value {
            Some(true) => "clean.roots.yes",
            Some(false) => "clean.roots.no",
            None => "clean.roots.unknown",
        })
    };
    let mut lines = vec![tr("clean.roots.heading")];
    for row in observations {
        lines.push(format!(
            "{}  {}={}  {}={}  {}={}",
            sanitize_terminal_data(&row.path.to_string_lossy()),
            tr("clean.roots.exists"),
            state(row.exists),
            tr("clean.roots.readable"),
            state(row.readable),
            tr("clean.roots.reparse"),
            state(row.reparse_point)
        ));
    }
    if !suggestions.is_empty() {
        lines.push(tr("clean.roots.suggestions"));
        lines.extend(
            suggestions
                .iter()
                .map(|path| sanitize_terminal_data(&path.to_string_lossy())),
        );
    }
    write_human(cli, &lines.join("\n"))
}
