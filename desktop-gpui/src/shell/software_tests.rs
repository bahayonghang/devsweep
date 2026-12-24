use super::*;
use crate::software_review::{entry_id, seal_inventory};
use devsweep_core::software::{SoftwareIdentity, SoftwareInventoryV1};

fn inventory(count: usize) -> SoftwareInventoryV1 {
    let mut inventory: SoftwareInventoryV1 = serde_json::from_str(include_str!(
        "../../../crates/devsweep-core/tests/fixtures/software/inventory-evidence.json"
    ))
    .unwrap();
    let template = inventory.entries[0].clone();
    inventory.entries[0].icon = None;
    for index in 1..count {
        let mut entry = template.clone();
        entry.identity = SoftwareIdentity::Msix {
            package_full_name: format!("Editor{index:05}_1.0.0.0_x64__publisher"),
        };
        entry.id = entry_id(&entry.identity).unwrap();
        entry.display_name = Some(format!("Editor {index:05}"));
        entry.icon = None;
        inventory.entries.push(entry);
    }
    seal_inventory(&mut inventory).unwrap();
    inventory
}

fn installed(rows: SoftwareInventoryV1) -> Session {
    let mut session = Session::unbacked();
    session.show_mode(Mode::Software);
    session.software_review.open_inventory(rows, Locale::En);
    session.sync_software_rows();
    session
}

#[test]
fn repeated_search_keeps_the_page_and_does_not_reinstall_matches() {
    let mut session = installed(inventory(102));
    session.software_set_query("editor");
    session.set_mode_row_window(Mode::Software, 96);
    let installs = session.shell().row_set_install_count(Mode::Software);
    session.software_set_query("editor");
    assert_eq!(session.shell().row_page(Mode::Software).start, 96);
    assert_eq!(
        session.shell().row_set_install_count(Mode::Software),
        installs
    );
}

#[test]
fn software_tabs_restore_their_cursor_query_and_checks_but_not_preview_authority() {
    use crate::{software_review::SoftwareSort, workbench::SoftwareSegment};
    let mut session = installed(inventory(110));
    session.software_set_query("editor");
    session.software_set_sort(SoftwareSort::InstalledOn);
    session.set_mode_row_window(Mode::Software, 101);
    let visible = session.shell().visible_row_ids(Mode::Software);
    let (selected, cursor) = (visible[2].clone(), visible[4].clone());
    session.select_mode_row(Mode::Software, selected.clone());
    session.focus_visible_row(&cursor);
    let installs = session.shell().row_set_install_count(Mode::Software);

    session.software_open_segment(SoftwareSegment::Updates);
    session.software_review.open_updates(
        vec![devsweep_core::software::SoftwareUpdateRowV1 {
            id: "Atlas.Editor".into(),
            name: "Atlas".into(),
            name_truncated: false,
            installed_version: "1".into(),
            available_version: "2".into(),
            source: "winget".into(),
            matched_software_ids: vec![],
        }],
        Locale::En,
    );
    session.sync_software_rows();
    assert!(session.toggle_software_update("Atlas.Editor"));
    session.software_set_query("atlas");
    session.software_open_segment(SoftwareSegment::Startup);
    session.software_set_query("tray");
    session.software_open_segment(SoftwareSegment::Uninstall);
    assert_eq!(session.search_query(), "editor");
    assert_eq!(session.software_review().sort(), SoftwareSort::InstalledOn);
    assert_eq!(session.shell().row_page(Mode::Software).start, 96);
    assert_eq!(
        session.shell().focused_row(Mode::Software),
        Some(cursor.as_str())
    );
    assert_eq!(
        session.shell().selection(Mode::Software),
        Some(selected.as_str())
    );
    assert_eq!(
        session.shell().row_set_install_count(Mode::Software),
        installs
    );
    assert!(session.confirmation().is_none());
    session.software_open_segment(SoftwareSegment::Updates);
    assert_eq!(session.search_query(), "atlas");
    assert_eq!(
        session.software_review().selected_updates(),
        ["Atlas.Editor"]
    );
    session.software_open_segment(SoftwareSegment::Startup);
    assert_eq!(session.search_query(), "tray");
}

