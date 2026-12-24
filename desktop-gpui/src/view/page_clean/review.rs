use super::*;
use crate::clean_workbench::{CleanRowScope, Overview};
use devsweep_core::model::{Evidence, RiskLevel};

pub(super) fn action(
    t: &Theme,
    id: &'static str,
    label: &'static str,
    kind: ButtonKind,
    cx: &mut Context<ShellView>,
    run: impl Fn(&mut ShellView, &mut Context<ShellView>) + Clone + 'static,
) -> gpui::Stateful<gpui::Div> {
    let click = run.clone();
    ui::button(t, id, label, kind).accessibility_id(id).when(
        kind != ButtonKind::Disabled,
        |button| {
            button
                .on_click(cx.listener(move |this, _, _, cx| click(this, cx)))
                .on_a11y_action(gpui::AccessibleAction::Click, on_view_a11y(cx, run))
        },
    )
}

// Give long machine identifiers and unspaced path components wrap opportunities.
// Accessible names keep the exact unbroken value.
pub(super) fn readable(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut run = 0;
    for ch in value.chars() {
        if run == 16 {
            result.push('\u{200b}');
            run = 0;
        }
        result.push(ch);
        run = if ch.is_whitespace() { 0 } else { run + 1 };
    }
    result
}

pub(crate) fn overview(session: &Session) -> &Overview {
    session.clean_workbench().overview.get_or_init(|| {
        let inputs = map_inputs(session);
        Overview {
            map: clean_map::project_disk_map(
                &inputs,
                MapBounds {
                    width: MAP_WIDTH,
                    height: MAP_HEIGHT,
                },
            ),
            mapped: map_capacity(&inputs, None),
            recommended: map_capacity(&inputs, Some(ReviewBand::Recommended)),
            review: map_capacity(&inputs, Some(ReviewBand::NeedsReview)),
            blocked: map_capacity(&inputs, Some(ReviewBand::NotSelectable)),
        }
    })
}

fn evidence_lines(session: &Session, row: &CleanRow) -> Vec<String> {
    let locale = session.locale();
    let pick = |en, zh| copy::pick(locale, en, zh);
    let clean = session.clean_workbench();
    let mut lines = Vec::new();
    if let CleanRowScope::Project { root } = &row.scope {
        lines.push(format!(
            "{}: {}",
            pick("Project", "项目"),
            ui::display_path_text(root)
        ));
    }
    if let Some(path) = &row.path {
        lines.push(ui::display_path_text(path));
    }
    lines.push(format!("{}: {}", pick("Rule", "规则"), row.rule_id));
    lines.push(copy::clean_row_rebuild_cost(locale, &row.rule_id));
    if let Some(target) = clean.target(row) {
        lines.push(
            match target.risk {
                RiskLevel::Low => pick("Low risk", "低风险"),
                RiskLevel::Medium => pick("Medium risk", "中风险"),
                RiskLevel::High => pick("High risk", "高风险"),
                RiskLevel::Dangerous => pick("Dangerous", "危险"),
            }
            .into(),
        );
        for fact in &target.evidence {
            let text = match fact {
                Evidence::MarkerFile { path } => {
                    format!("{}: {}", pick("Project marker", "项目标记"), path.display())
                }
                Evidence::KnownCacheDir { source, path } => format!("{source}: {}", path.display()),
                Evidence::OfficialCommand { command } => {
                    format!("{}: {command}", pick("Official command", "官方命令"))
                }
                Evidence::RuleMatched { rule_id } => {
                    format!("{}: {rule_id}", pick("Matched", "命中规则"))
                }
                Evidence::ProjectOccupancy { observation } => {
                    let text = row.occupancy_label(locale).unwrap_or_default();
                    match observation {
                        devsweep_core::filesystem::occupancy::ProjectOccupancyRefusal::OwnershipUnknown { reason } => format!("{text} ({reason:?})"),
                        _ => text,
                    }
                }
                Evidence::UserConfigured => pick("User configuration", "用户配置").into(),
            };
            lines.push(text);
        }
        for warning in &target.sizing_warnings {
            lines.push(format!("{:?}: {}", warning.kind, warning.detail));
        }
    }
    if row.inspect_only {
        lines.push(copy::clean_row_inspect_only(locale).into());
    } else if !row.recycle_eligible {
        lines.push(
            pick(
                "Command only. Desktop Clean cannot run it.",
                "此项需要运行命令，桌面清理不执行命令。",
            )
            .into(),
        );
    }
    if let Some(parent) = clean.inherited_protection(&row.id) {
        lines.push(format!(
            "{}: {}",
            pick("Protected by parent folder", "继承上级目录的保护"),
            ui::display_path_text(parent)
        ));
    } else if clean.is_protected(&row.id) {
        lines.push(copy::clean_row_protected(locale).into());
    }
    if clean.is_ignored(&row.id) {
        lines.push(copy::clean_row_ignored(locale).into());
    }
    lines.push(format!("ID: {}", row.id));
    lines
}

