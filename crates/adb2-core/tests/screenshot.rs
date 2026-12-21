//! `adb2_core::screenshot::capture_png` against the fake device in `support/shot_device.rs`.

#[path = "support/shot_device.rs"]
mod shot_device;

use adb2_core::agent::{AgentError, remote_path};
use adb2_core::screenshot::{ShotError, capture_png, capture_warm, load_bins, remove_own_parts};
use adb2_core::transport::{Deadline, Server};
use adb2_proto::smart::Selector;
use shot_device::*;
use std::time::Duration;

fn sel() -> Selector {
    Selector::Serial("fake".into())
}
fn dl() -> Deadline {
    Deadline::after(Duration::from_secs(10))
}
fn bin_for(_: &str) -> Option<Vec<u8>> {
    Some(BIN.to_vec())
}

fn pushes(f: &Fake) -> usize {
    let log = f.dev.log.lock().unwrap();
    log.iter()
        .filter(|s| s.starts_with("shell,v2,raw:head -c"))
        .count()
}

fn decode(png_bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut r = png::Decoder::new(std::io::Cursor::new(png_bytes))
        .read_info()
        .unwrap();
    let mut buf = vec![0; r.output_buffer_size()];
    let i = r.next_frame(&mut buf).unwrap();
    buf.truncate(i.buffer_size());
    (i.width, i.height, buf)
}

#[test]
fn a_cold_shot_deploys_the_agent_and_returns_the_frame_as_png() {
    let f = start();
    *f.dev.raw.lock().unwrap() = frame_2x2();
    let shot = capture_png(&Server::new(f.addr), &sel(), &bin_for, dl()).unwrap();
    assert!(shot.pushed);
    assert_eq!((shot.width, shot.height), (2, 2));
    let (w, h, px) = decode(&shot.png);
    assert_eq!((w, h), (2, 2));
    assert_eq!(px, frame_2x2()[16..]);
    let last = f.dev.log.lock().unwrap().last().unwrap().clone();
    assert!(last.starts_with("shell,v2,raw:"), "{last}");
    assert!(
        last.contains(&format!("screencap | {} encode png-fast", remote_path(BIN))),
        "{last}"
    );
}

#[test]
fn a_warm_shot_does_not_push_again() {
    let f = start();
    *f.dev.raw.lock().unwrap() = frame_2x2();
    let srv = Server::new(f.addr);
    assert!(capture_png(&srv, &sel(), &bin_for, dl()).unwrap().pushed);
    assert!(!capture_png(&srv, &sel(), &bin_for, dl()).unwrap().pushed);
    assert_eq!(pushes(&f), 1);
}