#[test]
fn refresh_retires_the_missing_identity_and_reports_failure_instead_of_an_empty_list() {
    use crate::software_review::SoftwareHostLoad;
    let before = inventory(1);
    let id = before.entries[0].id.clone();
    let mut session = installed(before);
    session.enable_background_jobs();
    session.select_mode_row(Mode::Software, &id);
    session.software_refresh();
    let generation = session.software_read.as_ref().unwrap().generation;
    let mut after = inventory(2);
    after.entries.remove(0);
    after.entries[0].display_name = Some("Evidence Fixture".into());
    seal_inventory(&mut after).unwrap();
    assert!(session.apply_job(JobResult::SoftwareHost {
        generation,
        load: Some(SoftwareHostLoad::Inventory(Ok(after))),
    }));
    assert_eq!(session.shell().selection(Mode::Software), None);
    assert_ne!(
        session.shell().focused_row(Mode::Software),
        Some(id.as_str())
    );
    assert!(
        session
            .software_review()
            .lines()
            .iter()
            .any(|line| crate::copy::software_review_line(Locale::En, line).contains("no longer"))
    );
    assert!(session.confirmation().is_none());
    session.software_refresh();
    assert!(session.apply_job(JobResult::SoftwareHost {
        generation: session.software_read.as_ref().unwrap().generation,
        load: Some(SoftwareHostLoad::Inventory(Err("access_denied".into()))),
    }));
    let failure = session.software_review().lines().join(" ");
    assert!(!failure.contains(crate::copy::software_empty_title(Locale::En)));
    assert!(failure.contains("access_denied"));
}

#[test]
fn finished_refresh_focuses_a_neighbour_without_selecting_it_when_the_last_page_disappears() {
    use crate::software_review::SoftwareHostLoad;
    let mut rows = inventory(49);
    let mut session = installed(rows.clone());
    session.enable_background_jobs();
    session.set_mode_row_window(Mode::Software, 48);
    let removed = session
        .shell()
        .focused_row(Mode::Software)
        .unwrap()
        .to_owned();
    session.select_mode_row(Mode::Software, &removed);
    session.software_refresh();
    let BackgroundJob::SoftwareHost {
        generation,
        progress,
        ..
    } = session.take_jobs().pop().unwrap()
    else {
        panic!("expected refresh");
    };
    rows.entries.retain(|entry| entry.id != removed);
    seal_inventory(&mut rows).unwrap();
    progress
        .send(SoftwareHostLoad::Inventory(Ok(rows)))
        .unwrap();
    assert_eq!(session.drain_mail().applied, 1);
    assert_eq!(session.shell().focused_row(Mode::Software), None);

    assert!(session.apply_job(JobResult::SoftwareHost {
        generation,
        load: Some(SoftwareHostLoad::InventoryFinished),
    }));
    let visible = session.shell().visible_row_ids(Mode::Software);
    assert_eq!(visible.len(), 48);
    assert_eq!(
        session.shell().focused_row(Mode::Software),
        Some(visible[47].as_str())
    );
    assert_eq!(session.shell().selection(Mode::Software), None);
    assert!(session.confirmation().is_none());
    assert!(
        session
            .software_review()
            .lines()
            .iter()
            .any(|line| crate::copy::software_review_line(Locale::En, line).contains("no longer"))
    );
}

#[test]
fn software_inventory_keeps_arrived_rows_when_another_source_fails() {
    use crate::{software_review::SoftwareHostLoad, workbench::SoftwareSegment};
    let mut review = SoftwareReview::new();
    review.begin_host_load(SoftwareSegment::Uninstall, Locale::En);
    let rows = inventory(2);
    let id = rows.entries[1].id.clone();
    review.apply_host_load(SoftwareHostLoad::Inventory(Ok(rows)), Locale::En);
    review.apply_host_load(
        SoftwareHostLoad::Inventory(Err("MSI: access_denied".into())),
        Locale::En,
    );
    assert_eq!(review.item(&id).unwrap().name, "Editor 00001");
    for locale in [Locale::En, Locale::ZhCn] {
        assert!(review.lines().iter().any(|line| {
            crate::copy::software_review_line(locale, line).contains("MSI: access_denied")
        }));
    }
    assert!(
        !review
            .lines()
            .join(" ")
            .contains(crate::copy::software_empty_title(Locale::En))
    );
    assert!(review.begin_related(&id, Locale::En).is_some());
}

