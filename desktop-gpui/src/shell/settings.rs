//! Each explicit Save owns an immutable snapshot. Never send the live draft to
//! the worker or derive a later patch from an earlier patch's returned bytes.
use super::*;
use devsweep_core::desktop_preferences::CloseBehavior;

#[derive(Default)]
pub(super) struct Saves {
    active: Option<(u64, Draft)>,
    queued: Option<Draft>,
    failure: Option<String>,
    saved: bool,
}

impl Saves {
    pub(super) fn generation(&self) -> Option<u64> {
        self.active.as_ref().map(|(generation, _)| *generation)
    }
}

pub struct Save {
    files: PreferenceFiles,
    patches: Vec<DesktopPatch>,
    language: Option<LanguageTag>,
}

#[derive(Default)]
pub struct Receipt {
    desktop: Option<DesktopPreferences>,
    language: Option<LanguageTag>,
    failure: Option<StoreError>,
}

impl Save {
    fn new(files: &PreferenceFiles, draft: &Draft) -> Self {
        let mut patches = Vec::new();
        let previous = &draft.committed;
        if draft.font != previous.font {
            patches.push(DesktopPatch::Font {
                value: draft.font.clone(),
            });
        }
        if draft.theme != previous.theme {
            patches.push(DesktopPatch::Theme { value: draft.theme });
        }
        if draft.text_scale_percent != previous.text_scale_percent {
            patches.push(DesktopPatch::TextScalePercent {
                value: draft.text_scale_percent,
            });
        }
        if draft.motion != previous.motion {
            patches.push(DesktopPatch::Motion {
                value: draft.motion,
            });
        }
        if draft.close_to_tray == previous.close_behavior.is_exit() {
            patches.push(DesktopPatch::CloseBehavior {
                value: if draft.close_to_tray {
                    CloseBehavior::StayInTray
                } else {
                    CloseBehavior::Exit
                },
            });
        }
        Self {
            files: files.clone(),
            patches,
            language: draft
                .language
                .filter(|_| draft.language != draft.committed_language),
        }
    }

    pub(super) fn write(self) -> Receipt {
        #[cfg(test)]
        delay_support_io();
        let mut receipt = Receipt::default();
        for patch in self.patches {
            match preferences::save_desktop_patch(&self.files, patch) {
                Ok(current) => receipt.desktop = Some(current),
                Err(error) => {
                    receipt.failure = Some(error);
                    return receipt;
                }
            }
        }
        if let Some(language) = self.language {
            match preferences::save_language(&self.files, language) {
                Ok(()) => receipt.language = Some(language),
                Err(error) => receipt.failure = Some(error),
            }
        }
        receipt
    }
}

impl Session {
    fn save_blocked(&self) -> bool {
        self.desktop_blocked && self.draft_desktop_dirty()
            || self.language_blocked && self.draft.language != self.draft.committed_language
    }

    pub(crate) fn can_save(&self) -> bool {
        if self.files.is_none() || self.save_blocked() {
            return false;
        }
        match &self.saves.active {
            Some((_, submitted)) => self.saves.queued.as_ref().unwrap_or(submitted) != &self.draft,
            None => self.settings_dirty(),
        }
    }

    pub(crate) fn save_failure(&self) -> Option<&str> {
        self.saves
            .failure
            .as_deref()
            .filter(|_| self.settings_dirty())
    }

