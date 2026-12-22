//! `ui tap` and `ui type` (#37 PR 1): a read phase (the dump, as `ui find` makes it) and then one
//! `input` request. The split is the safety rule: the read may retry and fall back, the act is
//! written once. [`sequence`] is that rule, used by the CLI and by `serve`, so the dump's retry
//! loop ([`crate::ui::helper_dump`]) never has an injection inside it.

use crate::json;
use crate::route::Via;
use crate::rpc::{ERR_DEVICE, ERR_INVALID_PARAMS, ERR_SERVER_VERSION, ERR_TIMEOUT, OpErr, Ops};
use crate::ui::{DEFAULT_IDLE_MS, DumpReq, Fail, FindReq, OpFail, Run, matches_json, plain_line};
use adb2_core::helper;
use adb2_core::transport::Deadline;
use adb2_core::uiact::{self, TapRefusal, TextRefusal};
use adb2_core::uifind::{self, Node, Query};
use serde_json::Value;
use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;

/// What the act phase is to do.
#[derive(Debug, Clone)]
pub enum Action {
    /// Tap the one node the query matches.
    Tap(Query),
    /// Type into the node that has input focus. The text may be a password: it goes into the
    /// device command and nowhere else (no envelope, message or log).
    Type(String),
}

impl Action {
    pub fn op(&self) -> &'static str {
        match self {
            Action::Tap(_) => "ui tap",
            Action::Type(_) => "ui type",
        }
    }
}

/// A command that did not succeed, and whether the `input` request may have reached the device.
#[derive(Debug)]
pub struct ActErr {
    pub fail: Fail,
    pub may_have_run: bool,
}

impl ActErr {
    /// Nothing was injected.
    pub fn refused(fail: Fail) -> ActErr {
        ActErr {
            fail,
            may_have_run: false,
        }
    }

    /// The request was (or may have been) delivered.
    pub fn sent(fail: Fail) -> ActErr {
        ActErr {
            fail,
            may_have_run: true,
        }
    }
}

/// How one run went.
#[derive(Debug)]
pub struct Done<R> {
    /// How the screen was read; `None` when the command was refused without reading it.
    pub read: Option<R>,
    pub target: Option<Node>,
    /// The nodes a tap's query matched (listed when there is not exactly one).
    pub matches: Vec<Node>,
    /// Set once the act request was written.
    pub acted: bool,
    pub result: Result<(), ActErr>,
}

const SECTION: &str = "input";

/// Read the screen, pick the target, inject once. `read` returns how it read and the dump's bytes;
/// `act` runs one framed script on the device and returns its raw stdout. `act` is called at most
/// once, and not at all after the deadline or after any refusal.
pub fn sequence<R, E>(
    action: &Action,
    sentinel: &str,
    dl: Deadline,
    read: impl FnOnce() -> Result<(R, Vec<u8>), E>,
    act: impl FnOnce(&str) -> Result<Vec<u8>, ActErr>,
) -> Result<Done<R>, E> {
    // text that cannot be typed is refused before the device is contacted at all
    let typed = match action {
        Action::Type(text) => match uiact::type_script(text) {
            Ok(s) => Some(s),
            Err(r) => {
                return Ok(Done {
                    read: None,
                    target: None,
                    matches: Vec::new(),
                    acted: false,
                    result: Err(ActErr::refused(text_refusal(r))),
                });
            }
        },
        Action::Tap(_) => None,
    };
    let (how, xml) = read()?;
    let mut done = Done {
        read: Some(how),
        target: None,
        matches: Vec::new(),
        acted: false,
        result: Ok(()),
    };
    let command = match action {
        Action::Tap(q) => match uifind::find(&xml, q) {
            Err(e) => Err(Fail::new("ui_unavailable", e.to_string())),
            Ok(m) => {
                done.matches = m;
                match uiact::tap_target(&done.matches) {
                    Ok(n) => {
                        done.target = Some(n.clone());
                        let (x, y) = n.bounds.center();
                        Ok(uiact::tap_script(x, y))
                    }
                    Err(r) => Err(tap_refusal(q, &r)),
                }
            }
        },
        Action::Type(_) => match uifind::nodes(&xml) {
            Err(e) => Err(Fail::new("ui_unavailable", e.to_string())),
            Ok(n) => match uiact::focused(&n) {
                Some(n) => {
                    done.target = Some(n.clone());
                    Ok(typed.expect("built above for Type"))
                }
                None => Err(Fail::new(
                    "ui_no_focus",
                    "no node has input focus (tap a field first)",
                )),
            },
        },
    };
    done.result = command.map_err(ActErr::refused).and_then(|command| {
        if dl.remaining().is_err() {
            return Err(ActErr::refused(Fail::timeout()));
        }
        // stderr joins stdout: a failing `input` reports on stderr, and the frame drops it
        let script = helper::script(sentinel, &[(SECTION, &format!("exec 2>&1; {command}"))]);
        done.acted = true;
        judge(action, sentinel, &act(&script)?)
    });
    Ok(done)
}