#[test]
fn partial_inventory_survives_tab_switches_and_finishes_only_in_its_own_tab() {
    use crate::{software_review::SoftwareHostLoad, workbench::SoftwareSegment};
    let mut session = Session::unbacked();
    session.enable_background_jobs();
    session.show_mode(Mode::Software);
    let BackgroundJob::SoftwareHost {
        generation,
        progress,
        ..
    } = session.take_jobs().pop().unwrap()
    else {
        panic!("expected inventory");
    };
    let first = inventory(1);
    let id = first.entries[0].id.clone();
    progress
        .send(SoftwareHostLoad::Inventory(Ok(first)))
        .unwrap();
    assert_eq!(session.drain_mail().applied, 1);
    session.select_mode_row(Mode::Software, &id);

    session.software_open_segment(SoftwareSegment::Startup);
    session.software_open_segment(SoftwareSegment::Uninstall);
    assert_eq!(
        session.shell().visible_row_ids(Mode::Software),
        std::slice::from_ref(&id)
    );
    assert_eq!(
        session.shell().focused_row(Mode::Software),
        Some(id.as_str())
    );
    assert!(session.software_review().loading());
    assert!(session.take_jobs().is_empty());

    session.software_open_segment(SoftwareSegment::Startup);
    let mut last = inventory(2);
    last.entries.remove(0);
    seal_inventory(&mut last).unwrap();
    progress
        .send(SoftwareHostLoad::Inventory(Ok(last)))
        .unwrap();
    progress
        .send(SoftwareHostLoad::Inventory(
            Err("MSI: access_denied".into()),
        ))
        .unwrap();
    assert!(session.apply_job(JobResult::SoftwareHost {
        generation,
        load: Some(SoftwareHostLoad::InventoryFinished),
    }));
    assert!(session.software_review().loading());
    assert!(session.shell().visible_row_ids(Mode::Software).is_empty());

    session.software_open_segment(SoftwareSegment::Uninstall);
    assert!(!session.software_review().loading());
    assert_eq!(session.shell().visible_row_ids(Mode::Software).len(), 2);
    assert_eq!(session.shell().selection(Mode::Software), Some(id.as_str()));
    assert!(session.software_review().incomplete());
    assert!(session.confirmation().is_none());
    assert!(!session.background_busy());
}

#[test]
fn review_starts_before_the_last_provider_and_uses_the_matching_snapshot() {
    use crate::{software_review::SoftwareHostLoad, workbench::SoftwareSegment};
    let mut session = Session::unbacked();
    session.enable_background_jobs();
    session.show_mode(Mode::Software);
    let BackgroundJob::SoftwareHost {
        generation,
        progress,
        ..
    } = session.take_jobs().pop().unwrap()
    else {
        panic!("expected inventory");
    };
    let first = inventory(1);
    let first_id = first.entries[0].id.clone();
    progress
        .send(SoftwareHostLoad::Inventory(Ok(first)))
        .unwrap();
    assert_eq!(session.drain_mail().applied, 1);
    assert!(session.software_review().loading());
    assert_eq!(session.shell().visible_row_ids(Mode::Software), [first_id]);
    let mut second = inventory(2);
    second.entries.remove(0);
    seal_inventory(&mut second).unwrap();
    let id = second.entries[0].id.clone();
    let fingerprint = second.fingerprint.clone();
    progress
        .send(SoftwareHostLoad::Inventory(Ok(second)))
        .unwrap();
    assert!(session.apply_job(JobResult::SoftwareHost {
        generation,
        load: Some(SoftwareHostLoad::InventoryFinished),
    }));
    assert_eq!(session.software_review().item_count(), 2);
    session.select_mode_row(Mode::Software, &id);
    session.software_preview_related(&id);
    let BackgroundJob::SoftwareRelated {
        inventory: source, ..
    } = session.take_jobs().pop().unwrap()
    else {
        panic!("expected related read");
    };
    assert_eq!(source.fingerprint, fingerprint);
    session.software_refresh();
    let BackgroundJob::SoftwareHost { progress, .. } = session.take_jobs().pop().unwrap() else {
        panic!("expected refresh");
    };
    session.software_open_segment(SoftwareSegment::Updates);
    assert!(
        progress
            .send(SoftwareHostLoad::Inventory(Ok(inventory(1))))
            .is_err()
    );
    assert_eq!(
        session.software_review().segment(),
        Some(SoftwareSegment::Updates)
    );
}

