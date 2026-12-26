#![allow(dead_code)]

use std::{
    fs::OpenOptions,
    io::{self, Write},
    path::{Path, PathBuf},
};

use devsweep_core::filesystem::ProposedFile;

use super::cli::{
    AnalyzeCommand, CleanCommand, Cli, Command, OptimizeCommand, PathListCommand, SoftwareCommand,
    SoftwareLeftoversCommand, SoftwareStartupCommand, SoftwareUpdatesCommand, StatusCommand,
    StatusKeepAwakeCommand, StatusProcessCommand,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub(super) enum ExitClass {
    Success = 0,
    Usage = 2,
    InvalidAuthority = 3,
    Unavailable = 4,
    Partial = 5,
    Failed = 6,
    CanceledBeforeDispatch = 130,
}

impl ExitClass {
    pub(super) const fn code(self) -> i32 {
        self as i32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ErrorDelivery {
    CommandFormat,
    Stderr,
    AlreadyEmitted,
}

#[derive(Debug)]
pub(super) struct ApplicationError {
    pub(super) exit: ExitClass,
    pub(super) code: &'static str,
    pub(super) message: String,
    pub(super) delivery: ErrorDelivery,
}

impl ApplicationError {
    pub(super) fn new(exit: ExitClass, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            exit,
            code,
            message: message.into(),
            delivery: ErrorDelivery::CommandFormat,
        }
    }

    pub(super) fn after_output(
        exit: ExitClass,
        code: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            exit,
            code,
            message: message.into(),
            delivery: ErrorDelivery::AlreadyEmitted,
        }
    }

    // Never try to send a second document through a failed result channel.
    fn sink(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            delivery: ErrorDelivery::Stderr,
            ..Self::failed(code, message)
        }
    }

    pub(super) fn usage(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(ExitClass::Usage, code, message)
    }

    pub(super) fn unavailable(message: impl Into<String>) -> Self {
        Self::new(ExitClass::Unavailable, "mode_unavailable", message)
    }

    pub(super) fn failed(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(ExitClass::Failed, code, message)
    }
}

pub(super) fn from_domain_code(code: &'static str, message: impl Into<String>) -> ApplicationError {
    let exit = match code {
        "output_open_failed" => return ApplicationError::sink(code, message),
        "confirmation_required"
        | "unsupported_plan_version"
        | "unsupported_snapshot_version"
        | "invalid_plan"
        | "invalid_snapshot"
        | "empty_selection"
        | "duplicate_selection"
        | "duplicate_node_id"
        | "snapshot_limit_exceeded"
        | "snapshot_root_mismatch"
        | "path_outside_root"
        | "incomplete_observation" => ExitClass::Usage,
        "unknown_entry"
        | "unknown_selection"
        | "stale_confirmation"
        | "startup_entry_changed"
        | "startup_state_changed"
        | "changed_since_snapshot"
        | "candidate_changed"
        | "digest_mismatch"
        | "stale_candidate"
        | "invalid_identity"
        | "uninstall_not_succeeded"
        | "ambiguous_package"
        | "version_changed"
        | "provider_changed"
        | "previous_update_unknown"
        | "package_not_found"
        | "residue_changed" => ExitClass::InvalidAuthority,
        "requires_administrator"
        | "unsupported_platform"
        | "startup_source_unavailable"
        | "startup_identity_unavailable"
        | "identity_unavailable"
        | "audit_unavailable"
        | "protection_unavailable"
        | "reveal_unavailable"
        | "unsupported_source"
        | "network_unavailable"
        | "protected" => ExitClass::Unavailable,
        "canceled" => ExitClass::CanceledBeforeDispatch,
        _ => ExitClass::Failed,
    };
    ApplicationError::new(exit, code, message)
}

/// Scope faults to the calling test thread. Native pipe tests use the binary
/// unchanged; this also exercises failures that are not portable to induce.
#[cfg(test)]
pub(super) mod test_channel {
    use std::{cell::Cell, io};

    #[derive(Clone, Copy, PartialEq)]
    pub(crate) enum Fault {
        ClosedBeforeDispatch,
        ClosedOnWrite,
        Write,
        Sync,
    }