#[cfg(test)]
#[test]
fn inherited_protection_explains_the_covering_path_and_is_not_removable() {
    let mut fixture = crate::clean_workbench::CleanWorkbench::new();
    assert!(fixture.install_native_fixture("review"));
    let mut row = fixture.rows()[0].clone();
    let parent = if cfg!(windows) {
        "Q:/protected-project"
    } else {
        "/protected-project"
    };
    let path = format!("{parent}/.pytest_cache");
    row.path = Some(path.clone());
    let mut session = Session::unbacked();
    session.install_clean_rows_for_test(vec![row.clone()]);
    assert!(session.clean_can_edit_row_protection(&row.id));
    session.set_protections(vec![parent.into()]);
    assert!(session.clean_workbench().is_protected(&row.id));
    assert!(
        evidence_lines(&session, &row)
            .iter()
            .any(|line| line.ends_with(&ui::display_path_text(parent)))
    );
    assert!(!session.clean_can_edit_row_protection(&row.id));
    assert!(!session.clean_toggle_row_protection(&row.id));
    assert_eq!(session.shell().protections(), [parent]);
    assert!(!session.clean_workbench().row_selectable(&row));
    session.set_protections(vec![parent.into(), path]);
    assert!(session.clean_workbench().is_protected(&row.id));
    assert!(session.clean_can_edit_row_protection(&row.id));
}

impl ShellView {
    pub(super) fn clean_detail(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let locale = self.session.locale();
        let clean = self.session.clean_workbench();
        let shell = self.session.shell();
        let Some(row) = shell
            .focused_row(Mode::Clean)
            .or_else(|| {
                shell
                    .visible_row_ids(Mode::Clean)
                    .first()
                    .map(String::as_str)
            })
            .and_then(|id| clean.row(id))
        else {
            return ui::muted(
                t,
                copy::pick(
                    locale,
                    "No matches. Change the search or return to all targets.",
                    "没有匹配项。请更改搜索条件或返回全部目标。",
                ),
            )
            .into_any_element();
        };
        let lines = evidence_lines(&self.session, row);
        let details = div()
            .id(ElementId::Name(format!("clean-evidence-{}", row.id).into()))
            .accessibility_id("clean-evidence")
            .role(gpui::Role::Group)
            .aria_label(lines.join("\n"))
            .bg(t.well.color())
            .rounded(ui::RADIUS_WELL)
            .p(ui::SPACE_2)
            .border_1()
            .border_color(ui::NO_EDGE)
            .keyboard_focus(t)
            .flex()
            .flex_col()
            .gap(ui::SPACE_1)
            .children(
                lines
                    .into_iter()
                    .map(|text| ui::muted(t, readable(&text)).flex_shrink_0()),
            );
        let protect = row.id.clone();
        let ignore = row.id.clone();
        let can_protect = self.session.clean_can_edit_row_protection(&row.id);
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(ui::SPACE_1)
            .child(action(
                t,
                "clean-protect-row",
                if clean.is_protected(&row.id) {
                    copy::clean_unprotect_action(locale)
                } else {
                    copy::clean_protect_action(locale)
                },
                if can_protect {
                    ButtonKind::Secondary
                } else {
                    ButtonKind::Disabled
                },
                cx,
                move |this, cx| {
                    this.session.clean_toggle_row_protection(&protect);
                    this.session.refresh_checked_rows();
                    cx.notify();
                },
            ))
            .child(action(
                t,
                "clean-ignore-row",
                if clean.is_ignored(&row.id) {
                    copy::clean_unignore_action(locale)
                } else {
                    copy::clean_ignore_action(locale)
                },
                ButtonKind::Ghost,
                cx,
                move |this, cx| {
                    this.session.clean_toggle_row_ignored(&ignore);
                    cx.notify();
                },
            ));
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .flex_1()
            .gap(ui::SPACE_1)
            .child(ui::card_header(
                t,
                copy::pick(locale, "Evidence", "依据与风险"),
            ))
            .child(self.reveal_section(details, cx))
            .child(self.reveal_section(buttons.id("clean-detail-actions"), cx))
            .into_any_element()
    }

