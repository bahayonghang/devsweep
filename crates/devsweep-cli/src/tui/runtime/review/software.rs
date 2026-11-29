//! Typed boundaries for the Software host. Only a confirmed saved plan reaches a write.
use super::*;
use devsweep_core::software::*;
use std::ffi::OsStr;

pub(super) trait SoftwareServices: Send {
    fn updates(&self, cancel: &Arc<FlagCancelObserver>) -> SoftwareUpdatesV1 {
        check_software_updates(None, Some(cancel))
    }
    fn startup(&self) -> SoftwareStartupListV1 {
        list_startup_entries()
    }
    fn leftovers(
        &self,
        inventory: &SoftwareInventoryV1,
        id: &str,
        cancel: &Arc<FlagCancelObserver>,
    ) -> Result<SoftwareLeftoverPreviewV1> {
        Ok(discover_software_leftovers(
            inventory,
            &[id.to_owned()],
            Some(cancel),
        )?)
    }
    fn update_plan(&self, row: &SoftwareUpdateRowV1) -> Result<SoftwareUpdatePlanV1> {
        Ok(plan_software_update(
            OsStr::new("winget"),
            &row.id,
            &row.source,
            &row.available_version,
        )?)
    }
    fn update_preview(&self, plan: &SoftwareUpdatePlanV1) -> Result<SoftwareUpdatePreviewV1> {
        Ok(preview_software_update(OsStr::new("winget"), plan)?)
    }
    fn update_execute(
        &self,
        plan: &SoftwareUpdatePlanV1,
        digest: &str,
        cancel: &FlagCancelObserver,
    ) -> Result<SoftwareUpdateReportV1> {
        Ok(execute_software_update_cancellable(
            OsStr::new("winget"),
            plan,
            digest,
            true,
            cancel,
        )?)
    }
    fn startup_plan(&self, id: &str, enabled: bool) -> Result<StartupTogglePlanV1> {
        Ok(plan_startup_toggle(id, enabled)?)
    }
    fn startup_preview(&self, plan: &StartupTogglePlanV1) -> Result<StartupTogglePreviewV1> {
        Ok(preview_startup_toggle(plan)?)
    }
    fn startup_execute(
        &self,
        plan: &StartupTogglePlanV1,
        digest: &str,
    ) -> Result<StartupToggleStrictReportV1> {
        Ok(execute_startup_toggle(plan, digest, true)?)
    }
    fn leftover_plan(
        &self,
        inventory: &SoftwareInventoryV1,
        selection: &SoftwareLeftoverSelectionV1,
        cancel: &Arc<FlagCancelObserver>,
    ) -> Result<SoftwareLeftoverPlanV1> {
        Ok(plan_software_leftovers(inventory, selection, Some(cancel))?.0)
    }
    fn leftover_preview(
        &self,
        inventory: &SoftwareInventoryV1,
        plan: &SoftwareLeftoverPlanV1,
        cancel: &Arc<FlagCancelObserver>,
    ) -> Result<SoftwareLeftoverStrictPreviewV1> {
        Ok(preview_software_leftover_plan(
            inventory,
            plan,
            Some(cancel),
        )?)
    }
    fn leftover_execute(
        &self,
        inventory: &SoftwareInventoryV1,
        plan: &SoftwareLeftoverPlanV1,
        digest: &str,
        cancel: &Arc<FlagCancelObserver>,
    ) -> Result<SoftwareLeftoverStrictReportV1> {
        Ok(execute_software_leftover_plan(
            inventory,
            plan,
            digest,
            true,
            Some(cancel),
        )?)
    }
}

pub(super) struct SystemSoftware;
impl SoftwareServices for SystemSoftware {}