    thread_local! {
        static FAULT: Cell<Option<Fault>> = const { Cell::new(None) };
    }

    pub(crate) fn with<T>(fault: Fault, run: impl FnOnce() -> T) -> T {
        struct Scope(Option<Fault>);
        impl Drop for Scope {
            fn drop(&mut self) {
                FAULT.set(self.0);
            }
        }
        let _scope = Scope(FAULT.replace(Some(fault)));
        run()
    }

    pub(super) fn closed() -> bool {
        FAULT.get() == Some(Fault::ClosedBeforeDispatch)
    }

    pub(super) fn check(stage: Fault) -> io::Result<()> {
        match FAULT.get() {
            Some(Fault::ClosedOnWrite) if stage == Fault::Write => {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            Some(fault) if fault == stage => Err(io::Error::other("fixture media failure")),
            _ => Ok(()),
        }
    }
}

/// Check the selected channel without reserving a file or emitting bytes.
/// The eventual create_new is still authoritative if the destination changes.
pub(super) fn preflight_action_output(cli: &Cli) -> Result<Option<ProposedFile>, ApplicationError> {
    preflight_action_files(cli, |_| false)
}

fn preflight_error(
    cli: &Cli,
    code: &'static str,
    key: &str,
    values: &[(&str, &str)],
) -> ApplicationError {
    use crate::i18n::{Locale, catalogue, resolve_locale, windows_user_locale};

    let locale = if cli.result_format() == ResultFormat::Human {
        resolve_locale(cli.explicit_locale(), windows_user_locale().as_deref())
    } else {
        Locale::En
    };
    let message = catalogue(locale)
        .render(key, values, None)
        .unwrap_or_else(|error| error.to_string());
    ApplicationError::sink(code, message)
}

fn inspect_channel(cli: &Cli, path: Option<&Path>) -> Result<(), ApplicationError> {
    let Some(path) = path else {
        let closed = stdout_pipe_is_closed();
        #[cfg(test)]
        let closed = closed || test_channel::closed();
        return if closed {
            Err(ApplicationError {
                exit: ExitClass::Success,
                ..preflight_error(cli, "broken_pipe", "output.v1.pipe_closed", &[])
            })
        } else {
            Ok(())
        };
    };
    let inspection_error = |error: io::Error| {
        preflight_error(
            cli,
            "output_open_failed",
            "output.v1.inspect_failed",
            &[
                ("path", &path.to_string_lossy()),
                ("detail", &error.to_string()),
            ],
        )
    };
    // create_new rejects even a dangling symlink at the destination.
    match path.symlink_metadata() {
        Ok(_) if cli.result_format() == ResultFormat::Human => {
            return Err(preflight_error(
                cli,
                "output_exists",
                "error.output_exists",
                &[("path", &path.to_string_lossy())],
            ));
        }
        Ok(_) => return Err(output_exists(path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(inspection_error(error)),
    }
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    // Path::file_name normalizes away trailing separators and "/.".
    if path.file_name().is_none_or(|name| {
        !path
            .as_os_str()
            .as_encoded_bytes()
            .ends_with(name.as_encoded_bytes())
    }) || !parent.metadata().map_err(inspection_error)?.is_dir()
    {
        return Err(preflight_error(
            cli,
            "output_open_failed",
            "output.v1.invalid_path",
            &[("path", &path.to_string_lossy())],
        ));
    }
    Ok(())
}

pub(super) fn action_output_conflict(cli: &Cli, path: &Path) -> ApplicationError {
    preflight_error(
        cli,
        "output_open_failed",
        "output.v1.conflict",
        &[("path", &path.to_string_lossy())],
    )
}

pub(super) fn preflight_action_files(
    cli: &Cli,
    plan_requires: impl FnOnce(&ProposedFile) -> bool,
) -> Result<Option<ProposedFile>, ApplicationError> {
    let output = cli.output_path();
    inspect_channel(cli, output)?;
    if let Some(path) = output {
        let proposed = ProposedFile::new(path).map_err(|error| {
            preflight_error(
                cli,
                "output_open_failed",
                "output.v1.resolve_failed",
                &[
                    ("path", &path.to_string_lossy()),
                    ("detail", &error.to_string()),
                ],
            )
        })?;
        if action_requires(cli, &proposed) || plan_requires(&proposed) {
            return Err(action_output_conflict(cli, path));
        }
        return Ok(Some(proposed));
    }
    Ok(None)
}

fn audit_conflict(output: &ProposedFile, journal: &Path) -> bool {
    output.conflicts_with(journal) || output.conflicts_with(&journal.with_extension("lock"))
}

// Only destinations known from the command itself. Plan-dependent files are
// checked after decoding, without repeating a live preview or granting authority.
fn action_requires(cli: &Cli, output: &ProposedFile) -> bool {
    let explicit =
        |path: &Path| std::path::absolute(path).is_ok_and(|path| output.conflicts_with(&path));
    let software = |support: bool| {
        devsweep_core::software::software_audit_v1_path().is_ok_and(|mut journal| {
            audit_conflict(output, &journal)
                || support && {
                    journal.set_file_name("software-support.jsonl");
                    output.conflicts_with(&journal)
                }
        })
    };
    match cli.command.as_ref() {
        Some(Command::Clean(group)) => match &group.command {
            CleanCommand::Execute(_) => clean_audit_conflict(output),
            CleanCommand::Roots(roots) => {
                !matches!(roots.command, PathListCommand::List(_))
                    && devsweep_core::scan_preferences::scan_roots_path()
                        .is_ok_and(|path| output.conflicts_with(&path))
            }
            CleanCommand::Protect(protect) => {
                !matches!(protect.command, PathListCommand::List(_))
                    && devsweep_core::execution::UserProtectionList::mutation_requires_path(output)
            }
            _ => false,
        },
        Some(Command::Analyze(group)) => {
            matches!(group.command, AnalyzeCommand::TrashExecute(_)) && clean_audit_conflict(output)
        }
        Some(Command::Optimize(group)) if matches!(group.command, OptimizeCommand::Run(_)) => {
            devsweep_core::optimize::optimize_audit_v1_path()
                .is_ok_and(|journal| audit_conflict(output, &journal))
        }
        Some(Command::Software(group)) => match &group.command {
            SoftwareCommand::Uninstall(_) => software(false),
            SoftwareCommand::Updates(group) => {
                matches!(group.command, SoftwareUpdatesCommand::Execute(_)) && software(true)
            }
            SoftwareCommand::Startup(group) => match &group.command {
                SoftwareStartupCommand::Execute(_) => software(true),
                SoftwareStartupCommand::HiveExecute(cmd) => explicit(&cmd.hive),
                SoftwareStartupCommand::RestoreExecute(cmd) => explicit(&cmd.hive),
                _ => false,
            },
            SoftwareCommand::Leftovers(group) => match &group.command {
                SoftwareLeftoversCommand::Execute(_) => software(true),
                SoftwareLeftoversCommand::RegistryExecute(cmd) => {
                    explicit(&cmd.key) || explicit(&cmd.backup)
                }
                SoftwareLeftoversCommand::RegistryRestoreExecute(cmd) => explicit(&cmd.key),
                _ => false,
            },
            _ => false,
        },
        Some(Command::Status(group)) => {
            let writes_local_audit = match &group.command {
                StatusCommand::Process(group) => {
                    matches!(group.command, StatusProcessCommand::Terminate(_))
                }
                // STOP is audited by the owner, not the querying process.
                StatusCommand::KeepAwake(group) => {
                    matches!(group.command, StatusKeepAwakeCommand::Run(_))
                }
                _ => false,
            };
            writes_local_audit
                && devsweep_core::status::status_audit_v1_path()
                    .is_ok_and(|journal| audit_conflict(output, &journal))
        }
        _ => false,
    }
}

fn clean_audit_conflict(output: &ProposedFile) -> bool {
    devsweep_core::execution::clean_audit_v1_path()
        .is_ok_and(|journal| audit_conflict(output, &journal))
}

// Early input errors keep their original exit class. Their JSON envelopes
// must not initialize a missing journal, backup or other action-owned file.
pub(super) fn error_would_create_action_file(cli: &Cli) -> bool {
    cli.output_path().is_some_and(|path| {
        path.symlink_metadata()
            .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
            && ProposedFile::new(path).is_ok_and(|output| action_requires(cli, &output))
    })
}

fn output_exists(path: &Path) -> ApplicationError {
    ApplicationError::sink(
        "output_exists",
        format!("output already exists: {}", path.display()),
    )
}

#[cfg(windows)]
fn stdout_pipe_is_closed() -> bool {
    use std::os::windows::io::AsRawHandle;

    const ERROR_BROKEN_PIPE: u32 = 109;
    const ERROR_NO_DATA: u32 = 232;
    const ERROR_PIPE_NOT_CONNECTED: u32 = 233;
    const FILE_PIPE_LOCAL_INFORMATION: u32 = 24;
    const FILE_PIPE_DISCONNECTED_STATE: u32 = 1;
    const FILE_PIPE_CLOSING_STATE: u32 = 4;

    #[repr(C)]
    struct IoStatusBlock {
        _status: isize,
        _information: usize,
    }

    #[repr(C)]
    struct FilePipeLocalInformation {
        _named_pipe_type: u32,
        _named_pipe_configuration: u32,
        _maximum_instances: u32,
        _current_instances: u32,
        _inbound_quota: u32,
        _read_data_available: u32,
        _outbound_quota: u32,
        _write_quota_available: u32,
        named_pipe_state: u32,
        _named_pipe_end: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn PeekNamedPipe(
            handle: *mut std::ffi::c_void,
            buffer: *mut u8,
            buffer_size: u32,
            bytes_read: *mut u32,
            bytes_avail: *mut u32,
            bytes_left: *mut u32,
        ) -> i32;
        fn GetLastError() -> u32;
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryInformationFile(
            handle: *mut std::ffi::c_void,
            io_status: *mut IoStatusBlock,
            info: *mut FilePipeLocalInformation,
            length: u32,
            class: u32,
        ) -> i32;
    }

    let handle = std::io::stdout().as_raw_handle();
    // SAFETY: stdout is a process-owned handle. The peek uses a null buffer
    // and a zero size. The query writes only into `info` and `io_status`.
    let (open, error, pipe_state) = unsafe {
        let open = PeekNamedPipe(
            handle.cast(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        let error = if open == 0 { GetLastError() } else { 0 };
        let mut info = std::mem::zeroed::<FilePipeLocalInformation>();
        let mut io_status = std::mem::zeroed::<IoStatusBlock>();
        let status = NtQueryInformationFile(
            handle.cast(),
            &mut io_status,
            &mut info,
            u32::try_from(std::mem::size_of::<FilePipeLocalInformation>())
                .expect("pipe information size fits u32"),
            FILE_PIPE_LOCAL_INFORMATION,
        );
        let pipe_state = (status >= 0).then_some(info.named_pipe_state);
        (open, error, pipe_state)
    };
    let peek_closed = open == 0
        && matches!(
            error,
            ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED
        );
    let state_closed = matches!(
        pipe_state,
        Some(FILE_PIPE_DISCONNECTED_STATE | FILE_PIPE_CLOSING_STATE)
    );
    peek_closed || state_closed
}

#[cfg(not(windows))]
fn stdout_pipe_is_closed() -> bool {
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ResultFormat {
    Human,
    Json,
    Ndjson,
    PlanJson,
}

#[derive(Debug)]
pub(super) enum OutputSink {
    Stdout(io::Stdout),
    CreateNew { file: std::fs::File, path: PathBuf },
}

impl OutputSink {
    pub(super) fn open(path: Option<&Path>) -> Result<Self, ApplicationError> {
        match path {
            None => Ok(Self::Stdout(io::stdout())),
            Some(path) => {
                let file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)
                    .map_err(|error| {
                        if error.kind() == io::ErrorKind::AlreadyExists {
                            output_exists(path)
                        } else {
                            ApplicationError::sink(
                                "output_open_failed",
                                format!("failed to create output {}: {error}", path.display()),
                            )
                        }
                    })?;
                Ok(Self::CreateNew {
                    file,
                    path: path.to_path_buf(),
                })
            }
        }
    }

    pub(super) fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        // A snapshot has no more output to produce. Let its command finish
        // classifying the action, including partial, canceled and unknown.
        match self.write_stream_chunk(bytes) {
            Err(error)
                if matches!(self, Self::Stdout(_)) && error.kind() == io::ErrorKind::BrokenPipe =>
            {
                Ok(())
            }
            result => result,
        }
    }

    /// Live producers need the raw pipe failure to cancel and join.
    pub(super) fn write_stream_chunk(&mut self, bytes: &[u8]) -> io::Result<()> {
        #[cfg(test)]
        test_channel::check(test_channel::Fault::Write)?;
        match self {
            Self::Stdout(stdout) => {
                let mut lock = stdout.lock();
                lock.write_all(bytes)?;
                lock.flush()
            }
            Self::CreateNew { file, .. } => {
                file.write_all(bytes)?;
                file.flush()?;
                #[cfg(test)]
                test_channel::check(test_channel::Fault::Sync)?;
                file.sync_all()
            }
        }
    }

    pub(super) fn path(&self) -> Option<&Path> {
        match self {
            Self::Stdout(_) => None,
            Self::CreateNew { path, .. } => Some(path),
        }
    }
}

pub(super) fn error_envelope(command: &str, error: &ApplicationError) -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "command": command,
        "outcome": "failed",
        "data": null,
        "warnings": [],
        "error": {
            "code": error.code,
            "message": null
        }
    })
}

/// Serialize borrowed data before reserving a create-new destination. A bad
/// payload must not leave an empty file that blocks a corrected retry.
pub(super) fn write_report(
    cli: &Cli,
    command: &str,
    outcome: &str,
    data: impl serde::Serialize,
    warnings: &[&str],
    serialize_error: &'static str,
) -> Result<(), ApplicationError> {
    #[derive(serde::Serialize)]
    struct Report<'a, T> {
        command: &'a str,
        data: T,
        error: (),
        outcome: &'a str,
        schema_version: u32,
        warnings: &'a [&'a str],
    }
    let bytes = serde_json::to_vec(&Report {
        command,
        data,
        error: (),
        outcome,
        schema_version: 1,
        warnings,
    })
    .map_err(|error| ApplicationError::failed(serialize_error, error.to_string()))?;
    write_json_line(&mut OutputSink::open(cli.output_path())?, bytes)
}

