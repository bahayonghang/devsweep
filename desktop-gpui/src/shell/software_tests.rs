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
