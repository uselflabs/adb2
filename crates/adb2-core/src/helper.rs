//! Shared plumbing of the multi-call helpers (`info`, `settings`): one recipe is a list of named
//! shell commands. Stock runs them as one `adb shell` call each; the fast path runs them all in a
//! single shell call and splits the output again ([`script`], [`parse_sections`]). Both routes end
//! in the same `Vec<Section>`, so one parser serves both and the results can be compared.

/// What one named command printed on stdout and the exit status it ended with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub stdout: Vec<u8>,
    pub code: i32,
}

impl Section {
    /// Stdout as text, lossy, without its trailing newline (the shell's own, as `$(...)` drops it).
    pub fn text(&self) -> String {
        let s = String::from_utf8_lossy(&self.stdout);
        s.trim_end_matches('\n').to_owned()
    }
}

/// POSIX single quoting: `'...'` with each `'` written as `'\''`.
pub fn quote(v: &str) -> String {
    format!("'{}'", v.replace('\'', "'\\''"))
}

/// One shell script that runs every `(name, command)` in order, each in a subshell (an `exit` in a
/// command ends only that command), and brackets each stdout with
/// marker lines, `<sentinel> B <name>` before and `<sentinel> E <name> <exit status>` after. A
/// newline is added before the end marker, so output without a trailing newline is exact. Stderr
/// is dropped. `name` must be `[a-z0-9_]+` and `sentinel` a token no command prints (a per-run
/// nonce); commands are trusted shell text (callers quote anything user-supplied).
pub fn script(sentinel: &str, cmds: &[(&str, &str)]) -> String {
    let mut s = String::new();
    for (name, cmd) in cmds {
        s.push_str(&format!(
            "echo '{sentinel} B {name}'; ( {cmd}\n) 2>/dev/null; c=$?; echo; echo \"{sentinel} E {name} $c\"; "
        ));
    }
    s
}

/// Split the output of [`script`] back into sections, in the order of `names`. A stream that was
/// cut, or lacks an expected section, is an error: a partial snapshot must not pass for a whole.
pub fn parse_sections(sentinel: &str, out: &[u8], names: &[&str]) -> Result<Vec<Section>, String> {
    let mut rest = out;
    let mut sections = Vec::with_capacity(names.len());
    for name in names {
        let begin = format!("{sentinel} B {name}\n");
        let end = format!("{sentinel} E {name} ");
        let at = find(rest, begin.as_bytes())
            .ok_or_else(|| format!("section {name}: no start marker (output cut or reordered)"))?;
        rest = &rest[at + begin.len()..];
        let stop = find(rest, end.as_bytes())
            .ok_or_else(|| format!("section {name}: no end marker (output cut)"))?;
        let body = &rest[..stop];
        let body = body
            .strip_suffix(b"\n")
            .ok_or_else(|| format!("section {name}: malformed end marker"))?;
        let tail = &rest[stop + end.len()..];
        let eol = tail
            .iter()
            .position(|&b| b == b'\n')
            .ok_or_else(|| format!("section {name}: exit status line cut"))?;
        let code = std::str::from_utf8(&tail[..eol])
            .ok()
            .and_then(|c| c.parse().ok())
            .ok_or_else(|| format!("section {name}: bad exit status"))?;
        sections.push(Section {
            name: (*name).to_owned(),
            stdout: body.to_vec(),
            code,
        });
        rest = &tail[eol + 1..];
    }
    Ok(sections)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}