/// Success is exit 0 and no output: `input` prints nothing when it injects, and it can report an
/// error with status 0 (`input bogus`; both measured, API 37).
fn judge(action: &Action, sentinel: &str, out: &[u8]) -> Result<(), ActErr> {
    let s = helper::parse_sections(sentinel, out, &[SECTION]).map_err(|_| {
        ActErr::sent(Fail::new(
            "ui_unavailable",
            "the input request's output was cut; it may have run",
        ))
    })?;
    let s = &s[0];
    if s.code == 0 && s.stdout.is_empty() {
        return Ok(());
    }
    let said = match action {
        Action::Tap(_) => format!(
            ": {}",
            String::from_utf8_lossy(&s.stdout)
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
        ),
        // what it printed may quote the text
        Action::Type(_) => String::new(),
    };
    Err(ActErr::sent(Fail::new(
        "ui_input_failed",
        format!("`input` exited {}{said}", s.code),
    )))
}

fn text_refusal(r: TextRefusal) -> Fail {
    match r {
        TextRefusal::Empty => Fail::new("usage", "ui type: TEXT is empty"),
        TextRefusal::Unsupported => Fail::new(
            "ui_text_unsupported",
            "ui type takes printable ASCII only (space to ~)",
        ),
        TextRefusal::TooLong => Fail::new(
            "ui_text_unsupported",
            format!("ui type takes at most {} characters", uiact::MAX_TEXT),
        ),
    }
}

fn tap_refusal(q: &Query, r: &TapRefusal) -> Fail {
    match r {
        TapRefusal::NoMatch => crate::ui::no_match(q),
        TapRefusal::Ambiguous(n) => Fail::new(
            "ui_ambiguous",
            format!(
                "{n} nodes match --{} \"{}\"; a tap needs exactly one",
                q.field.name(),
                q.value
            ),
        ),
        TapRefusal::Disabled => Fail::new("ui_not_tappable", "the matched node is disabled"),
        TapRefusal::NoArea => Fail::new(
            "ui_not_tappable",
            "the matched node has empty or inverted bounds",
        ),
    }
}

/// Without a same-session USB phone run the fast route is not the default (ADR-0004 §1): `--via
/// auto` is then the stock recipe. The route table's row decides, so a saved phone run flips both
/// commands by editing their rows.
pub fn resolve(via: Via, word: &str) -> (Via, Option<&'static str>) {
    let row = crate::route::entry_for(Some("ui"), &[word.to_owned()], false);
    if via == Via::Auto && row.route == crate::route::Route::Stock {
        return (
            Via::Stock,
            Some(
                "no USB phone benchmark yet: the default is the stock recipe (--via agent is the helper route)",
            ),
        );
    }
    (via, None)
}

fn transport_fail(msg: &str, timeout: bool) -> Fail {
    if timeout {
        return Fail::timeout();
    }
    crate::ui::device_fail(msg).unwrap_or_else(|| Fail::new("ui_unavailable", msg.to_owned()))
}

/// Cap on what the act request may print; `input` prints nothing on success.
const CAP: usize = 256 * 1024;

