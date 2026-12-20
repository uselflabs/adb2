use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn adb2_bin() -> &'static str {
    env!("CARGO_BIN_EXE_adb2")
}

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("adb2-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A fake stock adb: prints a tag, its argv (one per line) and $FAKE_VAR, exits with $FAKE_EXIT.
fn fake_adb(dir: &Path, tag: &str) -> PathBuf {
    let p = dir.join("adb");
    std::fs::write(
        &p,
        format!(
            "#!/bin/sh\necho {tag}\nfor a in \"$@\"; do echo \"arg:$a\"; done\necho \"var:$FAKE_VAR\"\nexit ${{FAKE_EXIT:-0}}\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn run(args: &[&str], path: &str, envs: &[(&str, &str)]) -> Output {
    let mut c = Command::new(adb2_bin());
    c.args(args).env("PATH", path).env_remove("ADB2_STOCK_ADB");
    for (k, v) in envs {
        c.env(k, v);
    }
    c.output().unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

#[test]
fn version_is_reported() {
    let o = run(&["version"], "/nonexistent", &[]);
    assert!(o.status.success());
    assert_eq!(out(&o).trim(), "adb2 0.0.1");
}

#[test]
fn passthrough_forwards_argv_env_and_exit_status() {
    let d = tempdir("fwd");
    fake_adb(&d, "fake");
    let o = run(
        &["shell", "exit 7", "--json"],
        d.to_str().unwrap(),
        &[("FAKE_VAR", "hello"), ("FAKE_EXIT", "7")],
    );
    assert_eq!(o.status.code(), Some(7));
    assert_eq!(
        out(&o),
        "fake\narg:shell\narg:exit 7\narg:--json\nvar:hello\n"
    );
    assert!(o.stderr.is_empty());
}

#[test]
fn stock_env_var_takes_precedence_over_path() {
    let path_dir = tempdir("prec-path");
    fake_adb(&path_dir, "from-path");
    let env_dir = tempdir("prec-env");
    let env_adb = fake_adb(&env_dir, "from-env");
    let o = run(
        &["shell", "true"],
        path_dir.to_str().unwrap(),
        &[("ADB2_STOCK_ADB", env_adb.to_str().unwrap())],
    );
    assert!(o.status.success());
    assert!(out(&o).starts_with("from-env\n"), "{}", out(&o));
}

#[test]
fn recursion_guard_skips_self_symlinked_as_adb() {
    let self_dir = tempdir("rec-self");
    symlink(adb2_bin(), self_dir.join("adb")).unwrap();
    let fake_dir = tempdir("rec-fake");
    fake_adb(&fake_dir, "real");
    let path = format!("{}:{}", self_dir.display(), fake_dir.display());
    let o = run(&["shell", "true"], &path, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(out(&o).starts_with("real\n"), "{}", out(&o));
}

#[test]
fn missing_stock_adb_prints_one_line_and_exits_1() {
    let empty = tempdir("none");
    let o = run(&["shell", "true"], empty.to_str().unwrap(), &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    let err = String::from_utf8(o.stderr).unwrap();
    assert_eq!(err.lines().count(), 1);
    assert!(err.contains("ADB2_STOCK_ADB"));
}
