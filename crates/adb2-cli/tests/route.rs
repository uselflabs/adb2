//! Route table, global `--via` and `help --json` (ticket #33). No device: a counting TCP listener
//! stands in for the adb server (so "stock was forced" means zero connections), and a shell stub
//! named `adb` records the argv stock would have received.
#![cfg(unix)]

use serde_json::Value;
use std::io::Write;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn stock_dir(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("adb2-route-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("adb");
    std::fs::write(
        &p,
        "#!/bin/sh\necho STOCK\nfor a in \"$@\"; do echo \"arg:$a\"; done\nexit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    Tmp(d)
}

/// A server port that counts connections and closes each at once.
fn counting_server() -> (u16, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let n = Arc::new(AtomicUsize::new(0));
    let n2 = n.clone();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            n2.fetch_add(1, Ordering::SeqCst);
            drop(c);
        }
    });
    (port, n)
}

fn adb2(args: &[&str], port: u16, stock: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_adb2"))
        .args(args)
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_SERIAL")
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_STOCK_ADB")
        .env("HOME", "/nonexistent-home") // no real SDK adb may be found (#105)
        .env_remove("ANDROID_HOME")
        .env("LOCALAPPDATA", "/nonexistent-localappdata")
        .env_remove("ANDROID_SDK_ROOT")
        .env_remove("ADB2_TIMEOUT_MS")
        .env("ANDROID_ADB_SERVER_PORT", port.to_string())
        .env("PATH", stock)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}
fn json(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}", out(o)))
}

#[test]
fn via_stock_runs_stock_with_the_flag_removed_and_never_touches_the_server() {
    let s = stock_dir("stock");
    let (port, n) = counting_server();
    for args in [
        vec!["--via", "stock", "shell", "true"],
        vec!["--via=stock", "shell", "true"],
    ] {
        let o = adb2(&args, port, &s.0);
        assert_eq!(out(&o), "STOCK\narg:shell\narg:true\n", "{args:?}: {o:?}");
    }
    assert_eq!(
        n.load(Ordering::SeqCst),
        0,
        "stock was forced: no native connection"
    );
}

#[test]
fn via_after_the_subcommand_is_the_commands_own_argument() {
    let s = stock_dir("after");
    let (port, _) = counting_server();
    let o = adb2(&["install", "--via", "native"], port, &s.0);
    assert_eq!(out(&o), "STOCK\narg:install\narg:--via\narg:native\n");
}

#[test]
fn via_native_without_a_native_path_is_a_usage_error_and_stock_does_not_run() {
    let s = stock_dir("native");
    let (port, _) = counting_server();
    let o = adb2(&["--via", "native", "install", "a.apk"], port, &s.0);
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert!(out(&o).is_empty(), "stock must not run: {}", out(&o));
    assert!(
        err(&o).contains("--via native") && err(&o).contains("install"),
        "{}",
        err(&o)
    );
    let o = adb2(
        &["--json", "--via", "native", "install", "a.apk"],
        port,
        &s.0,
    );
    assert_eq!(o.status.code(), Some(2));
    let j = json(&o);
    assert_eq!(j["ok"], false);
    assert_eq!(j["error"]["kind"], "usage");
    assert_eq!(j["status"], 2);
    assert!(j.get("via").is_none(), "nothing ran: {j}");
}

#[test]
fn via_native_never_falls_back_to_stock_when_the_native_attempt_fails() {
    let s = stock_dir("nofallback");
    let (port, n) = counting_server(); // closes at once: setup fails, auto would hand over to stock
    let auto = adb2(&["shell", "true"], port, &s.0);
    assert!(
        out(&auto).starts_with("STOCK"),
        "control: auto falls back: {auto:?}"
    );
    let o = adb2(&["--via", "native", "shell", "true"], port, &s.0);
    assert!(!out(&o).contains("STOCK"), "{o:?}");
    assert_eq!(o.status.code(), Some(1), "{o:?}");
    assert!(err(&o).contains("native"), "{}", err(&o));
    assert!(n.load(Ordering::SeqCst) >= 2);
    let o = adb2(&["--json", "--via", "native", "shell", "true"], port, &s.0);
    let j = json(&o);
    assert_eq!(j["ok"], false);
    assert!(
        j["error"]["message"].as_str().unwrap().contains("native"),
        "{j}"
    );
    assert!(!out(&o).contains("STOCK"));
}