    pub(crate) fn save_feedback(&self) -> String {
        use crate::copy::pick;
        let locale = self.locale();
        if self.files.is_none() || self.save_blocked() {
            return pick(
                locale,
                "Storage unavailable. Check the files and reopen DevSweep.",
                "存储不可用，请检查文件后重新打开 DevSweep。",
            )
            .into();
        }
        if self.saves.active.is_some() {
            return if self.can_save() {
                pick(
                    locale,
                    "Saving… Save again to include new edits.",
                    "正在保存，新增修改请再次保存。",
                )
            } else if self.saves.queued.is_some() {
                pick(
                    locale,
                    "Saving… Next changes queued.",
                    "正在保存，下一组更改已排队。",
                )
            } else {
                pick(locale, "Saving…", "正在保存…")
            }
            .into();
        }
        if !self.settings_dirty() {
            return if self.saves.saved {
                pick(locale, "Saved", "已保存")
            } else {
                pick(locale, "No unsaved changes", "没有未保存的更改")
            }
            .into();
        }
        let draft = &self.draft;
        let previous = &draft.committed;
        let fields = [
            (draft.font != previous.font, pick(locale, "Font", "字体")),
            (
                draft.theme != previous.theme,
                crate::copy::theme_label(locale),
            ),
            (
                draft.text_scale_percent != previous.text_scale_percent,
                pick(locale, "Text size", "文字大小"),
            ),
            (
                draft.motion != previous.motion,
                pick(locale, "Motion", "动效"),
            ),
            (
                draft.close_to_tray == previous.close_behavior.is_exit(),
                pick(locale, "Closing", "关闭行为"),
            ),
            (
                draft.language != draft.committed_language,
                crate::copy::language_label(locale),
            ),
        ];
        let names = fields
            .into_iter()
            .filter_map(|(dirty, label)| dirty.then_some(label))
            .collect::<Vec<_>>()
            .join(" · ");
        format!("{} {names}", pick(locale, "Unsaved:", "未保存："))
    }

    pub fn save_settings(&mut self) -> Result<bool, StoreError> {
        if self.files.is_none() {
            return Err(StoreError::Unavailable);
        }
        if self.save_blocked() {
            return Err(StoreError::Blocked);
        }
        if let Some((_, submitted)) = &self.saves.active {
            if self.saves.queued.as_ref().unwrap_or(submitted) == &self.draft {
                return Ok(false);
            }
            // Coalesce only explicitly submitted drafts. Reverting an in-flight
            // field to its original value is also a new write intent.
            self.saves.queued = (submitted != &self.draft).then(|| self.draft.clone());
            return Ok(true);
        }
        if !self.settings_dirty() {
            return Ok(false);
        }
        self.start_save(self.draft.clone())
    }

    fn start_save(&mut self, submitted: Draft) -> Result<bool, StoreError> {
        let files = self.files.as_ref().ok_or(StoreError::Unavailable)?;
        let request = Save::new(files, &submitted);
        if request.patches.is_empty() && request.language.is_none() {
            return Ok(false);
        }
        self.saves.failure = None;
        let generation = self.next_generation();
        self.saves.active = Some((generation, submitted));
        if self.background_jobs {
            self.jobs.push(BackgroundJob::Save {
                generation,
                request: Box::new(request),
            });
        } else {
            self.accept_save(request.write())?;
        }
        Ok(true)
    }

    pub(super) fn finish_save(&mut self, generation: u64, result: Result<Receipt, Fault>) -> bool {
        if self.saves.generation() != Some(generation) {
            return false;
        }
        match result {
            Ok(receipt) => {
                if let Err(error) = self.accept_save(receipt) {
                    self.saves.failure = Some(error.to_string());
                }
            }
            Err(fault) => {
                self.saves.active = None;
                self.saves.queued = None;
                self.saves.failure = Some(fault.message(self.locale()).to_owned());
            }
        }
        true
    }

    fn accept_save(&mut self, receipt: Receipt) -> Result<(), StoreError> {
        let (_, submitted) = self.saves.active.take().expect("matching save");
        let mut queued = self.saves.queued.take();
        if let Some(current) = receipt.desktop {
            if let Some(next) = &mut queued {
                next.commit_desktop(current.clone(), &submitted);
            }
            self.draft.commit_desktop(current, &submitted);
            self.shell.motion = self.draft.motion;
        }
        if let Some(language) = receipt.language {
            self.draft.committed_language = Some(language);
            if let Some(next) = &mut queued {
                next.committed_language = Some(language);
            }
        }
        if let Some(error) = receipt.failure {
            return Err(error);
        }
        self.saves.saved = true;
        if let Some(next) = queued {
            self.start_save(next)?;
        }
        Ok(())
    }
}