#[test]
fn a_cut_short_screencap_is_an_error_and_never_a_png() {
    let f = start();
    let mut raw = frame_2x2();
    raw.truncate(20);
    *f.dev.raw.lock().unwrap() = raw;
    *f.dev.screencap_stderr.lock().unwrap() = b"screencap: could not capture\n".to_vec();
    match capture_png(&Server::new(f.addr), &sel(), &bin_for, dl()) {
        Err(ShotError::Encoder {
            exit: Some(2),
            stderr,
        }) => {
            assert!(stderr.contains("screencap: could not capture"), "{stderr}");
            assert!(
                stderr.contains("needs 16 pixel bytes, input has 4"),
                "{stderr}"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_format_the_encoder_is_not_verified_for_is_exit_3() {
    let f = start();
    let mut raw = frame_2x2();
    raw[8] = 2; // RGBX_8888
    *f.dev.raw.lock().unwrap() = raw;
    match capture_png(&Server::new(f.addr), &sel(), &bin_for, dl()) {
        Err(ShotError::Encoder { exit: Some(3), .. }) => {}
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_agent_that_cannot_run_is_an_encoder_error_with_the_shells_words() {
    let f = start();
    *f.dev.raw.lock().unwrap() = frame_2x2();
    *f.dev.force_exit.lock().unwrap() = Some(126);
    match capture_png(&Server::new(f.addr), &sel(), &bin_for, dl()) {
        Err(ShotError::Encoder {
            exit: Some(126), ..
        }) => {}
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_device_without_shell_v2_is_declined_before_anything_runs() {
    let f = start();
    *f.dev.no_v2.lock().unwrap() = true;
    assert!(matches!(
        capture_png(&Server::new(f.addr), &sel(), &bin_for, dl()),
        Err(ShotError::NoShellV2)
    ));
    let log = f.dev.log.lock().unwrap();
    assert!(
        !log.iter()
            .any(|s| s.starts_with("shell,") || s.starts_with("exec:")),
        "{log:?}"
    );
}

#[test]
fn a_root_adbd_never_runs_the_agent() {
    let f = start();
    *f.dev.raw.lock().unwrap() = frame_2x2();
    *f.dev.uid0.lock().unwrap() = true;
    assert!(matches!(
        capture_png(&Server::new(f.addr), &sel(), &bin_for, dl()),
        Err(ShotError::Agent(AgentError::Unsupported(_)))
    ));
    // the guard is inside the one command: no ABI query, no deploy, no second service
    assert_eq!(device_services(&f.dev).len(), 1);
}

#[test]
fn an_abi_without_an_agent_binary_is_no_binary() {
    let f = start();
    *f.dev.abi.lock().unwrap() = Some("armeabi-v7a".into());
    assert!(matches!(
        capture_png(&Server::new(f.addr), &sel(), &bin_for, dl()),
        Err(ShotError::Agent(AgentError::NoBinary(a))) if a == "armeabi-v7a"
    ));
}

fn bins() -> Vec<Vec<u8>> {
    load_bins(&bin_for)
}

#[test]
fn a_warm_shot_is_one_device_service() {
    let f = start();
    *f.dev.raw.lock().unwrap() = frame_2x2();
    preinstall(&f.dev);
    let shot = capture_warm(&Server::new(f.addr), &sel(), &bins(), dl()).unwrap();
    assert!(!shot.pushed);
    let svc = device_services(&f.dev);
    assert_eq!(svc.len(), 1, "{svc:?}");
    assert!(svc[0].starts_with("shell,v2,raw:"), "{svc:?}");
}

#[test]
fn a_missing_stale_or_foreign_agent_is_a_miss_and_nothing_of_it_runs() {
    let f = start();
    *f.dev.raw.lock().unwrap() = frame_2x2();
    let srv = Server::new(f.addr);
    assert!(matches!(
        capture_warm(&srv, &sel(), &bins(), dl()),
        Err(ShotError::AgentMissing { .. })
    ));
    // present but another size (truncated, or an older build under the same name)
    f.dev
        .fs
        .lock()
        .unwrap()
        .insert(remote_path(BIN), b"short".to_vec());
    assert!(matches!(
        capture_warm(&srv, &sel(), &bins(), dl()),
        Err(ShotError::AgentMissing { .. })
    ));
    // right size, owned by someone else
    preinstall(&f.dev);
    f.dev.foreign.lock().unwrap().push(remote_path(BIN));
    assert!(matches!(
        capture_warm(&srv, &sel(), &bins(), dl()),
        Err(ShotError::AgentMissing { .. })
    ));
    // each miss was one service, and none produced output
    assert_eq!(device_services(&f.dev).len(), 3);
}

#[test]
fn a_root_adbd_is_refused_by_the_command_itself() {
    let f = start();
    preinstall(&f.dev);
    *f.dev.uid0.lock().unwrap() = true;
    assert!(matches!(
        capture_warm(&Server::new(f.addr), &sel(), &bins(), dl()),
        Err(ShotError::Agent(AgentError::Unsupported(_)))
    ));
}

#[test]
fn a_command_that_cannot_be_executed_counts_as_a_miss() {
    let f = start();
    preinstall(&f.dev);
    *f.dev.force_exit.lock().unwrap() = Some(126);
    assert!(matches!(
        capture_warm(&Server::new(f.addr), &sel(), &bins(), dl()),
        Err(ShotError::AgentMissing { exit: 126, .. })
    ));
}

#[test]
fn an_interrupted_install_removes_only_this_processs_part_files() {
    let f = start();
    remove_own_parts(&Server::new(f.addr), &sel(), dl());
    let svc = device_services(&f.dev);
    let want = format!("/data/local/tmp/adb2-agent-*.part.{}.*", std::process::id());
    assert!(
        svc.len() == 1 && svc[0].starts_with("exec:rm -f ") && svc[0].contains(&want),
        "{svc:?}"
    );
}