#[test]
fn via_values_are_checked_and_agent_needs_an_agent_path() {
    let s = stock_dir("bad");
    let (port, _) = counting_server();
    for args in [
        vec!["--via", "bogus", "shell", "true"],
        vec!["--via"],
        vec!["--via=", "devices"],
    ] {
        let o = adb2(&args, port, &s.0);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {o:?}");
        assert!(err(&o).contains("--via"), "{args:?}: {}", err(&o));
        let mut j = vec!["--json"];
        j.extend(&args);
        let o = adb2(&j, port, &s.0);
        assert_eq!(json(&o)["error"]["kind"], "usage", "{j:?}");
    }
    let o = adb2(&["--via", "agent", "shell", "true"], port, &s.0);
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert!(err(&o).contains("agent"));
}

#[test]
fn json_via_stock_reports_why_stock_served_a_native_command() {
    let s = stock_dir("json");
    let (port, n) = counting_server();
    let o = adb2(&["--json", "--via", "stock", "shell", "true"], port, &s.0);
    let j = json(&o);
    assert_eq!(j["via"], "stock-adb", "{j}");
    assert_eq!(j["fallback_reason"], "--via stock");
    assert_eq!(j["stdout"], "STOCK\narg:shell\narg:true\n");
    assert_eq!(n.load(Ordering::SeqCst), 0);
    // a command whose route is stock anyway has nothing to explain
    let o = adb2(&["--json", "--via", "stock", "get-state"], port, &s.0);
    assert!(json(&o).get("fallback_reason").is_none());
}

#[test]
fn via_stock_agent_getprop_runs_the_written_recipe() {
    let s = stock_dir("recipe");
    let (port, n) = counting_server();
    let o = adb2(
        &[
            "-s", "X", "--via", "stock", "agent", "getprop", "ro.a", "ro.b",
        ],
        port,
        &s.0,
    );
    assert_eq!(
        out(&o),
        "STOCK\narg:-s\narg:X\narg:shell\narg:getprop ro.a; getprop ro.b\n",
        "{o:?}"
    );
    assert_eq!(n.load(Ordering::SeqCst), 0);
    // a name that would break the recipe is refused, not interpreted by a remote shell
    let o = adb2(
        &["--via", "stock", "agent", "getprop", "a;reboot"],
        port,
        &s.0,
    );
    assert_eq!(o.status.code(), Some(2), "{o:?}");
}

#[test]
fn via_stock_for_adb2_only_commands_without_a_recipe_is_a_usage_error() {
    let s = stock_dir("serve");
    let (port, _) = counting_server();
    let o = adb2(&["--via", "stock", "serve", "--stdio"], port, &s.0);
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert!(err(&o).contains("serve"));
}

fn help_doc() -> (Vec<u8>, Value) {
    let s = stock_dir("help");
    let (port, n) = counting_server();
    let o = adb2(&["help", "--json"], port, &s.0);
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(n.load(Ordering::SeqCst), 0, "help needs no server");
    (o.stdout.clone(), json(&o))
}

#[test]
fn help_json_is_a_small_stable_schema_versioned_document() {
    let (raw, j) = help_doc();
    assert!(raw.len() <= 8 * 1024, "{} bytes", raw.len());
    assert_eq!(j["schema"], 1);
    assert_eq!(j["op"], "help");
    assert_eq!(j["ok"], true);
    let cmds = j["commands"].as_array().unwrap();
    let names: Vec<&str> = cmds.iter().map(|c| c["name"].as_str().unwrap()).collect();
    for want in [
        "shell",
        "exec-out",
        "devices",
        "serve",
        "agent getprop",
        "help",
        "*",
    ] {
        assert!(names.contains(&want), "{want} missing from {names:?}");
    }
    for c in cmds {
        for k in [
            "route", "via", "args", "exit", "examples", "stock", "summary",
        ] {
            assert!(c.get(k).is_some(), "{} lacks {k}", c["name"]);
        }
        // `help` and the agent lifecycle controls have no stock counterpart to be faster than
        let lifecycle = ["help", "agent up", "agent down", "agent status"];
        if c["route"] != "stock" && !lifecycle.contains(&c["name"].as_str().unwrap()) {
            let ev = &c["evidence"];
            for k in ["emulator", "usb"] {
                assert!(
                    ev[k][0]
                        .as_str()
                        .is_some_and(|e| e.starts_with("bench/results/")),
                    "{c}"
                );
            }
        }
    }
    assert!(j["exit_codes"].as_array().unwrap().len() >= 6);
    // stable: two runs differ only in duration_ms
    let (_, j2) = help_doc();
    let strip = |mut v: Value| {
        v.as_object_mut().unwrap().remove("duration_ms");
        v
    };
    assert_eq!(strip(j), strip(j2));
}

#[test]
fn json_help_is_the_same_document_and_plain_help_is_still_stock() {
    let s = stock_dir("plain");
    let (port, _) = counting_server();
    let a = json(&adb2(&["help", "--json"], port, &s.0));
    let b = json(&adb2(&["--json", "help"], port, &s.0));
    assert_eq!(a["commands"], b["commands"]);
    let o = adb2(&["help"], port, &s.0);
    assert_eq!(
        out(&o),
        "STOCK\narg:help\n",
        "plain `adb2 help` is stock's text"
    );
}