#[test]
fn same_name_evidence_is_distinguishable_and_ambiguous_updates_never_join_a_batch() {
    use devsweep_core::software::SoftwareUpdateRowV1;
    let mut rows = inventory(2);
    rows.entries[1].display_name = rows.entries[0].display_name.clone();
    seal_inventory(&mut rows).unwrap();
    let mut session = installed(rows);
    let ids = session.shell().visible_row_ids(Mode::Software);
    for locale in [Locale::En, Locale::ZhCn] {
        let label = |id: &str| {
            session
                .software_review()
                .accessible_row(id, locale)
                .unwrap()
        };
        assert_ne!(label(&ids[0]), label(&ids[1]));
        assert!(!label(&ids[0]).contains("software:v1:"));
    }
    let updates = ["winget", "other"].map(|source| SoftwareUpdateRowV1 {
        id: "Atlas.Editor".into(),
        source: source.into(),
        name: "Atlas".into(),
        installed_version: "1".into(),
        available_version: "2".into(),
        name_truncated: false,
        matched_software_ids: vec![],
    });
    session
        .software_review
        .open_updates(updates.to_vec(), Locale::En);
    session.sync_software_rows();
    let ids = session.shell().visible_row_ids(Mode::Software).to_vec();
    assert_ne!(ids[0], ids[1]);
    for id in ids {
        assert!(!session.toggle_software_update(&id));
    }
    assert!(!session.preview_selected_updates());
    assert!(session.take_jobs().is_empty());
}

#[test]
fn obsolete_detail_cannot_request_review_for_the_new_cursor() {
    let mut session = installed(inventory(104));
    let old = session.shell().visible_row_ids(Mode::Software)[0].clone();
    session.select_mode_row(Mode::Software, &old);
    session.set_mode_row_window(Mode::Software, 96);
    let current = session.shell().visible_row_ids(Mode::Software)[1].clone();
    session.select_mode_row(Mode::Software, &current);
    session.activate_mode_row(Mode::Software, old);
    assert_eq!(
        session.shell().selection(Mode::Software),
        Some(current.as_str())
    );
    assert_eq!(session.host_review.phase, HostPhase::Idle);
    assert!(session.take_jobs().is_empty());
}

#[test]
fn directory_result_must_belong_to_the_selected_entry_not_just_the_job() {
    let data = inventory(2);
    let selected = data.entries[0].id.clone();
    let other = data.entries[1].identity.clone();
    let mut session = installed(data);
    session.select_mode_row(Mode::Software, &selected);
    session.software_preview_related(&selected);
    let mut result = deliver(session.take_jobs().pop().expect("directory request"));
    let JobResult::SoftwareRelated {
        result: Ok(preview),
        ..
    } = &mut result
    else {
        unreachable!()
    };
    preview.apps[0].identity = other;
    session.apply_job(result);
    assert!(matches!(
        &session.software_review.related().unwrap().result,
        Some(Err(reason)) if reason == "invalid_identity"
    ));
}

#[test]
fn startup_permission_failure_is_not_an_empty_inventory() {
    use crate::copy;
    use crate::software_review::SoftwareHostLoad;
    use devsweep_core::software::{
        SoftwareSourceState, SoftwareStartupListV1, SoftwareStartupLocation,
        SoftwareStartupSourceV1,
    };
    for locale in [Locale::En, Locale::ZhCn] {
        let mut review = SoftwareReview::new();
        review.apply_host_load(
            SoftwareHostLoad::Startup(SoftwareStartupListV1 {
                version: 1,
                observed_at_unix_ms: 0,
                sources: vec![SoftwareStartupSourceV1 {
                    location: SoftwareStartupLocation::MachineRun,
                    state: SoftwareSourceState::Permission,
                    reason_code: None,
                }],
                entries: vec![],
            }),
            locale,
        );
        assert!(review.incomplete());
        let message = review.lines().join(" ");
        assert!(!message.contains(copy::software_startup_empty(locale)));
        assert!(message.contains(copy::pick(locale, "permission", "权限")));
    }
}