impl Run<'_> {
    /// The act request over adb2's own shell-v2 client, once: nothing here reconnects or retries.
    fn act_native(&self, script: &str) -> Result<Vec<u8>, ActErr> {
        let session = self
            .server
            .with_deadline(self.dl)
            .open_shell(&self.sel, None, script)
            .map_err(|e| ActErr {
                may_have_run: e.command_may_have_started(),
                fail: transport_fail(&e.to_string(), e.is_timeout()),
            })?;
        let (mut out, mut err) = (Vec::new(), Vec::new());
        session
            .with_deadline(self.dl)
            .run(std::io::empty(), &mut out, &mut err, true)
            .map_err(|e| {
                ActErr::sent(transport_fail(
                    &e.to_string(),
                    adb2_core::transport::is_timeout(&e),
                ))
            })?;
        Ok(out)
    }

    /// The act request through stock adb, once.
    fn act_stock(&self, script: &str) -> Result<Vec<u8>, ActErr> {
        #[cfg(any(unix, windows))]
        {
            let mut args: Vec<OsString> =
                self.split.args[..self.split.command.unwrap_or(0)].to_vec();
            args.extend(["shell".into(), "-n".into(), script.into()]);
            // an error here can also come after the child was spawned, so it counts as sent
            let c = crate::passthrough::run_captured(&args, CAP, Some(self.end))
                .map_err(|m| ActErr::sent(Fail::new("stock_adb", m)))?;
            if c.timed_out {
                return Err(ActErr::sent(Fail::timeout()));
            }
            // a failed device selection is stock's own answer before any request
            if c.stdout.is_empty()
                && let Some((k, text)) = json::classify_stock_stderr(c.stderr.trim_ascii())
            {
                let mut f = Fail::new("stock_adb", text);
                f.kind = k.name().to_owned();
                f.status = k.exit();
                return Err(ActErr::refused(f));
            }
            Ok(c.stdout)
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (script, OsString::new());
            Err(ActErr::refused(Fail::new(
                "stock_adb",
                "passthrough is not supported on this platform",
            )))
        }
    }

    pub(crate) fn act(&self, action: &Action, idle_ms: u32, ttl: Option<u64>) -> ExitCode {
        let op = action.op();
        let stock = self.args.via == Via::Stock;
        let sentinel = crate::helpers::sentinel();
        let done = sequence(
            action,
            &sentinel,
            self.dl,
            || {
                self.dump(idle_ms, ttl).map(|mut d| {
                    let xml = std::mem::take(&mut d.xml);
                    (d, xml)
                })
            },
            |script| {
                if stock {
                    self.act_stock(script)
                } else {
                    self.act_native(script)
                }
            },
        );
        let done = match done {
            Ok(d) => d,
            // the read phase failed: nothing was injected
            Err((f, via, reason)) => {
                let reason = self.args.default_reason.map(str::to_owned).or(reason);
                return self.print_act_fail(op, &ActErr::refused(f), via, reason.as_deref(), "");
            }
        };
        let via = done.read.as_ref().map(|d| d.via);
        let reason = self
            .args
            .default_reason
            .map(str::to_owned)
            .or_else(|| done.read.as_ref().and_then(|d| d.reason.clone()));
        let act_via = done
            .acted
            .then_some(if stock { "stock-adb" } else { "native" });
        let mut extra = String::new();
        if let Some(v) = act_via {
            extra.push_str(&format!(",\"act_via\":{}", json::string(v)));
        }
        if let Some(h) = done.read.as_ref().and_then(|d| d.helper) {
            extra.push_str(&format!(",\"helper\":{}", json::string(h)));
        }
        if done.read.is_some() {
            extra.push_str(&format!(",\"idle_ms\":{idle_ms}"));
        }
        extra.push_str(&detail_json(action, &done));
        if let Err(e) = &done.result {
            if !self.args.json {
                for n in done.matches.iter().filter(|_| done.matches.len() > 1) {
                    let _ = std::io::stderr().write_all(plain_line(n).as_bytes());
                }
            }
            return self.print_act_fail(op, e, via, reason.as_deref(), &extra);
        }
        if let Some(v) = act_via {
            crate::via::note(v);
        }
        if !self.args.json {
            return ExitCode::SUCCESS;
        }
        let mut s = self.head(op, true, via, reason.as_deref());
        s.push_str(&extra);
        // the input was injected; whether the app reacted is a later PR of #37
        s.push_str(",\"effect\":\"not_checked\"");
        self.tail(s, 0)
    }

    fn print_act_fail(
        &self,
        op: &str,
        e: &ActErr,
        via: Option<&str>,
        reason: Option<&str>,
        extra: &str,
    ) -> ExitCode {
        if !self.args.json {
            let mut f = e.fail.clone();
            if e.may_have_run {
                f.message
                    .push_str(" (the input may have reached the device)");
            }
            return self.print_fail(op, &f, via, reason);
        }
        if let Some(v) = via {
            crate::via::note(v);
        }
        let mut s = self.head(op, false, via, reason);
        s.push_str(extra);
        s.push_str(&format!(
            ",\"may_have_run\":{},\"error\":{{\"kind\":{},\"message\":{}}}",
            e.may_have_run,
            json::string(&e.fail.kind),
            json::string(&e.fail.message)
        ));
        self.tail(s, e.fail.status)
    }
}

