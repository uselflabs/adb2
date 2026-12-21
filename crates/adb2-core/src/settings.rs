//! `adb2 settings get|put`: many keys of one namespace per call. Plans are lists of named shell
//! commands ([`crate::helper`]); every user-supplied word is validated, and values are single-quoted
//! for the device's shell. A put is followed by a read-back of the same key in the same call, so a
//! result is verified, never just "exit 0".

use crate::helper::Section;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ns {
    System,
    Secure,
    Global,
}

impl Ns {
    pub fn name(self) -> &'static str {
        match self {
            Ns::System => "system",
            Ns::Secure => "secure",
            Ns::Global => "global",
        }
    }
}

pub fn parse_ns(s: &str) -> Result<Ns, String> {
    match s {
        "system" => Ok(Ns::System),
        "secure" => Ok(Ns::Secure),
        "global" => Ok(Ns::Global),
        _ => Err(format!(
            "settings namespace must be system, secure or global, got '{s}'"
        )),
    }
}

/// Setting names are `[A-Za-z0-9_.:@-]`, at most 128 bytes, no leading `-` (it would read as an
/// option of the `settings` tool).
pub fn valid_key(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= 128
        && !k.starts_with('-')
        && k.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:@-".contains(&b))
}

/// A value is any text without NUL or a line break (a line break could not be read back exactly).
fn valid_value(v: &str) -> bool {
    !v.bytes().any(|b| b == 0 || b == b'\n' || b == b'\r')
}

/// POSIX single quoting: `'...'` with each `'` written as `'\''`.
fn quote(v: &str) -> String {
    format!("'{}'", v.replace('\'', "'\\''"))
}

pub fn get_plan(ns: Ns, keys: &[String]) -> Result<Vec<(String, String)>, String> {
    if keys.is_empty() {
        return Err("settings get needs at least one key".into());
    }
    keys.iter()
        .enumerate()
        .map(|(i, k)| {
            if !valid_key(k) {
                return Err(format!("bad settings key '{k}'"));
            }
            Ok((format!("s{i}"), format!("settings get {} {k}", ns.name())))
        })
        .collect()
}

/// For key `i`: section `p<i>` puts, section `g<i>` reads it back.
pub fn put_plan(ns: Ns, pairs: &[(String, String)]) -> Result<Vec<(String, String)>, String> {
    if pairs.is_empty() {
        return Err("settings put needs at least one key=value".into());
    }
    let mut plan = Vec::with_capacity(pairs.len() * 2);
    for (i, (k, v)) in pairs.iter().enumerate() {
        if !valid_key(k) {
            return Err(format!("bad settings key '{k}'"));
        }
        if v == "null" {
            // `settings get` prints `null` for an unset key, so a stored `null` could never be verified
            return Err(format!(
                "the value of '{k}' is the word null, which `settings get` also prints for an unset key and so cannot be verified"
            ));
        }
        if !valid_value(v) {
            return Err(format!(
                "the value of '{k}' has a NUL or a line break, which cannot be verified"
            ));
        }
        plan.push((
            format!("p{i}"),
            format!("settings put {} {k} {}", ns.name(), quote(v)),
        ));
        plan.push((format!("g{i}"), format!("settings get {} {k}", ns.name())));
    }
    Ok(plan)
}

/// `Some(value)`, or `None` for a failed command or the word `null`, which `settings get` prints
/// for a key that is not set (a key whose value is the text `null` reads the same).
fn value_of(s: &Section) -> Option<String> {
    if s.code != 0 {
        return None;
    }
    let t = s.text();
    (t != "null").then_some(t)
}

pub fn get_results(sections: &[Section]) -> Vec<Option<String>> {
    sections.iter().map(value_of).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutResult {
    /// The value read back after the put (`None` when it could not be read or is unset).
    pub value: Option<String>,
    /// The put exited 0 and the read-back equals what was asked.
    pub ok: bool,
}

pub fn put_results(sections: &[Section], wanted: &[&str]) -> Vec<PutResult> {
    sections
        .chunks(2)
        .zip(wanted)
        .map(|(pair, want)| {
            let put_ok = pair.first().is_some_and(|p| p.code == 0);
            let value = pair.get(1).and_then(value_of);
            PutResult {
                ok: put_ok && value.as_deref() == Some(*want),
                value,
            }
        })
        .collect()
}
