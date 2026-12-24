//! This native window uses the normal callback receiver, menu, popup and shell.
//! Only the notification shell, audit totals and supplied Status observations are fixtures.
use super::*;
use devsweep_core::{
    history::{CleanMovedTotalsV1, SuccessTotalV1},
    status::{AvailabilityV1, StatusSnapshotV1},
};
use windows::Win32::UI::Shell::{
    NIM_ADD, NIM_DELETE, NIM_SETVERSION, NOTIFY_ICON_MESSAGE, NOTIFYICONDATAW,
};

pub(super) fn fixture_notification(message: NOTIFY_ICON_MESSAGE, _: &NOTIFYICONDATAW) -> bool {
    let name = match message {
        NIM_ADD => "add",
        NIM_SETVERSION => "version",
        NIM_DELETE => "delete",
        _ => "focus",
    };
    println!("tray-shell {name}");
    static VERSION_SET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if message == NIM_SETVERSION
        && VERSION_SET.swap(true, std::sync::atomic::Ordering::Relaxed)
        && std::env::var_os("DEVSWEEP_TRAY_FAIL_REBUILD").is_some()
    {
        println!("tray-shell version refused");
        return false;
    }
    true
}

/// WM_APP + 54 on the test-only tray receiver; no timer or control file.
pub(super) fn control(command: usize, main: WindowHandle<ShellView>, cx: &mut App) {
    match command {
        1 => event_received(Event::Open, cx),
        9 => {
            if let Ok(shell) = main.read(cx) {
                shell.session.status_replay_report();
            }
        }
        11 => event_received(Event::Exit, cx),
        2..=8 | 10 => {
            let _ = main.update(cx, |shell, window, cx| {
                let session = &mut shell.session;
                match command {
                    2 => {
                        assert!(tray::hide(window));
                        cx.global::<Runtime>().tray.set_tucked(true);
                        session.status_set_main_visible(false);
                    }
                    3 => window.minimize_window(),
                    4 => session.status_pause(),
                    5 => session.status_resume(),
                    6 | 7 => session.status_replay_tick(command == 7),
                    8 => session.status_replay_step(),
                    10 => session.status_replay_end(),
                    _ => unreachable!(),
                }
                if matches!(command, 4 | 5) {
                    if let Some(generation) = session.take_status_poll_request() {
                        shell.start_status_poll(generation, cx);
                    }
                    cx.notify();
                }
            });
        }
        _ => panic!("unknown tray receipt command"),
    }
}

pub(super) fn totals() -> HistoryTotalsV1 {
    HistoryTotalsV1 {
        clean: CleanMovedTotalsV1 {
            known_bytes: 128_000_000,
            unknown_records: 1,
            lower_bound: true,
        },
        software: SuccessTotalV1 {
            succeeded: 3,
            lower_bound: false,
        },
        optimize: SuccessTotalV1 {
            succeeded: 7,
            lower_bound: false,
        },
    }
}

#[test]
#[ignore = "opens a fixture-only review window on the private desktop selected by the receipt harness"]
fn native_tray_receipt() {
    let Ok(scene) = std::env::var("DEVSWEEP_NATIVE_TRAY_RECEIPT") else {
        return;
    };
    let mut fields = scene.split(':');
    let language = fields.next().expect("en|zh");
    let theme = fields.next().expect("dark|light");
    let scale = fields.next().unwrap_or("100").parse::<u8>().unwrap();
    assert!(matches!(scale, 100 | 110 | 125));
    let ticking = match fields.next().unwrap_or("fixed") {
        "fixed" => false,
        "live" => true,
        _ => panic!("expected fixed or live"),
    };
    assert!(fields.next().is_none());
    let locale = match language {
        "en" => copy::Locale::En,
        "zh" => copy::Locale::ZhCn,
        _ => panic!("unknown language"),
    };
    let theme = match theme {
        "dark" => DesktopTheme::Dark,
        "light" => DesktopTheme::Light,
        _ => panic!("unknown theme"),
    };
    let mut session = Session::unbacked();
    session.set_locale(locale);
    session.set_theme(theme);
    session.set_text_scale(scale);
    session.show_mode(Mode::Status);
    let mut sample: StatusSnapshotV1 = serde_json::from_str(include_str!(
        "../../../../crates/devsweep-cli/tests/fixtures/status/snapshot.json"
    ))
    .unwrap();
    if let AvailabilityV1::Partial { value, .. } = &mut sample.processes {
        let seed = value.items[0].clone();
        value.items = (1..=6)
            .map(|id| {
                let mut p = seed.clone();
                p.name = format!("fixture-{}.exe", id.max(2));
                p.pid = id + 32;
                p.cpu_basis_points_of_one_logical_core = 3300 - id * 450;
                if id == 1 && std::env::var_os("DEVSWEEP_TRAY_CPU_FIXTURE").is_some() {
                    p.name = "Render Worker.exe".into();
                    p.cpu_basis_points_of_one_logical_core = 9400;
                    p.sustained_cpu_since_unix_ms = Some(1_788_019_180_000);
                }
                p
            })
            .collect();
        value.returned_count = 6;
    }
    let root = std::env::temp_dir().join(format!("devsweep-tray-native-{}", std::process::id()));
    std::fs::create_dir(&root).expect("new owned fixture directory");
    let files = crate::preferences::PreferenceFiles::new(
        root.join("settings"),
        root.join("protection.json"),
    );
    session.install_tray_fixture(sample, files);
    session.status_replay_tick(ticking);
    if std::env::var("DEVSWEEP_TRAY_RESIDENT").as_deref() == Ok("1") {
        session.set_close_to_tray(true);
        session
            .save_settings()
            .expect("private close-to-tray setting");
        assert!(session.close_to_tray());
    }
    super::super::run(session);
    std::fs::remove_dir_all(root).expect("release owned fixture directory");
}