/// The fields that say what was looked for and what was found.
pub fn detail_json<R>(action: &Action, done: &Done<R>) -> String {
    match action {
        Action::Tap(q) => {
            if done.read.is_none() {
                return String::new();
            }
            let mut s = format!(
                ",\"query\":{{\"by\":{},\"value\":{},\"contains\":{}}}",
                json::string(q.field.name()),
                json::string(&q.value),
                q.contains
            );
            match &done.target {
                Some(n) => {
                    let (x, y) = n.bounds.center();
                    let node = matches_json(std::slice::from_ref(n));
                    s.push_str(&format!(
                        ",\"target\":{},\"tapped\":[{x},{y}]",
                        &node[1..node.len() - 1]
                    ));
                }
                None => s.push_str(&format!(
                    ",\"count\":{},\"matches\":{}",
                    done.matches.len(),
                    matches_json(&done.matches)
                )),
            }
            s
        }
        Action::Type(text) => match &done.target {
            Some(n) => {
                let node = matches_json(std::slice::from_ref(n));
                format!(
                    ",\"length\":{},\"target\":{}",
                    text.len(),
                    &node[1..node.len() - 1]
                )
            }
            None => format!(",\"length\":{}", text.len()),
        },
    }
}

/// A `ui.tap` / `ui.type` failure in `serve`'s terms; `rpc` turns it into its error object.
pub struct ServeErr {
    pub code: i64,
    pub msg: String,
    pub data: Value,
}

impl ServeErr {
    fn invalid(msg: String) -> ServeErr {
        ServeErr {
            code: ERR_INVALID_PARAMS,
            msg,
            data: serde_json::json!({"may_have_run": false}),
        }
    }

    fn of(e: &ActErr, mut data: serde_json::Map<String, Value>) -> ServeErr {
        data.insert("kind".into(), Value::from(e.fail.kind.clone()));
        data.insert("may_have_run".into(), Value::from(e.may_have_run));
        let code = match e.fail.kind.as_str() {
            "timeout" => {
                data.insert("exit_code".into(), Value::from(e.fail.status));
                ERR_TIMEOUT
            }
            "usage" | "ui_text_unsupported" => ERR_INVALID_PARAMS,
            "server_version" => ERR_SERVER_VERSION,
            _ => ERR_DEVICE,
        };
        ServeErr {
            code,
            msg: e.fail.message.clone(),
            data: Value::Object(data),
        }
    }
}

fn op_fail(e: OpErr) -> Fail {
    if e.stale {
        let mut f = Fail::new("ui_unavailable", e.msg);
        f.kind = "server_version".into();
        return f;
    }
    transport_fail(&e.msg, e.timeout)
}

