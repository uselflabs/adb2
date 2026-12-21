//! adb2-agent: started by adb2 over `exec:`, speaks `docs/agent-protocol.md` on stdin/stdout.
//! `--listen <secret-file> [--ttl <secs>]` instead becomes a resident daemon on an abstract socket.
//! `encode png-fast` is a one-shot filter (raw `screencap` in, PNG out) and does not serve.

#[cfg(unix)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--listen") {
        std::process::exit(listen_main(&args[1..]));
    }
    if args.first().map(String::as_str) == Some("encode") {
        std::process::exit(encode_main(&args[1..]));
    }
    let r = adb2_agent::serve(
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        &mut adb2_agent::sys::Sys::new(),
    );
    std::process::exit(if r.is_ok() { 0 } else { 1 });
}

/// `encode png-fast`: raw `screencap` on stdin, a PNG on stdout (`adb2_agent::pngenc`). Exit 2/3/4
/// tell the host why nothing was written; 64 is a usage error.
#[cfg(unix)]
fn encode_main(args: &[String]) -> i32 {
    if args != ["png-fast"] {
        eprintln!("usage: adb2-agent encode png-fast  (raw screencap on stdin, PNG on stdout)");
        return 64;
    }
    adb2_agent::pngenc::run(
        &mut std::io::stdin().lock(),
        &mut std::io::stdout().lock(),
        &mut std::io::stderr(),
    )
}

/// Prints one line `adb2-agent listening <socket name> <boot_id> <sha256 hex>` and exits 0 once
/// the daemon is accepting; anything else is an error message on stderr and exit 1.
#[cfg(unix)]
fn listen_main(args: &[String]) -> i32 {
    use adb2_agent::{listen, sys};
    use adb2_proto::agent::PROTOCOL_VERSION;
    use adb2_proto::auth::ServerHello;
    use std::time::Duration;
    let fail = |m: String| {
        eprintln!("adb2-agent --listen: {m}");
        1
    };
    let (mut secret_path, mut ttl) = (None, std::env::var("ADB2_AGENT_TTL_SECS").ok());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--ttl" => ttl = it.next().cloned(),
            p if secret_path.is_none() && !p.starts_with("--") => secret_path = Some(p.to_string()),
            other => return fail(format!("unexpected argument {other}")),
        }
    }
    let Some(secret_path) = secret_path else {
        return fail("usage: --listen <secret-file> [--ttl <secs>]".into());
    };
    let ttl = match ttl {
        None => listen::DEFAULT_TTL,
        Some(t) => match t.parse::<u64>() {
            Ok(s) if s > 0 => Duration::from_secs(s),
            _ => return fail(format!("bad ttl {t}")),
        },
    };
    // SAFETY: geteuid has no preconditions.
    let euid = unsafe { libc::geteuid() };
    if euid == 0 {
        return fail(
            "refusing to run as root (a file the shell user can plant would run as root)".into(),
        );
    }
    let secret = match listen::read_secret(std::path::Path::new(&secret_path)) {
        Ok(s) => s,
        Err(m) => return fail(m),
    };
    let sha = match sys::hash_self() {
        Ok(s) => s,
        Err(m) => return fail(format!("cannot hash own executable: {m}")),
    };
    let rand = match listen::random::<8>() {
        Ok(r) => r,
        Err(e) => return fail(format!("no randomness: {e}")),
    };
    let name = listen::socket_name(&sha, rand);
    // bound before the fork: a name that is taken fails here, where the starter can see it
    let listener = match listen::bind_abstract(&name) {
        Ok(l) => l,
        Err(e) => return fail(format!("bind @{name}: {e}")),
    };
    let boot_id = listen::boot_id();
    let hex: String = sha.iter().map(|b| format!("{b:02x}")).collect();
    match listen::daemonize() {
        Err(e) => return fail(format!("daemonize: {e}")),
        Ok(false) => {
            println!("adb2-agent listening {name} {boot_id} {hex}");
            return 0;
        }
        Ok(true) => {}
    }
    let cfg = listen::Config {
        secret,
        ttl,
        handshake_timeout: Duration::from_secs(2),
        allowed_uids: vec![0, 2000, euid],
        hello: ServerHello {
            version: PROTOCOL_VERSION,
            sha256: sha,
            boot_id,
            abi: adb2_agent::Backend::abi(&sys::Sys::with_sha(sha)).to_string(),
        },
    };
    let _ = listen::run(listener, cfg, move || Box::new(sys::Sys::with_sha(sha)));
    0
}

#[cfg(not(unix))]
fn main() {
    eprintln!("adb2-agent runs on Android only");
    std::process::exit(1);
}
