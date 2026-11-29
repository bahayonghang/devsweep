use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateBatchState {
    Planned,
    DispatchStarted,
    Updated,
    Failed,
    Skipped,
    RestartRequired,
    Unknown,
}

impl UpdateBatchState {
    pub fn code(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::DispatchStarted => "dispatch_started",
            Self::Updated => "updated",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
            Self::RestartRequired => "restart_required",
            Self::Unknown => "unknown_after_dispatch",
        }
    }
}

// The package selector is display evidence. No program, command line or path enters history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateBatchMember {
    pub batch_id: String,
    pub index: usize,
    pub count: usize,
    pub package_id: String,
    pub source: String,
    pub available_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateBatchRecord {
    pub schema_version: u32,
    pub domain: String,
    pub operation_id: String,
    pub timestamp_unix_ms: u64,
    pub item: UpdateBatchMember,
    pub plan_identity: String,
    pub preview_digest: String,
    pub state: UpdateBatchState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
}

impl UpdateBatchRecord {
    pub(crate) fn has_safe_fields(&self) -> bool {
        let m = &self.item;
        let safe_token = |text: &str| {
            !text.is_empty()
                && text.len() <= 128
                && !text.starts_with('-')
                && text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
        };
        self.schema_version == 1
            && self.domain == SOFTWARE_SUPPORT_DOMAIN
            && valid_support_id(&m.batch_id)
            && m.index < m.count
            && m.count <= 128
            && self.operation_id == format!("{}-{:03}", m.batch_id, m.index)
            && safe_token(&m.package_id)
            && safe_token(&m.available_version)
            && m.source == "winget"
            && is_sha256_digest(&self.plan_identity)
            && is_sha256_digest(&self.preview_digest)
            && self.error_code.as_deref().is_none_or(valid_support_code)
    }

    pub(super) fn validate(
        &self,
        states: &BTreeMap<String, SupportState>,
    ) -> Result<(), SoftwareAuditError> {
        use UpdateBatchState::*;
        let invalid = |detail| SoftwareAuditError::InvalidTransition {
            operation_id: self.operation_id.clone(),
            detail,
        };
        let m = &self.item;
        if !self.has_safe_fields() {
            return Err(invalid("invalid batch update record"));
        }
        let before = states.get(&self.operation_id);
        if self.state == Planned {
            if before.is_some() || self.error_code.is_some() {
                return Err(invalid(
                    "batch item already exists or has a premature reason",
                ));
            }
            return Ok(());
        }
        let prior = before.ok_or_else(|| invalid("batch member has no planned record"))?;
        let (member, state) = prior
            .batch
            .as_ref()
            .ok_or_else(|| invalid("batch member is not a batch update"))?;
        if member != m
            || prior.plan_identity != self.plan_identity
            || prior.preview_digest != self.preview_digest
            || !matches!(
                (state, self.state),
                (Planned, DispatchStarted | Skipped)
                    | (
                        DispatchStarted,
                        Updated | Failed | Skipped | RestartRequired | Unknown
                    )
            )
        {
            return Err(invalid("out-of-order or changed batch update member"));
        }
        Ok(())
    }
}