#[test]
fn serve_answers_rpc_discover_with_the_same_commands() {
    let (_, j) = help_doc();
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .args(["serve", "--stdio"])
        .env("ANDROID_ADB_SERVER_PORT", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    c.stdin
        .take()
        .unwrap()
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"rpc.discover\"}\n")
        .unwrap();
    let o = c.wait_with_output().unwrap();
    let r: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(r["result"]["commands"], j["commands"]);
}

// ---- review of #85 ---------------------------------------------------------------------------

#[test]
fn bad_timeout_or_repeated_options_are_usage_errors_even_for_help() {
    let s = stock_dir("usage");
    let (port, _) = counting_server();
    for args in [
        vec!["--timeout", "0", "help", "--json"],
        vec!["--json", "--timeout", "abc", "help"],
        vec!["--via", "stock", "--via", "native", "devices"],
        vec!["--timeout", "5", "--timeout", "6", "devices"],
        vec!["--via=stock", "--via=stock", "devices"],
    ] {
        let o = adb2(&args, port, &s.0);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {o:?}");
    }
}

#[test]
fn agent_getprop_defaults_to_stock_and_the_agent_needs_via_agent() {
    let s = stock_dir("default");
    let (port, n) = counting_server();
    let o = adb2(&["-s", "X", "agent", "getprop", "ro.a"], port, &s.0);
    assert_eq!(
        out(&o),
        "STOCK\narg:-s\narg:X\narg:shell\narg:getprop ro.a\n",
        "{o:?}"
    );
    assert_eq!(n.load(Ordering::SeqCst), 0);
    let o = adb2(&["--json", "agent", "getprop", "ro.a"], port, &s.0);
    let j = json(&o);
    assert_eq!(j["via"], "stock-adb", "{j}");
    assert!(j["fallback_reason"].is_string());
    let o = adb2(&["--via", "agent", "agent", "getprop", "ro.a"], port, &s.0);
    assert!(
        n.load(Ordering::SeqCst) > 0,
        "--via agent must try the agent: {o:?}"
    );
}

#[test]
fn the_stock_recipe_refuses_names_it_would_drop_and_keeps_the_ones_init_allows() {
    let s = stock_dir("names");
    let (port, _) = counting_server();
    for bad in ["-x", "a b", "", "a;b", "$(x)"] {
        let o = adb2(&["agent", "getprop", bad], port, &s.0);
        assert_eq!(o.status.code(), Some(2), "{bad:?}: {o:?}");
        let o = adb2(&["--via", "agent", "agent", "getprop", bad], port, &s.0);
        assert_eq!(o.status.code(), Some(2), "agent path {bad:?}: {o:?}");
    }
    let o = adb2(&["agent", "getprop", "persist.a:b@c-d_e.f"], port, &s.0);
    assert_eq!(
        out(&o),
        "STOCK\narg:shell\narg:getprop persist.a:b@c-d_e.f\n",
        "{o:?}"
    );
    use std::os::unix::ffi::OsStrExt;
    let o = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .args(["agent", "getprop"])
        .arg(std::ffi::OsStr::from_bytes(b"a\xffb"))
        .env("PATH", &s.0)
        .env("ANDROID_ADB_SERVER_PORT", port.to_string())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2), "{o:?}");
}

#[test]
fn help_exit_statuses_are_real_contract_statuses() {
    let (_, j) = help_doc();
    let real: Vec<u64> = j["exit_codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["status"].as_u64().unwrap())
        .collect();
    for c in j["commands"].as_array().unwrap() {
        for st in c["exit"].as_array().unwrap() {
            assert!(
                real.contains(&st.as_u64().unwrap()),
                "{}: {st} is not in exit_codes {real:?}",
                c["name"]
            );
        }
    }
    let help = j["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "help")
        .unwrap();
    assert!(help.get("evidence").is_none(), "help is not a speed route");
}

// ---- second review of #85 ---------------------------------------------------------------------

/// A stock stand-in that runs the recipe's script against a fake `getprop`.
fn getprop_stock(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("adb2-route-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("adb");
    std::fs::write(
        &p,
        r#"#!/bin/sh
getprop() { case "$1" in ro.a) echo A;; ro.multi) printf 'l1\nl2\n';; ro.b) echo B;; *) echo;; esac; }
for a in "$@"; do last="$a"; done
eval "$last"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    Tmp(d)
}

