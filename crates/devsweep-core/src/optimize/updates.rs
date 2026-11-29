//! Read-only evidence from the local Windows Update cache and reboot indicators.
use serde::Serialize;

#[cfg(windows)]
mod windows;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateEvidenceGap {
    NoLocalData,
    AccessDenied,
    ReadFailed,
    Incomplete,
    UnsupportedPlatform,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum UpdateEvidence<T> {
    Known { value: T },
    Unknown { reason: UpdateEvidenceGap },
}

impl<T> From<Result<T, UpdateEvidenceGap>> for UpdateEvidence<T> {
    fn from(result: Result<T, UpdateEvidenceGap>) -> Self {
        match result {
            Ok(value) => Self::Known { value },
            Err(reason) => Self::Unknown { reason },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateObservationStatus {
    Available,
    Partial,
    Unavailable,
    AccessDenied,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RebootIndicator {
    pub source: &'static str,
    pub evidence: UpdateEvidence<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WindowsUpdateObservation {
    pub status: UpdateObservationStatus,
    pub pending_updates: UpdateEvidence<u32>,
    pub reboot_required: UpdateEvidence<bool>,
    pub reboot_indicators: Vec<RebootIndicator>,
}

const SOURCES: [&str; 3] = [
    "component_servicing",
    "windows_update",
    "pending_file_rename",
];

fn report(
    count: Result<u32, UpdateEvidenceGap>,
    flags: [Result<bool, UpdateEvidenceGap>; 3],
) -> WindowsUpdateObservation {
    let denied = flags.contains(&Err(UpdateEvidenceGap::AccessDenied));
    let reboot = if flags.contains(&Ok(true)) {
        Ok(true)
    } else if denied {
        Err(UpdateEvidenceGap::AccessDenied)
    } else {
        flags
            .into_iter()
            .try_for_each(|flag| flag.map(|_| ()))
            .map(|_| false)
    };
    let status = if count.is_ok() && flags.iter().all(Result::is_ok) {
        UpdateObservationStatus::Available
    } else if count.is_ok() || reboot.is_ok() {
        UpdateObservationStatus::Partial
    } else if denied || count == Err(UpdateEvidenceGap::AccessDenied) {
        UpdateObservationStatus::AccessDenied
    } else {
        UpdateObservationStatus::Unavailable
    };
    WindowsUpdateObservation {
        status,
        pending_updates: count.into(),
        reboot_required: reboot.into(),
        reboot_indicators: SOURCES
            .into_iter()
            .zip(flags)
            .map(|(source, value)| RebootIndicator {
                source,
                evidence: value.into(),
            })
            .collect(),
    }
}

pub fn observe_windows_updates() -> WindowsUpdateObservation {
    #[cfg(windows)]
    {
        report(windows::cached_count(), windows::reboot_indicators())
    }
    #[cfg(not(windows))]
    {
        report(
            Err(UpdateEvidenceGap::UnsupportedPlatform),
            [Err(UpdateEvidenceGap::UnsupportedPlatform); 3],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use UpdateEvidenceGap::{AccessDenied, NoLocalData, ReadFailed};

    #[test]
    fn offline_evidence_distinguishes_zero_positive_missing_and_denied() {
        let zero = report(Ok(0), [Ok(false); 3]);
        assert_eq!(zero.status, UpdateObservationStatus::Available);
        assert_eq!(zero.pending_updates, Ok(0).into());
        assert_eq!(zero.reboot_required, Ok(false).into());
        let partial = report(Ok(3), [Ok(false), Err(AccessDenied), Ok(false)]);
        assert_eq!(partial.status, UpdateObservationStatus::Partial);
        assert_eq!(partial.pending_updates, Ok(3).into());
        assert_eq!(partial.reboot_required, Err(AccessDenied).into());
        let reboot = report(Err(NoLocalData), [Err(ReadFailed), Ok(true), Ok(false)]);
        assert_eq!(reboot.status, UpdateObservationStatus::Partial);
        assert_eq!(reboot.reboot_required, Ok(true).into());
        assert_eq!(reboot.pending_updates, Err(NoLocalData).into());
        assert_eq!(reboot.reboot_indicators[0].evidence, Err(ReadFailed).into());
        assert_eq!(
            report(Err(NoLocalData), [Err(ReadFailed); 3]).status,
            UpdateObservationStatus::Unavailable
        );
        assert_eq!(
            report(Err(AccessDenied), [Err(AccessDenied); 3]).status,
            UpdateObservationStatus::AccessDenied
        );
    }
}