    pub(super) fn clean_action_bar(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let clean = self.session.clean_workbench();
        let locale = self.session.locale();
        let total = clean.selected_count();
        let outside = self.session.hidden_selection_count();
        let counts = match locale {
            copy::Locale::En => format!("{total} selected · {outside} outside filter"),
            copy::Locale::ZhCn => format!("共选 {total} 项 · 筛选外 {outside} 项"),
        };
        let estimate =
            copy::clean_selected_capacity(locale, &clean.selected_capacity().label(locale));
        let only = clean.selected_only();
        let ready = clean.preview_matches_current();
        let waiting = clean.validating().is_some();
        let controls = div()
            .flex()
            .items_center()
            .gap(ui::SPACE_1)
            .flex_wrap()
            .child(action(
                t,
                "clean-show-selected",
                if only {
                    copy::pick(locale, "Back to list", "返回列表")
                } else {
                    copy::pick(locale, "All selected", "全部已选")
                },
                if !only && total == 0 {
                    ButtonKind::Disabled
                } else if ready && !only {
                    ButtonKind::Primary
                } else {
                    ButtonKind::Ghost
                },
                cx,
                move |this, cx| {
                    this.session.clean_show_selected(!only);
                    cx.notify();
                },
            ))
            .when(ready && only, |bar| {
                bar.child(self.confirmation_button(
                    t,
                    "clean-confirm",
                    copy::clean_confirm_action(locale),
                    ButtonKind::Danger,
                    cx,
                ))
            })
            .when(!ready, |bar| {
                bar.child(action(
                    t,
                    "clean-preview",
                    if waiting {
                        copy::pick(locale, "Checking paths…", "正在检查路径…")
                    } else {
                        copy::clean_preview_action(locale)
                    },
                    if waiting
                        || total == 0
                        || !self.session.clean_can_edit_protection()
                        || clean.native_fixture().is_some()
                    {
                        ButtonKind::Disabled
                    } else {
                        ButtonKind::Primary
                    },
                    cx,
                    Self::clean_preview,
                ))
            });
        ui::overlay(t)
            .id("clean-actions")
            .p(ui::SPACE_2)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(ui::SPACE_1)
                    .justify_between()
                    .child(
                        div()
                            .id("clean-estimate")
                            .role(gpui::Role::Status)
                            .accessibility_id("clean-estimate")
                            .aria_label(format!("{counts} · {estimate}"))
                            .flex()
                            .flex_1()
                            .min_w(rems(13.))
                            .flex_col()
                            .font_features(ui::tabular_numerals())
                            .child(
                                div()
                                    .text_size(ui::TYPE_BODY)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(counts),
                            )
                            .child(ui::muted(t, estimate).text_size(ui::TYPE_META)),
                    )
                    .child(controls),
            )
            .into_any_element()
    }
}