#[test]
fn json_agent_getprop_has_one_shape_on_the_stock_route_too() {
    let s = getprop_stock("shape");
    let (port, n) = counting_server();
    let o = adb2(
        &[
            "--json",
            "-s",
            "X",
            "agent",
            "getprop",
            "ro.a",
            "ro.multi",
            "ro.missing",
            "ro.b",
        ],
        port,
        &s.0,
    );
    let j = json(&o);
    assert_eq!(j["op"], "agent getprop", "{j}");
    assert_eq!(j["ok"], true, "{j}");
    assert_eq!(j["via"], "stock-adb");
    assert_eq!(j["serial"], "X");
    assert_eq!(
        j["values"],
        serde_json::json!({"ro.a":"A","ro.multi":"l1\nl2","ro.missing":"","ro.b":"B"}),
        "{j}"
    );
    assert!(j["fallback_reason"].is_string());
    assert!(
        j.get("stdout").is_none() && j.get("exit_code").is_none(),
        "{j}"
    );
    assert_eq!(n.load(Ordering::SeqCst), 0);
}

#[test]
fn a_device_option_after_the_names_is_in_the_stock_envelope_and_argv() {
    let s = stock_dir("trail");
    let (port, _) = counting_server();
    for (args, key, want) in [
        (
            vec!["--json", "agent", "getprop", "ro.a", "-s", "SER"],
            "serial",
            serde_json::json!("SER"),
        ),
        (
            vec![
                "--json", "-s", "SER", "agent", "getprop", "ro.a", "-s", "SER",
            ],
            "serial",
            serde_json::json!("SER"),
        ),
        (
            vec!["--json", "agent", "getprop", "ro.a", "-t", "3"],
            "transport_id",
            serde_json::json!(3),
        ),
    ] {
        let j = json(&adb2(&args, port, &s.0));
        assert_eq!(j["op"], "agent getprop", "{args:?}: {j}");
        assert_eq!(j[key], want, "{args:?}: {j}");
    }
    let o = adb2(&["agent", "getprop", "ro.a", "-s", "SER"], port, &s.0);
    assert!(
        out(&o).contains("arg:-s\narg:SER\narg:shell"),
        "{}",
        out(&o)
    );
}

#[test]
fn the_recipe_conflict_check_does_not_depend_on_the_server_options() {
    let s = stock_dir("conflict");
    let (port, _) = counting_server();
    let o = adb2(
        &[
            "-L",
            "localfilesystem:/x",
            "-s",
            "A",
            "agent",
            "getprop",
            "ro.a",
            "-s",
            "B",
        ],
        port,
        &s.0,
    );
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert!(out(&o).is_empty(), "stock must not run: {}", out(&o));
}

#[test]
fn property_names_follow_inits_dot_rules() {
    let s = stock_dir("dots");
    let (port, _) = counting_server();
    for bad in ["a..b", ".a", "a."] {
        let o = adb2(&["agent", "getprop", bad], port, &s.0);
        assert_eq!(o.status.code(), Some(2), "{bad}: {o:?}");
    }
    let o = adb2(&["agent", "getprop", "a.b.c"], port, &s.0);
    assert!(out(&o).contains("arg:getprop a.b.c"), "{o:?}");
}

/// Top-level object keys, in order, scanned without collapsing duplicates (#93).
fn top_level_keys(raw: &[u8]) -> Vec<String> {
    serde_json::from_slice::<Value>(raw).expect("envelope is one JSON object");
    let (mut keys, mut depth, mut i) = (Vec::new(), 0usize, 0usize);
    while i < raw.len() {
        match raw[i] {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth -= 1,
            b'"' => {
                let start = i + 1;
                i += 1;
                while raw[i] != b'"' {
                    i += if raw[i] == b'\\' { 2 } else { 1 };
                }
                if depth == 1 && raw[i + 1] == b':' {
                    keys.push(String::from_utf8_lossy(&raw[start..i]).into_owned());
                }
            }
            _ => {}
        }
        i += 1;
    }
    keys
}

#[test]
fn agent_getprop_envelope_has_no_duplicate_keys_on_any_route() {
    let s = getprop_stock("dupkeys");
    let (port, _) = counting_server();
    let routes: [&[&str]; 4] = [
        &[],
        &["--via", "stock"],
        &["--via", "agent"],
        &["--via", "native"],
    ];
    for via in routes {
        let mut args = vec!["--json", "-s", "X"];
        args.extend_from_slice(via);
        args.extend(["agent", "getprop", "ro.a"]);
        let o = adb2(&args, port, &s.0);
        let keys = top_level_keys(&o.stdout);
        let mut seen = std::collections::HashSet::new();
        for k in &keys {
            assert!(
                seen.insert(k),
                "{args:?}: duplicate key {k:?} in {keys:?}: {}",
                out(&o)
            );
        }
    }
}