// The initial snapshot has both vendors. Refresh removes Atlas without
// changing the identity or version of the surviving Boreal row.
fn identity_load(segment: crate::workbench::SoftwareSegment, refreshed: bool) -> SoftwareHostLoad {
    use crate::workbench::SoftwareSegment;
    use devsweep_core::software::*;

    let vendors = ["Atlas", "Boreal"];
    let remaining = &vendors[usize::from(refreshed)..];
    match segment {
        SoftwareSegment::Uninstall => {
            let mut rows = inventory(2);
            for (entry, vendor) in rows.entries.iter_mut().zip(vendors) {
                entry.display_name = Some(format!("{vendor} Editor"));
            }
            if refreshed {
                rows.entries.remove(0);
            }
            seal_inventory(&mut rows).unwrap();
            SoftwareHostLoad::Inventory(Ok(rows))
        }
        SoftwareSegment::Updates => SoftwareHostLoad::Updates(SoftwareUpdatesV1::Available {
            version: 1,
            observed_at_unix_ms: 1_700_000_000_000,
            rows: remaining
                .iter()
                .map(|vendor| SoftwareUpdateRowV1 {
                    id: format!("{vendor}.Editor"),
                    name: format!("{vendor} Editor"),
                    name_truncated: false,
                    installed_version: "1".into(),
                    available_version: "2".into(),
                    source: "winget".into(),
                    matched_software_ids: vec![],
                })
                .collect(),
        }),
        SoftwareSegment::Startup => SoftwareHostLoad::Startup(SoftwareStartupListV1 {
            version: 1,
            observed_at_unix_ms: 1_700_000_000_000,
            sources: vec![],
            entries: remaining
                .iter()
                .map(|vendor| SoftwareStartupEntryV1 {
                    id: format!("fixture-{vendor}"),
                    location: SoftwareStartupLocation::CurrentUserRun,
                    scope: SoftwareScope::CurrentUser,
                    name: format!("{vendor} Agent"),
                    state: SoftwareStartupState::Enabled,
                    toggle: SoftwareStartupToggle::Allowed,
                })
                .collect(),
        }),
        SoftwareSegment::Leftovers => unreachable!(),
    }
}

pub(crate) fn deliver_identity_snapshot(session: &mut Session, refreshed: bool) {
    let jobs = session.take_jobs();
    let [
        BackgroundJob::SoftwareHost {
            generation,
            segment,
            ..
        },
    ] = jobs.as_slice()
    else {
        panic!("expected only a Software inventory request")
    };
    assert!(session.apply_job(JobResult::SoftwareHost {
        generation: *generation,
        load: Some(identity_load(*segment, refreshed)),
    }));
}

// Full window, but no preference files, live inventory, icon paths, host
// executor or tray installation. Only simulated observations reach the view.
#[cfg(windows)]
#[test]
#[ignore = "requires an isolated interactive Windows desktop"]
fn native_software_workspace() {
    use crate::workbench::SoftwareSegment;
    let scene = std::env::var("DEVSWEEP_SOFTWARE_SCENE").expect("en:light:100:ready");
    let parts = scene.split(':').collect::<Vec<_>>();
    let [language, palette, size, scenario] = parts.as_slice() else {
        panic!("scene")
    };
    assert!(matches!(
        *scenario,
        "ready" | "partial" | "retry" | "many" | "gone"
    ));
    for segment in [
        SoftwareSegment::Uninstall,
        SoftwareSegment::Updates,
        SoftwareSegment::Startup,
    ] {
        assert!(!SoftwareReview::has_fixture(segment));
    }
    let mut session = Session::unbacked();
    session.set_locale(match *language {
        "en" => Locale::En,
        "zh" => Locale::ZhCn,
        _ => panic!("language"),
    });
    session.set_theme(match *palette {
        "light" => DesktopTheme::Light,
        "dark" => DesktopTheme::Dark,
        _ => panic!("theme"),
    });
    let scale = size.parse().unwrap();
    session.set_text_scale(scale);
    assert_eq!(session.text_scale(), scale);
    session.software_fixture = true;
    session.enable_background_jobs();
    session.show_mode(Mode::Software);
    if *scenario == "gone" {
        for segment in [
            SoftwareSegment::Uninstall,
            SoftwareSegment::Startup,
            SoftwareSegment::Updates,
        ] {
            session.software_open_segment(segment);
            deliver_identity_snapshot(&mut session, false);
        }
    }
    assert!(session.host_executor.is_none());
    crate::view::run(session);
}