pub(super) fn write_json(
    sink: &mut OutputSink,
    document: &serde_json::Value,
) -> Result<(), ApplicationError> {
    let bytes = serde_json::to_vec(document).map_err(|error| {
        ApplicationError::failed(
            "output_serialize_failed",
            format!("failed to serialize machine output: {error}"),
        )
    })?;
    write_json_line(sink, bytes)
}

fn write_json_line(sink: &mut OutputSink, mut bytes: Vec<u8>) -> Result<(), ApplicationError> {
    bytes.push(b'\n');
    sink.write_all(&bytes).map_err(|error| {
        ApplicationError::sink(
            "output_write_failed",
            format!("failed to write output: {error}"),
        )
    })
}

pub(super) fn classify_write_error(error: io::Error) -> ApplicationError {
    if error.kind() == io::ErrorKind::BrokenPipe {
        ApplicationError::new(ExitClass::Success, "broken_pipe", "output pipe closed")
    } else {
        ApplicationError::failed(
            "output_write_failed",
            format!("failed to write output: {error}"),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct StreamTerminal {
    pub(super) operation_id: String,
    pub(super) sequence: u64,
    pub(super) reason: &'static str,
    pub(super) error_code: Option<&'static str>,
    pub(super) producer_joined: bool,
}

pub(super) trait StreamProducerControl {
    fn cancel(&mut self);
    fn join(&mut self);
}

#[derive(Debug)]
pub(super) struct StreamWriteFailure {
    pub(super) error: Box<ApplicationError>,
    pub(super) terminal: StreamTerminal,
    pub(super) terminal_serialized: bool,
}

pub(super) fn write_ndjson_with_control<I, C>(
    writer: &mut dyn Write,
    events: I,
    operation_id: &str,
    mut next_sequence: u64,
    control: &mut C,
) -> Result<StreamTerminal, StreamWriteFailure>
where
    I: IntoIterator<Item = serde_json::Value>,
    C: StreamProducerControl,
{
    for event in events {
        let mut line = match serde_json::to_vec(&event) {
            Ok(line) => line,
            Err(error) => {
                return producer_failure(
                    writer,
                    operation_id,
                    next_sequence,
                    control,
                    ApplicationError::failed(
                        "output_serialize_failed",
                        format!("failed to serialize stream event: {error}"),
                    ),
                );
            }
        };
        line.push(b'\n');
        if let Err(error) = writer.write_all(&line) {
            control.cancel();
            control.join();
            if error.kind() == io::ErrorKind::BrokenPipe {
                return Ok(StreamTerminal {
                    operation_id: operation_id.to_string(),
                    sequence: next_sequence,
                    reason: "broken_pipe",
                    error_code: None,
                    producer_joined: true,
                });
            }
            return producer_failure_after_join(
                writer,
                operation_id,
                next_sequence,
                ApplicationError::failed(
                    "output_write_failed",
                    format!("failed to write stream event: {error}"),
                ),
            );
        }
        next_sequence += 1;
    }

    let terminal = terminal_event(operation_id, next_sequence, "completed", None);
    let mut line = serde_json::to_vec(&terminal).expect("terminal event is always serializable");
    line.push(b'\n');
    if let Err(error) = writer.write_all(&line) {
        control.cancel();
        control.join();
        if error.kind() == io::ErrorKind::BrokenPipe {
            return Ok(StreamTerminal {
                operation_id: operation_id.to_string(),
                sequence: next_sequence,
                reason: "broken_pipe",
                error_code: None,
                producer_joined: true,
            });
        }
        return producer_failure_after_join(
            writer,
            operation_id,
            next_sequence,
            ApplicationError::failed(
                "output_write_failed",
                format!("failed to write terminal event: {error}"),
            ),
        );
    }
    control.join();
    Ok(StreamTerminal {
        operation_id: operation_id.to_string(),
        sequence: next_sequence,
        reason: "completed",
        error_code: None,
        producer_joined: true,
    })
}

fn producer_failure<C: StreamProducerControl>(
    writer: &mut dyn Write,
    operation_id: &str,
    sequence: u64,
    control: &mut C,
    error: ApplicationError,
) -> Result<StreamTerminal, StreamWriteFailure> {
    control.cancel();
    control.join();
    producer_failure_after_join(writer, operation_id, sequence, error)
}

fn producer_failure_after_join(
    writer: &mut dyn Write,
    operation_id: &str,
    sequence: u64,
    error: ApplicationError,
) -> Result<StreamTerminal, StreamWriteFailure> {
    let terminal = StreamTerminal {
        operation_id: operation_id.to_string(),
        sequence,
        reason: "producer_error",
        error_code: Some(error.code),
        producer_joined: true,
    };
    let event = terminal_event(operation_id, sequence, terminal.reason, terminal.error_code);
    let mut line = serde_json::to_vec(&event).expect("terminal event is always serializable");
    line.push(b'\n');
    let terminal_serialized = writer.write_all(&line).is_ok();
    Err(StreamWriteFailure {
        error: Box::new(error),
        terminal,
        terminal_serialized,
    })
}

fn terminal_event(
    operation_id: &str,
    sequence: u64,
    reason: &str,
    error_code: Option<&str>,
) -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "event": "status_terminal",
        "operation_id": operation_id,
        "sequence": sequence,
        "emitted_at_unix_ms": 0,
        "data": { "reason": reason, "error_code": error_code }
    })
}

