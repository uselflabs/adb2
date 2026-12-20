//! Native commands. `try_run` returns `None` to decline, and the caller then runs stock adb with
//! the original argv.
//!
//! The decline boundary is the shell service request. Before it is written nothing can have run on
//! the device (server down, FAIL from `host:tport`, no `shell_v2`, a setup timeout), so stock may
//! take over and print its own message. From the request on adbd may already have forked the
//! command (it starts it before sending READY, adb.cpp:529-543), so a failure there is ours:
//! `error: <msg>` and exit 1, as stock's `RemoteShell` does (`commandline.cpp:649-651`).

use crate::opts::{self, Plan};
use crate::via;
use adb2_core::transport::Server;
use std::ffi::OsString;
use std::process::ExitCode;

pub fn try_run(args: &[OsString]) -> Option<ExitCode> {
    let Plan::Native(n) = opts::plan(args, &|k| std::env::var_os(k)) else {
        return None;
    };
    let term = std::env::var("TERM").ok();
    let session = match Server::new(n.server).open_shell(&n.selector, term.as_deref(), &n.command) {
        Ok(s) => s,
        Err(e) if e.command_may_have_started() => {
            via::note("native");
            eprintln!("error: {e}");
            return Some(ExitCode::from(1));
        }
        Err(_) => return None,
    };
    via::note("native");
    let stdout = std::io::stdout();
    let stderr = std::io::stderr();
    let code = session
        .run(
            std::io::stdin(),
            &mut stdout.lock(),
            &mut stderr.lock(),
            n.stop_on_write_error,
        )
        .unwrap_or(1);
    Some(ExitCode::from(code as u8))
}