pub(super) fn deliver(job: BackgroundJob) -> JobResult {
    use crate::{
        software_icons::IconResult, software_review::SoftwareHostLoad, workbench::SoftwareSegment,
    };
    use devsweep_core::software::*;
    use std::time::Duration;

    match job {
        BackgroundJob::SoftwareHost {
            generation,
            segment,
            progress,
        } => {
            let scene = std::env::var("DEVSWEEP_SOFTWARE_SCENE").unwrap();
            let load = match segment {
                _ if scene.ends_with(":gone") => identity_load(segment, true),
                SoftwareSegment::Uninstall if scene.ends_with(":retry") && generation == 1 => {
                    SoftwareHostLoad::Inventory(Err("access_denied".into()))
                }
                SoftwareSegment::Uninstall => {
                    let mut rows = inventory(if scene.ends_with(":many") {
                        10_000
                    } else {
                        104
                    });
                    for (index, row) in rows.entries.iter_mut().enumerate().skip(1) {
                        row.display_name = Some(format!("Studio Editor {index:05}"));
                    }
                    rows.entries[1].display_name = Some("Evidence Fixture".into());
                    rows.entries[1].publisher = Some("示例工作室 · Studio North".into());
                    rows.entries[1].installed_on = None;
                    rows.entries[1].version = None;
                    for index in 0..2 {
                        rows.entries[index].icon = Some(IconEvidenceV1 {
                            path: format!("synthetic-{index}.png"),
                            index: index as i32,
                        });
                    }
                    seal_inventory(&mut rows).unwrap();
                    let _ = progress.send(SoftwareHostLoad::Inventory(Ok(rows)));
                    if scene.ends_with(":partial") {
                        thread::sleep(Duration::from_millis(1200));
                        let _ = progress.send(SoftwareHostLoad::Inventory(Err(
                            "MSI: access_denied".into(),
                        )));
                    }
                    SoftwareHostLoad::InventoryFinished
                }
                SoftwareSegment::Updates => {
                    SoftwareHostLoad::Updates(SoftwareUpdatesV1::Available {
                        version: 1,
                        observed_at_unix_ms: 1_700_000_000_000,
                        rows: (0..104)
                            .map(|index| SoftwareUpdateRowV1 {
                                id: format!("Studio.Editor{index:03}"),
                                name: format!("Editor {index:03}"),
                                name_truncated: false,
                                installed_version: "1.0".into(),
                                available_version: "2.0".into(),
                                source: if index == 1 { "local" } else { "winget" }.into(),
                                matched_software_ids: vec![],
                            })
                            .collect(),
                    })
                }
                SoftwareSegment::Startup => SoftwareHostLoad::Startup(SoftwareStartupListV1 {
                    version: 1,
                    observed_at_unix_ms: 1_700_000_000_000,
                    sources: Vec::new(),
                    entries: [
                        SoftwareStartupLocation::CurrentUserRun,
                        SoftwareStartupLocation::MachineRun,
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, location)| SoftwareStartupEntryV1 {
                        id: format!("fixture-{index}"),
                        location,
                        scope: if index == 0 {
                            SoftwareScope::CurrentUser
                        } else {
                            SoftwareScope::Machine
                        },
                        name: "Studio Agent".into(),
                        state: SoftwareStartupState::Enabled,
                        toggle: if index == 0 {
                            SoftwareStartupToggle::Allowed
                        } else {
                            SoftwareStartupToggle::RequiresAdministrator
                        },
                    })
                    .collect(),
                }),
                SoftwareSegment::Leftovers => unreachable!(),
            };
            JobResult::SoftwareHost {
                generation,
                load: Some(load),
            }
        }
        BackgroundJob::SoftwareIcons {
            generation,
            cache_generation,
            requests,
        } => {
            thread::sleep(Duration::from_millis(800));
            let results = requests
                .into_iter()
                .map(|request| {
                    let bytes: &[u8] = if request.evidence.index == 0 {
                        include_bytes!("../../assets/devsweep-icon-master.png")
                    } else {
                        b"not an image"
                    };
                    let pixels = image::load_from_memory(bytes)
                        .ok()
                        .map(|image| image.thumbnail(48, 48).into_rgba8());
                    IconResult { request, pixels }
                })
                .collect();
            JobResult::SoftwareIcons {
                generation,
                cache_generation,
                results,
            }
        }
        BackgroundJob::SoftwareRelated {
            generation,
            inventory,
            id,
            ..
        } => {
            let entry = inventory.entries.iter().find(|row| row.id == id).unwrap();
            let app = SoftwareLeftoverAppV1 {
                software_id: id.clone(),
                identity: entry.identity.clone(),
                display_name: entry.display_name.clone(),
                publisher: entry.publisher.clone(),
                app_size: entry.size.clone(),
                candidates: (0..8)
                    .map(|i| SoftwareLeftoverCandidateV1 {
                        id: format!("candidate-{i}"),
                        path: PathBuf::from(format!(
                            r"C:\Synthetic\示例工作区\{}\Editor {i}\Cache",
                            "Long directory name\\".repeat(6)
                        )),
                        origin: SoftwareLeftoverOrigin::LocalAppData,
                        certainty: SoftwareLeftoverCertainty::Uncertain,
                        selected_by_default: false,
                        size: entry.size.clone(),
                    })
                    .collect(),
                read_only: vec![],
            };
            JobResult::SoftwareRelated {
                generation,
                id,
                result: Ok(SoftwareLeftoverPreviewV1 {
                    version: 1,
                    apps: vec![app],
                }),
            }
        }
        _ => panic!("no non-Software job in this fixture"),
    }
}