#[cfg(test)]
mod tests {
    use std::{fs, io};

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn output_files_use_exclusive_create_new_without_truncation() {
        let directory = TempDir::new().expect("temporary output directory");
        let path = directory.path().join("result.json");
        fs::write(&path, b"keep me").expect("existing output fixture");

        let error = OutputSink::open(Some(&path)).expect_err("existing output rejects");
        assert_eq!(error.exit, ExitClass::Failed);
        assert_eq!(error.code, "output_exists");
        assert_eq!(fs::read(&path).unwrap(), b"keep me");
    }

    struct BrokenPipeAfterOne {
        writes: usize,
        bytes: Vec<u8>,
    }

    impl Write for BrokenPipeAfterOne {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.writes == 1 {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"));
            }
            self.writes += 1;
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[derive(Default)]
    struct TestControl {
        canceled: bool,
        joined: bool,
    }

    impl StreamProducerControl for TestControl {
        fn cancel(&mut self) {
            self.canceled = true;
        }

        fn join(&mut self) {
            self.joined = true;
        }
    }

    #[test]
    fn broken_pipe_cancels_and_joins_without_another_write() {
        let mut writer = BrokenPipeAfterOne {
            writes: 0,
            bytes: Vec::new(),
        };
        let mut control = TestControl::default();
        let terminal = write_ndjson_with_control(
            &mut writer,
            [
                serde_json::json!({"schema_version":1,"event":"status_started","operation_id":"op","sequence":0}),
                serde_json::json!({"schema_version":1,"event":"status_snapshot","operation_id":"op","sequence":1}),
            ],
            "op",
            0,
            &mut control,
        )
        .expect("broken pipe is graceful");

        assert_eq!(writer.writes, 1);
        assert!(
            String::from_utf8(writer.bytes)
                .unwrap()
                .contains("status_started")
        );
        assert_eq!(terminal.reason, "broken_pipe");
        assert!(terminal.producer_joined);
        assert!(control.canceled);
        assert!(control.joined);
    }