/// `ui.tap` / `ui.type`. The act request goes to [`Ops::shell_v2`] directly, which opens one
/// stream; it never goes through the agent-or-fallback path, which may ask a second time.
pub fn serve_call(
    method: &str,
    params: &Value,
    ops: &mut dyn Ops,
    dl: Deadline,
) -> Result<Value, ServeErr> {
    let (action, mut req) = if method == "ui.tap" {
        let r = FindReq::from_params(params)
            .map_err(|m| ServeErr::invalid(m.replace("ui.find", method)))?;
        (Action::Tap(r.query), r.dump)
    } else {
        let text = params
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| ServeErr::invalid("ui.type needs a string params.text".into()))?;
        let req = DumpReq::from_params(params).map_err(ServeErr::invalid)?;
        (Action::Type(text.to_owned()), req)
    };
    let (via, default_reason) = resolve(req.via, action.op().trim_start_matches("ui "));
    req.via = via;
    if via == Via::Stock && req.idle_ms != DEFAULT_IDLE_MS {
        return Err(ServeErr::invalid(format!(
            "the stock recipe cannot honour idle_ms {}: stock's uiautomator waits {DEFAULT_IDLE_MS} ms (use via agent)",
            req.idle_ms
        )));
    }
    let serial = params.get("serial").and_then(Value::as_str);
    let sentinel = crate::helpers::sentinel();
    // both phases borrow the session in turn
    let ops = std::cell::RefCell::new(ops);
    let done = sequence(
        &action,
        &sentinel,
        dl,
        || {
            ops.borrow_mut()
                .ui_dump(serial, &req, dl)
                .map(|mut r| {
                    let xml = std::mem::take(&mut r.xml);
                    (r, xml)
                })
                .map_err(|e| match e {
                    OpFail::Typed(f) => f,
                    OpFail::Dev(o) => op_fail(o),
                })
        },
        |script| {
            ops.borrow_mut()
                .shell_v2(serial, script, CAP, dl)
                .map(|r| r.stdout)
                .map_err(|e| ActErr {
                    may_have_run: e.may_have_run,
                    fail: op_fail(e),
                })
        },
    )
    .map_err(|f| ServeErr::of(&ActErr::refused(f), Default::default()))?;
    let detail = detail_json(&action, &done);
    let mut o: serde_json::Map<String, Value> =
        serde_json::from_str(&format!("{{{}}}", detail.trim_start_matches(','))).expect("our JSON");
    if let Some(r) = &done.read {
        o.insert("via".into(), Value::from(r.via));
        o.insert("idle_ms".into(), Value::from(req.idle_ms));
        if let Some(h) = r.helper {
            o.insert("helper".into(), Value::from(h));
        }
        let why = default_reason
            .map(str::to_owned)
            .or_else(|| r.fallback_reason.clone());
        if let Some(why) = why {
            o.insert("fallback_reason".into(), Value::from(why));
        }
    }
    if done.acted {
        o.insert("act_via".into(), Value::from("shell-v2"));
    }
    match &done.result {
        Ok(()) => {
            o.insert("effect".into(), Value::from("not_checked"));
            Ok(Value::Object(o))
        }
        Err(e) => Err(ServeErr::of(e, o)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use adb2_core::uifind::Field;
    use std::time::{Duration, Instant};

    const XML: &[u8] = br#"<hierarchy rotation="0"><node text="OK" enabled="true" focused="true" bounds="[0,0][10,10]" /></hierarchy>"#;

    fn tap() -> Action {
        Action::Tap(Query {
            field: Field::Text,
            value: "OK".into(),
            contains: false,
        })
    }

    #[test]
    fn a_deadline_that_passes_during_the_read_sends_nothing() {
        let dl = Deadline::at(Instant::now() + Duration::from_millis(20));
        let mut sent = 0;
        let done = sequence(
            &tap(),
            "@@s@@",
            dl,
            || {
                std::thread::sleep(Duration::from_millis(40));
                Ok::<_, ()>(((), XML.to_vec()))
            },
            |_| {
                sent += 1;
                Ok(Vec::new())
            },
        )
        .unwrap();
        assert_eq!(sent, 0);
        assert!(!done.acted);
        let e = done.result.unwrap_err();
        assert_eq!(
            (e.fail.kind.as_str(), e.fail.status, e.may_have_run),
            ("timeout", 30, false)
        );
    }
}