#[test]
#[ignore = "Release Software projection measurement on synthetic evidence"]
fn measure_software_projection() {
    use std::{hint::black_box, time::Instant};
    let rows = inventory(10_000);
    let begin = Instant::now();
    let mut session = installed(rows);
    println!("first_us={}", begin.elapsed().as_micros());
    let start = Instant::now();
    for query in ["editor 0", "editor 09", "editor 099", "editor"] {
        session.software_set_query(query);
    }
    assert_eq!(session.shell().window_row_count(Mode::Software), 9_999);
    println!("search4_us={}", start.elapsed().as_micros());
    let installs = session.shell().row_set_install_count(Mode::Software);
    let start = Instant::now();
    for _ in 0..20 {
        session.software_set_query("editor");
    }
    println!(
        "same20_us={} installs={}",
        start.elapsed().as_micros(),
        session.shell().row_set_install_count(Mode::Software) - installs
    );
    let mut count = 0;
    let start = Instant::now();
    for page in 180..200 {
        session.set_mode_row_window(Mode::Software, page * VISIBLE_ROW_CAPACITY);
        let review = session.software_review();
        for id in session.shell().visible_row_ids(Mode::Software) {
            black_box(review.item(id).unwrap());
            black_box(review.accessible_row(id, Locale::En).unwrap());
            black_box(session.software_icon(id));
            count += 1;
        }
    }
    assert_eq!(count, 960);
    println!(
        "scroll20_us={} visible={count}",
        start.elapsed().as_micros()
    );
    let start = Instant::now();
    for i in 0..5_000 {
        session.set_mode_row_window(Mode::Software, i * 48 % 9_999);
        black_box(session.shell().visible_row_ids(Mode::Software));
    }
    println!("page5000_ns={}", start.elapsed().as_nanos());
    session.set_mode_row_window(Mode::Software, 9_600);
    let start = Instant::now();
    for i in 0..2_000 {
        let id = session.shell().visible_row_ids(Mode::Software)[i % 48].clone();
        session.select_mode_row(Mode::Software, id);
    }
    println!(
        "focus2000_us={} total_us={}",
        start.elapsed().as_micros(),
        begin.elapsed().as_micros()
    );
    println!("item_probes={}", crate::software_review::ITEM_PROBES.get());
}