    struct FailOnceThenRecover {
        writes: usize,
        bytes: Vec<u8>,
    }

    impl Write for FailOnceThenRecover {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            if self.writes == 2 {
                return Err(io::Error::other("fixture write failure"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn non_broken_write_failure_records_producer_error_and_joins() {
        let mut writer = FailOnceThenRecover {
            writes: 0,
            bytes: Vec::new(),
        };
        let mut control = TestControl::default();
        let failure = write_ndjson_with_control(
            &mut writer,
            [
                serde_json::json!({"schema_version":1,"event":"status_started"}),
                serde_json::json!({"schema_version":1,"event":"status_snapshot"}),
            ],
            "op",
            0,
            &mut control,
        )
        .expect_err("non-broken write errors fail");

        assert_eq!(failure.error.exit, ExitClass::Failed);
        assert_eq!(failure.error.code, "output_write_failed");
        assert_eq!(failure.terminal.reason, "producer_error");
        assert_eq!(failure.terminal.error_code, Some("output_write_failed"));
        assert!(failure.terminal.producer_joined);
        assert!(failure.terminal_serialized);
        assert!(control.canceled);
        assert!(control.joined);
        let serialized = String::from_utf8(writer.bytes).unwrap();
        assert!(serialized.contains("status_started"));
        assert!(serialized.contains("producer_error"));
        assert!(!serialized.contains("status_snapshot"));
    }

    #[cfg(windows)]
    #[test]
    fn closed_os_pipe_is_classified_as_graceful_broken_pipe() {
        use std::process::{Command, Stdio};

        let mut child = Command::new("cmd.exe")
            .args(["/D", "/C", "exit", "0"])
            .stdin(Stdio::piped())
            .spawn()
            .expect("system pipe child starts");
        let mut pipe = child.stdin.take().expect("child stdin pipe");
        assert!(child.wait().expect("system pipe child exits").success());

        let mut control = TestControl::default();
        let terminal = write_ndjson_with_control(
            &mut pipe,
            [serde_json::json!({"schema_version":1,"event":"status_started"})],
            "os-pipe",
            0,
            &mut control,
        )
        .expect("closed system pipe is graceful");

        assert_eq!(terminal.reason, "broken_pipe");
        assert!(control.canceled);
        assert!(control.joined);
    }

    #[test]
    fn machine_error_envelope_has_stable_locale_neutral_fields() {
        let error = ApplicationError::unavailable("localized display text");
        let envelope = error_envelope("status.snapshot", &error);
        assert_eq!(envelope["schema_version"], 1);
        assert_eq!(envelope["command"], "status.snapshot");
        assert_eq!(envelope["error"]["code"], "mode_unavailable");
        assert!(envelope["error"]["message"].is_null());
    }
}
