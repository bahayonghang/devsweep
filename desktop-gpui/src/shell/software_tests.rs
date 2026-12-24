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
    let generation = session.software_job.unwrap();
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
            .join(" ")
            .contains("no longer")
    );
    assert!(session.confirmation().is_none());
    session.software_refresh();
    assert!(session.apply_job(JobResult::SoftwareHost {
        generation: session.software_job.unwrap(),
        load: Some(SoftwareHostLoad::Inventory(Err("access_denied".into()))),
    }));
    let failure = session.software_review().lines().join(" ");
    assert!(!failure.contains(crate::copy::software_empty_title(Locale::En)));
    assert!(failure.contains("access_denied"));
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
        SoftwareHostLoad::Inventory(Err("MSI unavailable".into())),
        Locale::En,
    );
    assert_eq!(review.item(&id).unwrap().name, "Editor 00001");
    assert!(review.lines().join(" ").contains("MSI unavailable"));
    assert!(
        !review
            .lines()
            .join(" ")
            .contains(crate::copy::software_empty_title(Locale::En))
    );
    assert!(review.begin_related(&id, Locale::En).is_some());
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
