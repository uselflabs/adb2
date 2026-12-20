//! Native commands. `try_run` returns `None` to decline, and the caller then runs stock adb with
//! the original argv. A decline can only happen before the command has started on the device:
//! once the shell service is open the run is ours to finish.

use crate::opts::{self, Plan};
use adb2_core::transport::Server;
use std::ffi::OsString;
use std::process::ExitCode;

pub fn try_run(args: &[OsString]) -> Option<ExitCode> {
    let Plan::Native(n) = opts::plan(args, &|k| std::env::var_os(k)) else {
        return None;
    };
    let term = std::env::var("TERM").ok();
    // Any failure before the service opens (server down, FAIL, missing shell_v2, timeout) goes to
    // stock, which then prints its own message and status. Nothing has run on the device yet.
    let session = Server::new(n.server)
        .open_shell(&n.selector, term.as_deref(), &n.command)
        .ok()?;
    crate::via::note("native");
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
