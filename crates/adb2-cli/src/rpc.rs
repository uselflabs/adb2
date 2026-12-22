//! Newline-delimited JSON-RPC 2.0 for `adb2 serve --stdio`. Pure: all device access goes through
//! [`Ops`], so routing and error shapes are tested without a device.
//!
//! Routing rule: `shell` is the stock path (shell v2) and nothing else. Only methods named
//! `agent.*` (and `getprop`) use the resident agent, each falling back to shell v2 when the agent
//! cannot be used, and every response says which one served it (`via`).

use adb2_core::transport::Deadline;
use adb2_proto::exec::escape_arg;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

pub const ERR_PARSE: i64 = -32700;
pub const ERR_INVALID_REQUEST: i64 = -32600;
pub const ERR_METHOD_NOT_FOUND: i64 = -32601;
pub const ERR_INVALID_PARAMS: i64 = -32602;
/// Server-defined: the device operation failed.
pub const ERR_DEVICE: i64 = -32000;
/// Server-defined: the request's deadline passed. `error.data.exit_code` is 30 (PLAN section 4).
pub const ERR_TIMEOUT: i64 = -32001;
const EXIT_TIMEOUT: i64 = 30;
/// Default per-request deadline (`params.timeout_ms` overrides).
pub const DEFAULT_TIMEOUT_MS: u64 = 30_000;
/// Default cap on inline output per stream (`params.max_output_bytes` overrides).
pub const DEFAULT_MAX_OUTPUT: usize = 8 * 1024 * 1024;
/// Server-defined: the adb server's protocol version is not this client's.
pub const ERR_SERVER_VERSION: i64 = -32002;

pub struct OpErr {
    pub msg: String,
    /// The operation may already have run on the device, so it must not be retried elsewhere.
    pub may_have_run: bool,
    /// The deadline passed.
    pub timeout: bool,
    /// The adb server speaks another protocol version than this client; `msg` says which.
    pub stale: bool,
}

pub struct ExecResult {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Output beyond the cap was dropped.
    pub truncated: bool,
    /// The stream was closed at the cap, so `code` is not the command's exit code (reported as
    /// null). Closing the stream may kill the remote command.
    pub stopped: bool,
}

pub trait Ops {
    /// Hold the requests that follow, those that name no `serial`, to the device the session's
    /// selector picks now, when that selector names no one device. Until [`Ops::unpin_device`].
    fn pin_device(&mut self, _serial: Option<&str>, _dl: Deadline) -> Result<(), OpErr> {
        Ok(())
    }
    fn unpin_device(&mut self) {}
    /// The per-request deadline when a request has no `timeout_ms` (the global `--timeout`).
    fn default_timeout_ms(&self) -> Option<u64> {
        None
    }
    /// JSON array text of `{"serial":..,"state":..}`: the track-devices cache while the tracker
    /// is healthy, otherwise a direct query, otherwise an error (never a stale answer).
    fn devices_json(&mut self, dl: Deadline) -> Result<Arc<str>, OpErr>;
    fn agent_getprop(
        &mut self,
        serial: Option<&str>,
        name: &str,
        dl: Deadline,
    ) -> Result<Vec<u8>, OpErr>;
    /// Many names in one pipelined batch.
    fn agent_getprop_many(
        &mut self,
        serial: Option<&str>,
        names: &[String],
        dl: Deadline,
    ) -> Result<Vec<Vec<u8>>, OpErr>;
    fn agent_exec(
        &mut self,
        serial: Option<&str>,
        argv: &[String],
        max_output: usize,
        dl: Deadline,
    ) -> Result<ExecResult, OpErr>;
    fn agent_stat(
        &mut self,
        serial: Option<&str>,
        path: &str,
        dl: Deadline,
    ) -> Result<(u32, u64, i64), OpErr>;
    fn agent_read_file(
        &mut self,
        serial: Option<&str>,
        path: &str,
        dl: Deadline,
    ) -> Result<Vec<u8>, OpErr>;
    /// Output beyond `max_output` bytes per stream is dropped and the stream closed.
    fn shell_v2(
        &mut self,
        serial: Option<&str>,
        command: &str,
        max_output: usize,
        dl: Deadline,
    ) -> Result<ExecResult, OpErr>;
    /// `ui.dump` (#73). Default: this session has no UI helper route.
    fn ui_dump(
        &mut self,
        _serial: Option<&str>,
        _req: &crate::ui::DumpReq,
        _dl: Deadline,
    ) -> Result<crate::ui::DumpReply, crate::ui::OpFail> {
        Err(crate::ui::OpFail::Dev(OpErr {
            msg: "ui.dump is not available in this session".into(),
            may_have_run: false,
            timeout: false,
            stale: false,
        }))
    }
    /// `ui.release` (#73): `true` when a helper was running and is gone.
    fn ui_release(
        &mut self,
        _serial: Option<&str>,
        _dl: Deadline,
    ) -> Result<bool, crate::ui::OpFail> {
        Err(crate::ui::OpFail::Dev(OpErr {
            msg: "ui.release is not available in this session".into(),
            may_have_run: false,
            timeout: false,
            stale: false,
        }))
    }
    /// A shell-v2 call whose stdout goes to `sink` as it arrives. A sink write error ends the
    /// session (the wait has its verdict). Returns the exit status when an exit packet arrived.
    fn shell_v2_watch(
        &mut self,
        serial: Option<&str>,
        command: &str,
        dl: Deadline,
        sink: &mut dyn std::io::Write,
    ) -> Result<Option<i32>, OpErr>;
}

/// A single token with no shell syntax (property names).
pub fn simple_argv(command: &str) -> Option<Vec<String>> {
    let ok = |c: char| c.is_ascii_alphanumeric() || "_./:=@%+,-".contains(c);
    let parts: Vec<&str> = command.split_ascii_whitespace().collect();
    if parts.is_empty() || !parts.iter().all(|p| p.chars().all(ok)) {
        return None;
    }
    Some(parts.into_iter().map(String::from).collect())
}

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

struct RpcErr {
    code: i64,
    msg: String,
    data: Option<Value>,
}

/// A wait whose budget ended. `ready` whose only unmet condition was free space under
/// `min_free_mb` is a device error (CLI status 20), the rest is the typed timeout; `data` carries the wait's fields.
fn wait_timeout(w: &crate::helpers::RpcWait, mut data: Value) -> RpcErr {
    if let Some((why, msg)) = w.below_min() {
        data["kind"] = Value::from(why);
        data["exit_code"] = Value::from(20);
        return RpcErr {
            code: ERR_DEVICE,
            msg,
            data: Some(data),
        };
    }
    RpcErr {
        code: ERR_TIMEOUT,
        msg: "timeout".into(),
        data: Some(data),
    }
}

fn rerr(code: i64, msg: impl Into<String>) -> RpcErr {
    RpcErr {
        code,
        msg: msg.into(),
        data: None,
    }
}

fn err_line(id: &Value, e: &RpcErr) -> String {
    let mut err = serde_json::json!({"code": e.code, "message": e.msg});
    if let Some(d) = &e.data {
        err["data"] = d.clone();
    }
    serde_json::json!({"jsonrpc":"2.0","id":id,"error":err}).to_string()
}

/// The reply to a line that is not valid JSON (or not valid UTF-8).
pub fn parse_error() -> String {
    err_line(&Value::Null, &rerr(ERR_PARSE, "parse error"))
}

fn ok_line(id: &Value, result: Value) -> String {
    serde_json::json!({"jsonrpc":"2.0","id":id,"result":result}).to_string()
}

fn param_str<'a>(p: &'a Value, key: &str) -> Result<&'a str, RpcErr> {
    p.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| rerr(ERR_INVALID_PARAMS, format!("params.{key} must be a string")))
}

fn dev_err(e: OpErr) -> RpcErr {
    if e.stale {
        return RpcErr {
            code: ERR_SERVER_VERSION,
            msg: e.msg,
            data: Some(serde_json::json!({"kind": "server_version"})),
        };
    }
    if e.timeout {
        return RpcErr {
            code: ERR_TIMEOUT,
            msg: "timeout".into(),
            data: Some(
                serde_json::json!({"exit_code": EXIT_TIMEOUT, "kind": "timeout", "detail": e.msg}),
            ),
        };
    }
    rerr(ERR_DEVICE, e.msg)
}

fn exec_json(r: ExecResult, via: &str) -> Value {
    let mut o = serde_json::Map::new();
    o.insert(
        "exit".into(),
        if r.stopped {
            Value::Null
        } else {
            Value::from(r.code)
        },
    );
    put_bytes(&mut o, "stdout", &r.stdout);
    put_bytes(&mut o, "stderr", &r.stderr);
    o.insert("stdout_len".into(), Value::from(r.stdout.len()));
    o.insert("stderr_len".into(), Value::from(r.stderr.len()));
    o.insert("truncated".into(), Value::from(r.truncated));
    o.insert("via".into(), Value::from(via));
    Value::Object(o)
}

/// The bytes of standard padded base64; `None` for anything else.
pub fn unbase64(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let b = s.as_bytes();
    if !b.len().is_multiple_of(4) {
        return None;
    }
    let mut o = Vec::with_capacity(b.len() / 4 * 3);
    for (i, c) in b.chunks(4).enumerate() {
        let last = i == b.len() / 4 - 1;
        let pad = c.iter().rev().take_while(|&&x| x == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return None;
        }
        let mut n = 0u32;
        for &x in &c[..4 - pad] {
            n = (n << 6) | u32::from(val(x)?);
        }
        n <<= 6 * pad as u32;
        o.extend_from_slice(&n.to_be_bytes()[1..4 - pad]);
    }
    Some(o)
}

/// RFC 4648 base64 (standard alphabet, padded).
pub fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        o.push(T[(n >> 18) as usize & 63] as char);
        o.push(T[(n >> 12) as usize & 63] as char);
        o.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        o.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    o
}

/// `bytes` under `key` when it is valid UTF-8, else base64 under `<key>_b64`: never a lossy copy,
/// so the caller can always recover the exact bytes.
fn put_bytes(obj: &mut serde_json::Map<String, Value>, key: &str, bytes: &[u8]) {
    match std::str::from_utf8(bytes) {
        Ok(t) => obj.insert(key.into(), Value::from(t)),
        Err(_) => obj.insert(format!("{key}_b64"), Value::from(base64(bytes))),
    };
}

fn value_json(v: &[u8], via: &str) -> Value {
    let mut o = serde_json::Map::new();
    put_bytes(&mut o, "value", v);
    o.insert("via".into(), Value::from(via));
    Value::Object(o)
}

/// `values`: strings, null where the value is not UTF-8; those are base64 at the same index of
/// `values_b64` (present only if any).
pub(crate) fn values_json(v: &[Vec<u8>], via: &str) -> Value {
    let mut texts = Vec::new();
    let mut b64 = Vec::new();
    for x in v {
        match std::str::from_utf8(x) {
            Ok(t) => {
                texts.push(Value::from(t));
                b64.push(Value::Null);
            }
            Err(_) => {
                texts.push(Value::Null);
                b64.push(Value::from(base64(x)));
            }
        }
    }
    let mut o = serde_json::json!({"values": texts, "via": via});
    if b64.iter().any(|x| !x.is_null()) {
        o["values_b64"] = Value::Array(b64);
    }
    o
}

/// File contents: `text` when UTF-8, else `data_b64`; `len` is always the byte count.
fn read_json(v: &[u8], via: &str) -> Value {
    let mut o = serde_json::Map::new();
    match std::str::from_utf8(v) {
        Ok(t) => o.insert("text".into(), Value::from(t)),
        Err(_) => o.insert("data_b64".into(), Value::from(base64(v))),
    };
    o.insert("len".into(), Value::from(v.len()));
    o.insert("via".into(), Value::from(via));
    Value::Object(o)
}

fn no_nul(s: &str, what: &str) -> Result<(), RpcErr> {
    if s.contains('\0') {
        return Err(rerr(
            ERR_INVALID_PARAMS,
            format!("{what} must not contain NUL"),
        ));
    }
    Ok(())
}

fn max_output(params: &Value) -> usize {
    params
        .get("max_output_bytes")
        .and_then(Value::as_u64)
        .map_or(DEFAULT_MAX_OUTPUT, |n| {
            usize::try_from(n).unwrap_or(usize::MAX)
        })
}

/// Try the agent; `None` means "fall back" (the agent could not serve it and nothing ran).
/// The reason the agent was not used is left in `why`, and ends up as `fallback_reason` in the reply.
fn agent_or_fallback<T>(
    r: Result<T, OpErr>,
    why: &mut Option<String>,
) -> Result<Option<T>, RpcErr> {
    match r {
        Ok(v) => Ok(Some(v)),
        // A timeout, a stale server or a possibly-started command is final: retrying elsewhere could run it twice
        // or double the caller's wait.
        Err(e) if e.may_have_run || e.timeout || e.stale => Err(dev_err(e)),
        Err(e) => {
            *why = Some(e.msg);
            Ok(None)
        }
    }
}

fn valid_prop(name: &str) -> Result<(), RpcErr> {
    if simple_argv(name).is_none_or(|v| v.len() != 1) {
        return Err(rerr(ERR_INVALID_PARAMS, "bad property name"));
    }
    Ok(())
}

fn strip_nl(v: &[u8]) -> Vec<u8> {
    v.strip_suffix(b"\n").unwrap_or(v).to_vec()
}

fn getprop_via_shell(
    ops: &mut dyn Ops,
    serial: Option<&str>,
    name: &str,
    dl: Deadline,
) -> Result<Vec<u8>, RpcErr> {
    let r = ops
        .shell_v2(serial, &format!("getprop {name}"), DEFAULT_MAX_OUTPUT, dl)
        .map_err(dev_err)?;
    Ok(strip_nl(&r.stdout))
}

/// A UI helper failure: a typed device-side error keeps its kind in `data`, anything else is a
/// device error like any other op's.
fn ui_err(e: crate::ui::OpFail) -> RpcErr {
    match e {
        crate::ui::OpFail::Dev(o) => dev_err(o),
        crate::ui::OpFail::Typed(f) if f.kind == "timeout" => RpcErr {
            code: ERR_TIMEOUT,
            msg: "timeout".into(),
            data: Some(serde_json::json!({"exit_code": EXIT_TIMEOUT, "kind": "timeout"})),
        },
        crate::ui::OpFail::Typed(f) => RpcErr {
            code: ERR_DEVICE,
            msg: f.message,
            data: Some(serde_json::json!({"kind": f.kind})),
        },
    }
}

fn dispatch(
    method: &str,
    params: &Value,
    ops: &mut dyn Ops,
    dl: Deadline,
) -> Result<Value, RpcErr> {
    let mut why = None;
    let mut v = dispatch_inner(method, params, ops, dl, &mut why)?;
    if let (Some(why), Some(o)) = (why, v.as_object_mut()) {
        // the agent was tried, could not serve it, and shell v2 did: say why
        o.insert("fallback_reason".into(), Value::from(why));
    }
    Ok(v)
}

fn dispatch_inner(
    method: &str,
    params: &Value,
    ops: &mut dyn Ops,
    dl: Deadline,
    why: &mut Option<String>,
) -> Result<Value, RpcErr> {
    let serial = params.get("serial").and_then(Value::as_str);
    match method {
        "ping" => Ok(Value::from("pong")),
        // the route table, as `adb2 help --json` prints it
        "rpc.discover" => Ok(crate::route::help_value()),
        "devices" => {
            let devices = ops.devices_json(dl).map_err(dev_err)?;
            serde_json::from_str(&devices).map_err(|e| rerr(ERR_DEVICE, e.to_string()))
        }
        "getprop" | "agent.getprop" => {
            if let Some(names) = params.get("names").and_then(Value::as_array) {
                let names: Vec<String> = names
                    .iter()
                    .map(|n| n.as_str().map(String::from))
                    .collect::<Option<_>>()
                    .ok_or_else(|| rerr(ERR_INVALID_PARAMS, "names must be strings"))?;
                names.iter().try_for_each(|n| valid_prop(n))?;
                if let Some(v) = agent_or_fallback(ops.agent_getprop_many(serial, &names, dl), why)?
                {
                    return Ok(values_json(&v, "agent"));
                }
                let mut values = Vec::new();
                for n in &names {
                    values.push(getprop_via_shell(ops, serial, n, dl)?);
                }
                return Ok(values_json(&values, "shell-v2"));
            }
            let name = param_str(params, "name")?;
            valid_prop(name)?;
            if let Some(v) = agent_or_fallback(ops.agent_getprop(serial, name, dl), why)? {
                return Ok(value_json(&v, "agent"));
            }
            let value = getprop_via_shell(ops, serial, name, dl)?;
            Ok(value_json(&value, "shell-v2"))
        }
        // the multi-call helpers (#34): all recipe commands in one shell-v2 call, never the agent,
        // never retried (`settings.put` changes the device)
        "info" | "settings.get" | "settings.put" => {
            let call = crate::helpers::rpc_call(method, params)
                .map_err(|m| rerr(ERR_INVALID_PARAMS, m))?;
            let sentinel = crate::helpers::sentinel();
            let r = ops
                .shell_v2(serial, &call.script(&sentinel), DEFAULT_MAX_OUTPUT, dl)
                .map_err(dev_err)?;
            if r.stopped || r.truncated {
                return Err(rerr(
                    ERR_DEVICE,
                    "the device printed more than the helper's output cap",
                ));
            }
            let sections = call
                .parse(&sentinel, &r.stdout)
                .map_err(|m| rerr(ERR_DEVICE, m))?;
            let mut v = call.result(&sections);
            v["via"] = Value::from("shell-v2");
            Ok(v)
        }
        // read-only waits (#35): one shell-v2 stream that loops on the device. Never retried once
        // the service request went out; only `wait.boot` and `ready` ask again, for a device not
        // there yet
        "wait.boot" | "wait.log" | "wait.gone" | "wait.activity" | "wait.cool" | "ready" => {
            let mut w = crate::helpers::rpc_wait(method, params)
                .map_err(|m| rerr(ERR_INVALID_PARAMS, m))?;
            let timeout_ms = dl.remaining().map_or(0, |d| d.as_millis() as u64);
            let started = std::time::Instant::now();
            let r = loop {
                let script = w.script(dl.remaining().map_or(timeout_ms, |d| d.as_millis() as u64));
                let r = ops.shell_v2_watch(serial, &script, dl, &mut w.sink);
                // `wait boot` and `ready` outlive a device that is not there yet (right after a reboot): the
                // server's FAIL comes before any service request, so nothing ran and asking again
                // repeats nothing. The same kinds as the CLI route; the budget still ends it.
                match &r {
                    Err(e)
                        if matches!(method, "wait.boot" | "ready")
                            && !e.may_have_run
                            && !e.timeout
                            && !e.stale
                            && crate::helpers::rpc_absent(&e.msg) =>
                    {
                        w.retries += 1;
                        match dl.remaining() {
                            Ok(left) => std::thread::sleep(left.min(Duration::from_millis(100))),
                            Err(_) => break r,
                        }
                    }
                    _ => break r,
                }
            };
            let waited = started.elapsed().as_millis();
            let exit = match r {
                Ok(exit) => exit,
                Err(e) if e.timeout => return Err(wait_timeout(&w, w.timeout_data(waited))),
                Err(e) if e.may_have_run || e.stale => return Err(dev_err(e)),
                // a device that never appeared before the budget ran out
                Err(e) if crate::helpers::rpc_absent(&e.msg) && dl.remaining().is_err() => {
                    return Err(wait_timeout(&w, w.timeout_data(waited)));
                }
                Err(e) => return Err(dev_err(e)),
            };
            let expired = dl.remaining().is_err();
            match w.finish(exit, expired, waited) {
                Ok(mut v) => {
                    v["via"] = Value::from("shell-v2");
                    Ok(v)
                }
                Err((true, _, data)) => Err(wait_timeout(&w, data)),
                Err((false, msg, data)) => Err(RpcErr {
                    code: ERR_DEVICE,
                    msg,
                    data: Some(data),
                }),
            }
        }
        "shell" => {
            let c = param_str(params, "command")?;
            no_nul(c, "params.command")?;
            Ok(exec_json(
                ops.shell_v2(serial, c, max_output(params), dl)
                    .map_err(dev_err)?,
                "shell-v2",
            ))
        }
        "agent.exec" => {
            let argv: Option<Vec<String>> = params
                .get("argv")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .map(|x| x.as_str().map(String::from))
                        .collect::<Option<_>>()
                })
                .unwrap_or(None);
            let argv = argv.filter(|a| !a.is_empty()).ok_or_else(|| {
                rerr(
                    ERR_INVALID_PARAMS,
                    "params.argv must be a non-empty string array",
                )
            })?;
            argv.iter()
                .try_for_each(|a| no_nul(a, "params.argv elements"))?;
            let cap = max_output(params);
            if let Some(r) = agent_or_fallback(ops.agent_exec(serial, &argv, cap, dl), why)? {
                return Ok(exec_json(r, "agent"));
            }
            // Same quoting as stock's `escape_arg` for every element: an argv element is data,
            // never shell syntax.
            let command: Vec<String> = argv.iter().map(|a| escape_arg(a)).collect();
            Ok(exec_json(
                ops.shell_v2(serial, &command.join(" "), cap, dl)
                    .map_err(dev_err)?,
                "shell-v2",
            ))
        }
        "agent.stat" => {
            let path = param_str(params, "path")?;
            no_nul(path, "params.path")?;
            if let Some((mode, size, mtime)) =
                agent_or_fallback(ops.agent_stat(serial, path, dl), why)?
            {
                return Ok(
                    serde_json::json!({"mode": mode, "size": size, "mtime": mtime, "via": "agent"}),
                );
            }
            let r = ops
                .shell_v2(
                    serial,
                    &format!("stat -c '%f %s %Y' {}", escape_arg(path)),
                    DEFAULT_MAX_OUTPUT,
                    dl,
                )
                .map_err(dev_err)?;
            let out = lossy(&r.stdout);
            let t: Vec<&str> = out.split_whitespace().collect();
            match (r.code, t.as_slice()) {
                (0, [m, s, y]) => Ok(serde_json::json!({
                    "mode": u32::from_str_radix(m, 16).unwrap_or(0),
                    "size": s.parse::<u64>().unwrap_or(0),
                    "mtime": y.parse::<i64>().unwrap_or(0),
                    "via": "shell-v2",
                })),
                _ => Err(rerr(ERR_DEVICE, lossy(&r.stderr).trim().to_string())),
            }
        }
        "agent.read_file" => {
            let path = param_str(params, "path")?;
            no_nul(path, "params.path")?;
            if let Some(v) = agent_or_fallback(ops.agent_read_file(serial, path, dl), why)? {
                return Ok(read_json(&v, "agent"));
            }
            let r = ops
                .shell_v2(
                    serial,
                    &format!("cat {}", escape_arg(path)),
                    DEFAULT_MAX_OUTPUT,
                    dl,
                )
                .map_err(dev_err)?;
            if r.code != 0 {
                return Err(rerr(ERR_DEVICE, lossy(&r.stderr).trim().to_string()));
            }
            Ok(read_json(&r.stdout, "shell-v2"))
        }
        "ui.dump" => {
            let req =
                crate::ui::DumpReq::from_params(params).map_err(|m| rerr(ERR_INVALID_PARAMS, m))?;
            let r = ops.ui_dump(serial, &req, dl).map_err(ui_err)?;
            let mut o = serde_json::Map::new();
            put_bytes(&mut o, "xml", &r.xml);
            o.insert("bytes".into(), Value::from(r.xml.len()));
            o.insert("idle_ms".into(), Value::from(req.idle_ms));
            o.insert("via".into(), Value::from(r.via));
            if let Some(h) = r.helper {
                o.insert("helper".into(), Value::from(h));
            }
            if let Some(why) = r.fallback_reason {
                o.insert("fallback_reason".into(), Value::from(why));
            }
            Ok(Value::Object(o))
        }
        "ui.find" => {
            let req =
                crate::ui::FindReq::from_params(params).map_err(|m| rerr(ERR_INVALID_PARAMS, m))?;
            let r = ops.ui_dump(serial, &req.dump, dl).map_err(ui_err)?;
            let found = adb2_core::uifind::find(&r.xml, &req.query).map_err(|e| {
                ui_err(crate::ui::OpFail::Typed(crate::ui::Fail::new(
                    "ui_unavailable",
                    e.to_string(),
                )))
            })?;
            if found.is_empty() {
                let f = crate::ui::no_match(&req.query);
                return Err(RpcErr {
                    code: ERR_DEVICE,
                    msg: f.message,
                    data: Some(serde_json::json!({"kind": f.kind, "count": 0, "matches": []})),
                });
            }
            let mut o = serde_json::Map::new();
            o.insert("count".into(), Value::from(found.len()));
            o.insert(
                "matches".into(),
                serde_json::from_str(&crate::ui::matches_json(&found)).expect("our own JSON"),
            );
            o.insert(
                "query".into(),
                serde_json::json!({"by": req.query.field.name(), "value": req.query.value,
                    "contains": req.query.contains}),
            );
            o.insert("idle_ms".into(), Value::from(req.dump.idle_ms));
            o.insert("via".into(), Value::from(r.via));
            if let Some(h) = r.helper {
                o.insert("helper".into(), Value::from(h));
            }
            if let Some(why) = r.fallback_reason {
                o.insert("fallback_reason".into(), Value::from(why));
            }
            Ok(Value::Object(o))
        }
        // one `input` at most, never through the retry and fallback paths above (crate::uiact)
        "ui.tap" | "ui.type" => {
            crate::uiact::serve_call(method, params, ops, dl).map_err(|e| RpcErr {
                code: e.code,
                msg: e.msg,
                data: Some(e.data),
            })
        }
        "ui.release" => {
            let released = ops.ui_release(serial, dl).map_err(ui_err)?;
            Ok(serde_json::json!({"released": released, "via": "agent"}))
        }
        m => Err(rerr(ERR_METHOD_NOT_FOUND, format!("unknown method {m}"))),
    }
}

/// Handle one request line. `Some(line)` is the response (no trailing newline); a request without
/// an `id` is a notification: it runs, and gets no reply (JSON-RPC 2.0 section 4.1).
pub fn handle_line(line: &str, ops: &mut dyn Ops) -> Option<String> {
    let Ok(req) = serde_json::from_str::<Value>(line) else {
        return Some(parse_error());
    };
    let notification = req.get("id").is_none();
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let Some(method) = req.get("method").and_then(Value::as_str) else {
        return Some(err_line(&id, &rerr(ERR_INVALID_REQUEST, "missing method")));
    };
    let params = req.get("params").cloned().unwrap_or(Value::Null);
    let timeout_ms = params
        .get("timeout_ms")
        .and_then(Value::as_u64)
        .or_else(|| ops.default_timeout_ms())
        .or_else(|| crate::helpers::rpc_default_timeout_ms(method))
        .unwrap_or(DEFAULT_TIMEOUT_MS);
    let dl = Deadline::after(Duration::from_millis(timeout_ms));
    let reply = match dispatch(method, &params, ops, dl) {
        Ok(v) => ok_line(&id, v),
        Err(e) => err_line(&id, &e),
    };
    (!notification).then_some(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `shell_v2_watch` writes and the exit status it reports, given the script's sentinel.
    type WatchAnswer = Box<dyn Fn(&str) -> (Vec<Vec<u8>>, Option<i32>)>;

    #[derive(Default)]
    struct Fake {
        agent_ok: bool,
        calls: Vec<String>,
        budget: Option<Duration>,
        timeout: bool,
        devices_err: bool,
        /// Replaces the fake output of exec/shell/read_file/getprop when set.
        bytes: Option<Vec<u8>>,
        stopped: bool,
        stale: bool,
        last_max: usize,
        /// `(name, stdout, status)` per helper section: shell_v2 answers a helper script with
        /// these, bracketed by the sentinel found in the script itself.
        sections: Option<Vec<(&'static str, &'static [u8], i32)>>,
        /// What `shell_v2_watch` writes to the sink, as a function of the sentinel in the script.
        watch: Option<WatchAnswer>,
        /// `shell_v2_watch` answers its next calls with these server FAILs (nothing ran), in order.
        watch_fails: Vec<&'static str>,
    }

    fn nr() -> OpErr {
        OpErr {
            msg: "no agent".into(),
            may_have_run: false,
            timeout: false,
            stale: false,
        }
    }

    impl Ops for Fake {
        fn devices_json(&mut self, _d: Deadline) -> Result<Arc<str>, OpErr> {
            if self.stale {
                return Err(OpErr {
                    msg: "adb server version 40 doesn't match this client (41)".into(),
                    may_have_run: false,
                    timeout: false,
                    stale: true,
                });
            }
            if self.devices_err {
                return Err(OpErr {
                    msg: "adb server unreachable".into(),
                    may_have_run: false,
                    timeout: false,
                    stale: false,
                });
            }
            Ok(Arc::from(
                r#"[{"serial":"emulator-5568","state":"device"}]"#,
            ))
        }
        fn agent_getprop(
            &mut self,
            _s: Option<&str>,
            name: &str,
            dl: Deadline,
        ) -> Result<Vec<u8>, OpErr> {
            self.calls.push(format!("agent_getprop {name}"));
            self.budget = dl.remaining().ok();
            if self.timeout {
                return Err(OpErr {
                    msg: "timed out".into(),
                    may_have_run: false,
                    timeout: true,
                    stale: false,
                });
            }
            if self.agent_ok {
                Ok(self.bytes.clone().unwrap_or(b"Pixel".to_vec()))
            } else {
                Err(nr())
            }
        }
        fn agent_getprop_many(
            &mut self,
            _s: Option<&str>,
            names: &[String],
            _d: Deadline,
        ) -> Result<Vec<Vec<u8>>, OpErr> {
            self.calls
                .push(format!("agent_getprop_many {}", names.len()));
            if self.agent_ok {
                Ok(names
                    .iter()
                    .map(|n| self.bytes.clone().unwrap_or(n.clone().into_bytes()))
                    .collect())
            } else {
                Err(nr())
            }
        }
        fn agent_exec(
            &mut self,
            _s: Option<&str>,
            argv: &[String],
            _m: usize,
            _d: Deadline,
        ) -> Result<ExecResult, OpErr> {
            self.calls.push(format!("agent_exec {argv:?}"));
            self.last_max = _m;
            if self.agent_ok {
                Ok(ExecResult {
                    code: 0,
                    stdout: self.bytes.clone().unwrap_or(b"o".to_vec()),
                    stderr: vec![],
                    truncated: false,
                    stopped: false,
                })
            } else {
                Err(nr())
            }
        }
        fn agent_stat(
            &mut self,
            _s: Option<&str>,
            path: &str,
            _d: Deadline,
        ) -> Result<(u32, u64, i64), OpErr> {
            self.calls.push(format!("agent_stat {path}"));
            if self.agent_ok {
                Ok((0o100644, 9, 7))
            } else {
                Err(nr())
            }
        }
        fn agent_read_file(
            &mut self,
            _s: Option<&str>,
            path: &str,
            _d: Deadline,
        ) -> Result<Vec<u8>, OpErr> {
            self.calls.push(format!("agent_read_file {path}"));
            if self.agent_ok {
                Ok(self.bytes.clone().unwrap_or(b"data".to_vec()))
            } else {
                Err(nr())
            }
        }
        fn shell_v2_watch(
            &mut self,
            _s: Option<&str>,
            command: &str,
            dl: Deadline,
            sink: &mut dyn std::io::Write,
        ) -> Result<Option<i32>, OpErr> {
            self.calls.push(format!("watch {command}"));
            self.budget = dl.remaining().ok();
            if !self.watch_fails.is_empty() {
                return Err(OpErr {
                    msg: self.watch_fails.remove(0).into(),
                    may_have_run: false,
                    timeout: false,
                    stale: false,
                });
            }
            if self.timeout {
                return Err(OpErr {
                    msg: "timed out".into(),
                    may_have_run: true,
                    timeout: true,
                    stale: false,
                });
            }
            let sentinel = command
                .split("echo '")
                .nth(1)
                .or_else(|| command.split("echo \"").nth(1))
                .and_then(|r| r.split(' ').next())
                .expect("a sentinel in the script")
                .to_owned();
            let (chunks, exit) = (self.watch.as_ref().expect("watch answers"))(&sentinel);
            for c in chunks {
                if sink.write_all(&c).is_err() {
                    // the wait has its verdict: the session ends without an exit status
                    return Ok(None);
                }
            }
            Ok(exit)
        }

        fn shell_v2(
            &mut self,
            _s: Option<&str>,
            command: &str,
            _m: usize,
            _d: Deadline,
        ) -> Result<ExecResult, OpErr> {
            self.calls.push(format!("shell_v2 {command}"));
            self.last_max = _m;
            if let Some(parts) = &self.sections {
                // `echo '<sentinel> B <name>'; ...`: the sentinel is the first quoted token
                let sentinel = command
                    .strip_prefix("echo '")
                    .and_then(|r| r.split(" B ").next())
                    .expect("a helper script")
                    .to_owned();
                let mut out = Vec::new();
                for (n, o, c) in parts {
                    out.extend_from_slice(format!("{sentinel} B {n}\n").as_bytes());
                    out.extend_from_slice(o);
                    out.extend_from_slice(format!("\n{sentinel} E {n} {c}\n").as_bytes());
                }
                return Ok(ExecResult {
                    code: 0,
                    stdout: out,
                    stderr: Vec::new(),
                    truncated: self.stopped,
                    stopped: self.stopped,
                });
            }
            Ok(ExecResult {
                code: 0,
                stdout: self.bytes.clone().unwrap_or(b"Pixel\n".to_vec()),
                stderr: b"w".to_vec(),
                truncated: self.stopped,
                stopped: self.stopped,
            })
        }
    }

    fn call(f: &mut Fake, line: &str) -> Value {
        serde_json::from_str(&handle_line(line, f).expect("a response")).unwrap()
    }

    fn fake(agent_ok: bool) -> Fake {
        Fake {
            agent_ok,
            ..Default::default()
        }
    }

    #[test]
    fn ping_and_ids_are_echoed() {
        let r = call(
            &mut fake(true),
            r#"{"jsonrpc":"2.0","id":"a1","method":"ping"}"#,
        );
        assert_eq!(r["jsonrpc"], "2.0");
        assert_eq!(r["id"], "a1");
        assert_eq!(r["result"], "pong");
    }

    #[test]
    fn notifications_get_no_reply_but_still_run() {
        let mut f = fake(true);
        assert_eq!(
            handle_line(
                r#"{"jsonrpc":"2.0","method":"agent.getprop","params":{"name":"ro.x"}}"#,
                &mut f
            ),
            None
        );
        assert_eq!(f.calls, ["agent_getprop ro.x"]);
        // an id of null is still a request
        assert!(handle_line(r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#, &mut f).is_some());
        // malformed input is always answered, with a null id
        assert!(handle_line("{nope", &mut f).is_some());
    }

    #[test]
    fn devices_come_from_the_cache_and_errors_are_errors() {
        let r = call(
            &mut fake(true),
            r#"{"jsonrpc":"2.0","id":2,"method":"devices"}"#,
        );
        assert_eq!(r["result"][0]["serial"], "emulator-5568");
        let mut f = Fake {
            devices_err: true,
            ..fake(true)
        };
        let r = call(&mut f, r#"{"jsonrpc":"2.0","id":2,"method":"devices"}"#);
        assert_eq!(r["error"]["code"], ERR_DEVICE);
        assert!(r.get("result").is_none());
    }

    #[test]
    fn getprop_prefers_agent_and_says_so() {
        let mut f = fake(true);
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":3,"method":"agent.getprop","params":{"name":"ro.product.model"}}"#,
        );
        assert_eq!(r["result"]["value"], "Pixel");
        assert_eq!(r["result"]["via"], "agent");
        assert_eq!(f.calls, ["agent_getprop ro.product.model"]);
    }

    #[test]
    fn getprop_with_many_names_is_one_pipelined_agent_call() {
        let mut f = fake(true);
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":3,"method":"getprop","params":{"names":["a","b","c"]}}"#,
        );
        assert_eq!(r["result"]["values"], serde_json::json!(["a", "b", "c"]));
        assert_eq!(r["result"]["via"], "agent");
        assert_eq!(f.calls, ["agent_getprop_many 3"]);
    }

    #[test]
    fn getprop_falls_back_to_shell_v2_and_says_so() {
        let mut f = fake(false);
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":3,"method":"getprop","params":{"name":"ro.product.model"}}"#,
        );
        assert_eq!(r["result"]["value"], "Pixel");
        assert_eq!(r["result"]["via"], "shell-v2");
        assert_eq!(
            f.calls,
            [
                "agent_getprop ro.product.model",
                "shell_v2 getprop ro.product.model"
            ]
        );
        let mut f = fake(false);
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":3,"method":"getprop","params":{"names":["a","b"]}}"#,
        );
        assert_eq!(r["result"]["via"], "shell-v2");
        assert_eq!(
            f.calls,
            [
                "agent_getprop_many 2",
                "shell_v2 getprop a",
                "shell_v2 getprop b"
            ]
        );
    }

    // ---- the helpers as methods (#34) ----

    #[test]
    fn settings_get_is_one_shell_v2_call_and_never_the_agent() {
        let mut f = Fake {
            sections: Some(vec![("s0", b"2147483647\n", 0), ("s1", b"null\n", 0)]),
            ..fake(true)
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"settings.get","params":{"ns":"system","keys":["screen_off_timeout","nosuch"]}}"#,
        );
        assert_eq!(
            r["result"],
            serde_json::json!({"ok": true, "via": "shell-v2",
                "values": {"screen_off_timeout": "2147483647", "nosuch": null}})
        );
        assert_eq!(f.calls.len(), 1, "{:?}", f.calls);
        assert!(
            f.calls[0].starts_with("shell_v2 echo '@@adb2-"),
            "{:?}",
            f.calls
        );
        assert!(f.calls[0].contains("settings get system screen_off_timeout"));
    }

    #[test]
    fn a_failed_get_key_is_null_and_listed_in_errors() {
        let mut f = Fake {
            sections: Some(vec![("s0", b"good\n", 0), ("s1", b"", 255)]),
            ..fake(true)
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"settings.get","params":{"ns":"global","keys":["a","b"]}}"#,
        );
        assert_eq!(
            r["result"],
            serde_json::json!({"ok": false, "via": "shell-v2",
                "values": {"a": "good", "b": null}, "errors": {"b": 255}})
        );
    }

    #[test]
    fn settings_put_reads_back_and_says_which_key_stuck() {
        let mut f = Fake {
            sections: Some(vec![
                ("p0", b"", 0),
                ("g0", b"v 1\n", 0),
                ("p1", b"", 0),
                ("g1", b"other\n", 0),
            ]),
            ..fake(true)
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"settings.put","params":{"ns":"global","values":{"k1":"v 1","k2":"x"}}}"#,
        );
        assert_eq!(
            r["result"],
            serde_json::json!({"ok": false, "via": "shell-v2", "results": [
                {"key": "k1", "value": "v 1", "ok": true},
                {"key": "k2", "value": "other", "ok": false}]})
        );
        assert_eq!(f.calls.len(), 1);
        assert!(
            f.calls[0].contains("settings put global k1 'v 1'"),
            "{:?}",
            f.calls
        );
    }

    #[test]
    fn info_returns_the_info_object() {
        let names = adb2_core::info::SECTIONS;
        let parts: Vec<(&'static str, &'static [u8], i32)> =
            names.iter().map(|(n, _)| (*n, &b""[..], 1)).collect();
        let mut f = Fake {
            sections: Some(parts),
            ..fake(true)
        };
        let r = call(&mut f, r#"{"jsonrpc":"2.0","id":1,"method":"info"}"#);
        assert_eq!(r["result"]["via"], "shell-v2");
        assert!(r["result"]["info"]["model"].is_null());
        assert!(
            r["result"]["info"]
                .as_object()
                .unwrap()
                .contains_key("data_free_kb")
        );
        assert_eq!(f.calls.len(), 1);
    }

    #[test]
    fn helper_params_are_validated_and_nothing_runs() {
        for params in [
            r#"{"ns":"nosuch","keys":["k"]}"#,
            r#"{"ns":"system","keys":["bad key"]}"#,
            r#"{"ns":"system","keys":["k","k"]}"#,
            r#"{"ns":"system","keys":"k"}"#,
            r#"{"keys":["k"]}"#,
        ] {
            let mut f = fake(true);
            let r = call(
                &mut f,
                &format!(r#"{{"jsonrpc":"2.0","id":1,"method":"settings.get","params":{params}}}"#),
            );
            assert_eq!(r["error"]["code"], ERR_INVALID_PARAMS, "{params}");
            assert!(f.calls.is_empty(), "{params}");
        }
        let mut f = fake(true);
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"settings.put","params":{"ns":"global","values":{"k":"null"}}}"#,
        );
        assert_eq!(r["error"]["code"], ERR_INVALID_PARAMS);
        assert!(f.calls.is_empty());
    }

    #[test]
    fn a_cut_helper_stream_is_an_error_not_a_partial_result_and_is_not_retried() {
        let mut f = Fake {
            bytes: Some(b"garbage".to_vec()),
            ..fake(true)
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"settings.put","params":{"ns":"global","values":{"k":"v"}}}"#,
        );
        assert_eq!(r["error"]["code"], ERR_DEVICE);
        assert_eq!(f.calls.len(), 1, "a put is never run twice");
    }

    #[test]
    fn shell_always_runs_through_shell_v2_like_stock() {
        let mut f = fake(true);
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":4,"method":"shell","params":{"command":"true"}}"#,
        );
        assert_eq!(r["result"]["via"], "shell-v2");
        assert_eq!(r["result"]["stderr"], "w");
        assert_eq!(f.calls, ["shell_v2 true"]);
    }

    #[test]
    fn agent_exec_fallback_quotes_every_argument_like_stock() {
        let mut f = fake(false);
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":4,"method":"agent.exec","params":{"argv":["echo","a b; rm -rf x","it's","$HOME"]}}"#,
        );
        assert_eq!(r["result"]["via"], "shell-v2");
        assert_eq!(
            f.calls[1],
            "shell_v2 'echo' 'a b; rm -rf x' 'it'\\''s' '$HOME'"
        );
    }

    #[test]
    fn exec_failure_after_start_is_not_retried() {
        struct Dies(Vec<String>);
        impl Ops for Dies {
            fn devices_json(&mut self, _d: Deadline) -> Result<Arc<str>, OpErr> {
                Ok(Arc::from("[]"))
            }
            fn agent_getprop(
                &mut self,
                _: Option<&str>,
                _: &str,
                _: Deadline,
            ) -> Result<Vec<u8>, OpErr> {
                unreachable!()
            }
            fn agent_getprop_many(
                &mut self,
                _: Option<&str>,
                _: &[String],
                _: Deadline,
            ) -> Result<Vec<Vec<u8>>, OpErr> {
                unreachable!()
            }
            fn agent_exec(
                &mut self,
                _: Option<&str>,
                _: &[String],
                _: usize,
                _: Deadline,
            ) -> Result<ExecResult, OpErr> {
                Err(OpErr {
                    msg: "stream closed".into(),
                    may_have_run: true,
                    timeout: false,
                    stale: false,
                })
            }
            fn agent_stat(
                &mut self,
                _: Option<&str>,
                _: &str,
                _: Deadline,
            ) -> Result<(u32, u64, i64), OpErr> {
                unreachable!()
            }
            fn agent_read_file(
                &mut self,
                _: Option<&str>,
                _: &str,
                _: Deadline,
            ) -> Result<Vec<u8>, OpErr> {
                unreachable!()
            }
            fn shell_v2(
                &mut self,
                _: Option<&str>,
                c: &str,
                _: usize,
                _: Deadline,
            ) -> Result<ExecResult, OpErr> {
                self.0.push(c.into());
                unreachable!()
            }
            fn shell_v2_watch(
                &mut self,
                _: Option<&str>,
                c: &str,
                _: Deadline,
                _: &mut dyn std::io::Write,
            ) -> Result<Option<i32>, OpErr> {
                self.0.push(c.into());
                unreachable!()
            }
        }
        let mut d = Dies(vec![]);
        let r: Value = serde_json::from_str(
            &handle_line(
                r#"{"jsonrpc":"2.0","id":1,"method":"agent.exec","params":{"argv":["reboot"]}}"#,
                &mut d,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(r["error"]["code"], ERR_DEVICE);
        assert!(d.0.is_empty());
    }

    #[test]
    fn stat_and_read_file_use_the_agent_and_fall_back() {
        let mut f = fake(true);
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.stat","params":{"path":"/a b"}}"#,
        );
        assert_eq!(
            (r["result"]["size"].as_u64(), r["result"]["via"].as_str()),
            (Some(9), Some("agent"))
        );
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.read_file","params":{"path":"/x"}}"#,
        );
        assert_eq!(r["result"]["text"], "data");
        let mut f = fake(false);
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.read_file","params":{"path":"/a b; id"}}"#,
        );
        assert_eq!(r["result"]["via"], "shell-v2");
        assert_eq!(f.calls[1], "shell_v2 cat '/a b; id'");
    }

    #[test]
    fn every_request_has_a_deadline_and_a_timeout_is_typed() {
        let mut f = fake(true);
        call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.getprop","params":{"name":"x","timeout_ms":50}}"#,
        );
        assert!(f.budget.unwrap() <= Duration::from_millis(50));
        call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.getprop","params":{"name":"x"}}"#,
        );
        let default = f.budget.unwrap();
        assert!(
            default > Duration::from_secs(20) && default <= Duration::from_secs(30),
            "{default:?}"
        );
        f.timeout = true;
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.getprop","params":{"name":"x"}}"#,
        );
        assert_eq!(r["error"]["code"], ERR_TIMEOUT);
        assert_eq!(r["error"]["data"]["exit_code"], 30);
        assert_eq!(r["error"]["data"]["kind"], "timeout");
        // a timed-out getprop is not retried through shell v2
        assert_eq!(
            f.calls.iter().filter(|c| c.starts_with("shell_v2")).count(),
            0
        );
    }

    #[test]
    fn nul_in_any_argument_is_invalid_params_and_nothing_runs() {
        for req in [
            r#"{"jsonrpc":"2.0","id":1,"method":"shell","params":{"command":"echo a\u0000b"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.exec","params":{"argv":["echo","a\u0000b"]}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.stat","params":{"path":"/a\u0000b"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.read_file","params":{"path":"/a\u0000b"}}"#,
        ] {
            let mut f = fake(true);
            let r = call(&mut f, req);
            assert_eq!(r["error"]["code"], ERR_INVALID_PARAMS, "{req}");
            assert!(f.calls.is_empty(), "{req}: {:?}", f.calls);
        }
    }

    #[test]
    fn output_that_is_not_utf8_comes_back_as_base64_never_lossy() {
        let raw = vec![0xff, 0xfe, b'a'];
        let mut f = Fake {
            bytes: Some(raw.clone()),
            ..fake(true)
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"shell","params":{"command":"x"}}"#,
        );
        assert_eq!(r["result"]["stdout_b64"], "//5h");
        assert!(r["result"].get("stdout").is_none());
        assert_eq!(r["result"]["stdout_len"], 3);
        assert_eq!(r["result"]["stderr"], "w");
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.read_file","params":{"path":"/x"}}"#,
        );
        assert_eq!(r["result"]["data_b64"], "//5h");
        assert_eq!(r["result"]["len"], 3);
        assert!(r["result"].get("text").is_none());
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.getprop","params":{"name":"x"}}"#,
        );
        assert_eq!(r["result"]["value_b64"], "//5h");
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.getprop","params":{"names":["x","y"]}}"#,
        );
        assert_eq!(r["result"]["values"], serde_json::json!([null, null]));
        assert_eq!(
            r["result"]["values_b64"],
            serde_json::json!(["//5h", "//5h"])
        );
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        for (i, o) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(i.as_bytes()), o);
        }
    }

    #[test]
    fn output_cap_is_passed_down_and_a_stopped_stream_has_no_exit_code() {
        let mut f = fake(true);
        call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"shell","params":{"command":"x"}}"#,
        );
        assert_eq!(f.last_max, 8 * 1024 * 1024);
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"shell","params":{"command":"x","max_output_bytes":100}}"#,
        );
        assert_eq!(f.last_max, 100);
        assert_eq!(r["result"]["exit"], 0);
        assert_eq!(r["result"]["truncated"], false);
        f.stopped = true;
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"shell","params":{"command":"x"}}"#,
        );
        assert_eq!(r["result"]["truncated"], true);
        assert!(r["result"]["exit"].is_null(), "{r}");
        call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.exec","params":{"argv":["x"],"max_output_bytes":7}}"#,
        );
        assert_eq!(f.last_max, 7);
    }

    #[test]
    fn a_stale_server_is_its_own_error_code() {
        let mut f = Fake {
            stale: true,
            ..fake(true)
        };
        let r = call(&mut f, r#"{"jsonrpc":"2.0","id":2,"method":"devices"}"#);
        assert_eq!(r["error"]["code"], ERR_SERVER_VERSION);
        assert_eq!(
            r["error"]["message"],
            "adb server version 40 doesn't match this client (41)"
        );
    }

    #[test]
    fn protocol_errors() {
        let mut f = fake(true);
        assert_eq!(call(&mut f, "{nope")["error"]["code"], ERR_PARSE);
        assert_eq!(
            call(&mut f, r#"{"jsonrpc":"2.0","id":1}"#)["error"]["code"],
            ERR_INVALID_REQUEST
        );
        assert_eq!(
            call(&mut f, r#"{"jsonrpc":"2.0","id":1,"method":"nope"}"#)["error"]["code"],
            ERR_METHOD_NOT_FOUND
        );
        assert_eq!(
            call(
                &mut f,
                r#"{"jsonrpc":"2.0","id":1,"method":"getprop","params":{}}"#
            )["error"]["code"],
            ERR_INVALID_PARAMS
        );
        assert_eq!(
            call(
                &mut f,
                r#"{"jsonrpc":"2.0","id":1,"method":"agent.exec","params":{"argv":[]}}"#
            )["error"]["code"],
            ERR_INVALID_PARAMS
        );
        assert!(f.calls.is_empty());
        let e: Value = serde_json::from_str(&parse_error()).unwrap();
        assert_eq!(
            (e["error"]["code"].as_i64(), e["id"].is_null()),
            (Some(ERR_PARSE), true)
        );
    }

    #[test]
    fn simple_argv_rules() {
        assert_eq!(simple_argv("ro.x"), Some(vec!["ro.x".into()]));
        assert_eq!(simple_argv("echo $HOME"), None);
        assert_eq!(simple_argv("a;b"), None);
        assert_eq!(simple_argv("  "), None);
    }
    // ---- ui.dump / ui.release (#73) ----

    /// An `Ops` that serves only the UI methods; everything else is not reachable from them.
    #[derive(Default)]
    struct UiOps {
        seen: Vec<String>,
        fail: Option<crate::ui::Fail>,
        xml: Option<Vec<u8>>,
    }

    impl Ops for UiOps {
        fn devices_json(&mut self, _: Deadline) -> Result<Arc<str>, OpErr> {
            unreachable!()
        }
        fn agent_getprop(
            &mut self,
            _: Option<&str>,
            _: &str,
            _: Deadline,
        ) -> Result<Vec<u8>, OpErr> {
            unreachable!()
        }
        fn agent_getprop_many(
            &mut self,
            _: Option<&str>,
            _: &[String],
            _: Deadline,
        ) -> Result<Vec<Vec<u8>>, OpErr> {
            unreachable!()
        }
        fn agent_exec(
            &mut self,
            _: Option<&str>,
            _: &[String],
            _: usize,
            _: Deadline,
        ) -> Result<ExecResult, OpErr> {
            unreachable!()
        }
        fn agent_stat(
            &mut self,
            _: Option<&str>,
            _: &str,
            _: Deadline,
        ) -> Result<(u32, u64, i64), OpErr> {
            unreachable!()
        }
        fn agent_read_file(
            &mut self,
            _: Option<&str>,
            _: &str,
            _: Deadline,
        ) -> Result<Vec<u8>, OpErr> {
            unreachable!()
        }
        fn shell_v2(
            &mut self,
            _: Option<&str>,
            _: &str,
            _: usize,
            _: Deadline,
        ) -> Result<ExecResult, OpErr> {
            unreachable!()
        }
        fn shell_v2_watch(
            &mut self,
            _: Option<&str>,
            _: &str,
            _: Deadline,
            _: &mut dyn std::io::Write,
        ) -> Result<Option<i32>, OpErr> {
            unreachable!()
        }
        fn ui_dump(
            &mut self,
            serial: Option<&str>,
            req: &crate::ui::DumpReq,
            _: Deadline,
        ) -> Result<crate::ui::DumpReply, crate::ui::OpFail> {
            self.seen.push(format!(
                "dump {serial:?} idle={} via={:?} ttl={:?}",
                req.idle_ms, req.via, req.ttl
            ));
            if let Some(f) = self.fail.clone() {
                return Err(crate::ui::OpFail::Typed(f));
            }
            Ok(crate::ui::DumpReply {
                xml: self
                    .xml
                    .clone()
                    .unwrap_or_else(|| b"<?xml version='1.0'?><hierarchy/>".to_vec()),
                via: "agent",
                helper: Some("warm"),
                fallback_reason: None,
            })
        }
        fn ui_release(
            &mut self,
            serial: Option<&str>,
            _: Deadline,
        ) -> Result<bool, crate::ui::OpFail> {
            self.seen.push(format!("release {serial:?}"));
            Ok(true)
        }
    }

    fn ui_call(o: &mut UiOps, line: &str) -> Value {
        serde_json::from_str(&handle_line(line, o).expect("a response")).unwrap()
    }

    #[test]
    fn ui_dump_returns_the_xml_with_its_route_and_defaults_to_stocks_idle() {
        let mut o = UiOps::default();
        let r = ui_call(
            &mut o,
            r#"{"jsonrpc":"2.0","id":1,"method":"ui.dump","params":{"serial":"emu-1"}}"#,
        );
        assert_eq!(
            r["result"],
            serde_json::json!({"xml": "<?xml version='1.0'?><hierarchy/>", "bytes": 33,
                "idle_ms": 1000, "via": "agent", "helper": "warm"})
        );
        assert_eq!(o.seen, ["dump Some(\"emu-1\") idle=1000 via=Auto ttl=None"]);
        let r = ui_call(
            &mut o,
            r#"{"jsonrpc":"2.0","id":2,"method":"ui.dump","params":{"idle_ms":0,"via":"agent","ttl_secs":30}}"#,
        );
        assert_eq!(r["result"]["idle_ms"], 0);
        assert_eq!(o.seen[1], "dump None idle=0 via=Agent ttl=Some(30)");
    }

    #[test]
    fn ui_dump_rejects_bad_params_before_touching_the_device() {
        let mut o = UiOps::default();
        for p in [
            r#"{"idle_ms":-1}"#,
            r#"{"idle_ms":"5"}"#,
            r#"{"via":"native"}"#,
            r#"{"via":"stock","idle_ms":0}"#,
            r#"{"ttl_secs":0}"#,
        ] {
            let r = ui_call(
                &mut o,
                &format!(r#"{{"jsonrpc":"2.0","id":1,"method":"ui.dump","params":{p}}}"#),
            );
            assert_eq!(r["error"]["code"], ERR_INVALID_PARAMS, "{p}");
        }
        assert!(o.seen.is_empty());
    }

    #[test]
    fn a_typed_ui_error_keeps_its_kind() {
        let mut o = UiOps {
            fail: Some(crate::ui::Fail::new(
                "ui_not_idle",
                "no idle state within 1000 ms",
            )),
            ..Default::default()
        };
        let r = ui_call(
            &mut o,
            r#"{"jsonrpc":"2.0","id":1,"method":"ui.dump","params":{}}"#,
        );
        assert_eq!(r["error"]["code"], ERR_DEVICE);
        assert_eq!(r["error"]["data"]["kind"], "ui_not_idle");
        assert_eq!(r["error"]["message"], "no idle state within 1000 ms");
    }

    const FIND_XML: &[u8] = b"<hierarchy><node index=\"0\" text=\"Gmail\" resource-id=\"\" class=\"android.widget.TextView\" package=\"p\" content-desc=\"Gmail\" clickable=\"true\" enabled=\"true\" focused=\"false\" bounds=\"[305,1581][521,1834]\" /><node index=\"1\" text=\"Gmail\" class=\"c\" package=\"p\" bounds=\"[0,0][4,4]\" /></hierarchy>";

    #[test]
    fn ui_find_answers_with_the_matches_and_the_dumps_route() {
        let mut o = UiOps {
            xml: Some(FIND_XML.to_vec()),
            ..Default::default()
        };
        let r = ui_call(
            &mut o,
            r#"{"jsonrpc":"2.0","id":1,"method":"ui.find","params":{"serial":"emu-1","text":"Gmail","idle_ms":0,"via":"agent"}}"#,
        );
        let res = &r["result"];
        assert_eq!(res["count"], 2, "{r}");
        assert_eq!(res["via"], "agent");
        assert_eq!(res["helper"], "warm");
        assert_eq!(
            res["query"],
            serde_json::json!({"by": "text", "value": "Gmail", "contains": false})
        );
        assert!(res.get("xml").is_none());
        assert_eq!(res["matches"][0]["center"], serde_json::json!([413, 1707]));
        assert_eq!(res["matches"][0]["path"], serde_json::json!([0]));
        assert_eq!(res["matches"][1]["path"], serde_json::json!([1]));
        assert_eq!(o.seen, ["dump Some(\"emu-1\") idle=0 via=Agent ttl=None"]);
        // contains, and the other two fields
        let r = ui_call(
            &mut o,
            r#"{"jsonrpc":"2.0","id":2,"method":"ui.find","params":{"desc":"mai","contains":true}}"#,
        );
        assert_eq!(r["result"]["count"], 1, "{r}");
        assert_eq!(r["result"]["query"]["by"], "desc");
        assert_eq!(r["result"]["query"]["contains"], true);
    }

    #[test]
    fn ui_find_with_no_match_is_the_typed_no_match_error() {
        let mut o = UiOps {
            xml: Some(FIND_XML.to_vec()),
            ..Default::default()
        };
        let r = ui_call(
            &mut o,
            r#"{"jsonrpc":"2.0","id":1,"method":"ui.find","params":{"id":"nope"}}"#,
        );
        assert_eq!(r["error"]["code"], ERR_DEVICE, "{r}");
        assert_eq!(r["error"]["data"]["kind"], "ui_no_match");
        assert_eq!(r["error"]["data"]["count"], 0);
    }

    #[test]
    fn ui_find_needs_exactly_one_selector_before_touching_the_device() {
        let mut o = UiOps::default();
        for p in [
            r#"{}"#,
            r#"{"text":"a","id":"b"}"#,
            r#"{"text":""}"#,
            r#"{"text":5}"#,
            r#"{"text":"a","contains":"yes"}"#,
            r#"{"text":"a","via":"native"}"#,
            r#"{"text":"a","via":"stock","idle_ms":0}"#,
        ] {
            let r = ui_call(
                &mut o,
                &format!(r#"{{"jsonrpc":"2.0","id":1,"method":"ui.find","params":{p}}}"#),
            );
            assert_eq!(r["error"]["code"], ERR_INVALID_PARAMS, "{p}: {r}");
        }
        assert!(o.seen.is_empty());
    }

    #[test]
    fn ui_release_reports_whether_a_helper_was_running() {
        let mut o = UiOps::default();
        let r = ui_call(
            &mut o,
            r#"{"jsonrpc":"2.0","id":1,"method":"ui.release","params":{"serial":"emu-1"}}"#,
        );
        assert_eq!(
            r["result"],
            serde_json::json!({"released": true, "via": "agent"})
        );
    }

    #[test]
    fn a_session_without_the_ui_route_says_so() {
        // the default trait methods: a fake that never heard of ui.dump
        let mut f = fake(true);
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"ui.dump","params":{}}"#,
        );
        assert!(
            r["error"]["message"]
                .as_str()
                .unwrap()
                .contains("not available")
        );
    }

    fn boot_rounds(values: &'static [&'static str]) -> WatchAnswer {
        Box::new(move |s| {
            (
                values
                    .iter()
                    .map(|v| format!("{s} B boot\n{v}\n{s} E boot 0\n").into_bytes())
                    .collect(),
                Some(0),
            )
        })
    }

    #[test]
    fn wait_boot_ends_on_the_first_round_that_reads_one() {
        let mut f = Fake {
            watch: Some(boot_rounds(&["0", "0", "1", "9"])),
            ..Default::default()
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.boot","params":{"interval_ms":100}}"#,
        );
        let v = &r["result"];
        assert_eq!(
            (
                v["ok"].clone(),
                v["boot_completed"].clone(),
                v["polls"].clone(),
                v["via"].clone(),
                v["interval_ms"].clone()
            ),
            (
                true.into(),
                true.into(),
                3.into(),
                "shell-v2".into(),
                100.into()
            )
        );
        assert!(
            f.calls[0].starts_with("watch i=0; while [ $i -lt "),
            "{:?}",
            f.calls
        );
    }

    #[test]
    fn wait_methods_default_to_their_own_timeout_and_a_request_overrides_it() {
        let mut f = Fake {
            watch: Some(boot_rounds(&["1"])),
            ..Default::default()
        };
        call(&mut f, r#"{"jsonrpc":"2.0","id":1,"method":"wait.boot"}"#);
        let b = f.budget.unwrap();
        assert!(
            b > Duration::from_secs(179) && b <= Duration::from_secs(180),
            "{b:?}"
        );
        call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.boot","params":{"timeout_ms":5000}}"#,
        );
        assert!(f.budget.unwrap() <= Duration::from_secs(5));
        // ordinary methods keep the session default
        call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"getprop","params":{"name":"x"}}"#,
        );
        assert!(f.budget.unwrap() <= Duration::from_millis(DEFAULT_TIMEOUT_MS));
    }

    #[test]
    fn wait_timeout_is_typed_with_the_wait_fields_and_bad_params_run_nothing() {
        let mut f = Fake {
            timeout: true,
            watch: Some(boot_rounds(&[])),
            ..Default::default()
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.boot","params":{"timeout_ms":50}}"#,
        );
        assert_eq!(r["error"]["code"], ERR_TIMEOUT);
        assert_eq!(r["error"]["data"]["exit_code"], 30);
        assert_eq!(r["error"]["data"]["kind"], "timeout");
        let n = f.calls.len();
        for bad in [
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.log","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.log","params":{"regex":""}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.log","params":{"regex":"a","tag":"b c"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.boot","params":{"interval_ms":1}}"#,
        ] {
            let r = call(&mut f, bad);
            assert_eq!(r["error"]["code"], ERR_INVALID_PARAMS, "{bad}");
        }
        assert_eq!(f.calls.len(), n);
    }

    #[test]
    fn wait_log_reads_the_start_time_and_the_line_from_one_stream() {
        let mut f = Fake {
            watch: Some(Box::new(|s| {
                (
                    vec![format!("{s} T 1797858683.766410776\n{s} B log\n--------- beginning of main\n12-21 20:11:23.789  5223  5223 I adb2wait: mark-1\n\n{s} E log 0\n").into_bytes()],
                    Some(0),
                )
            })),
            ..Default::default()
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.log","params":{"regex":"mark-1","tag":"adb2wait"}}"#,
        );
        let v = &r["result"];
        assert_eq!(
            (v["line"].clone(), v["tag"].clone(), v["since"].clone()),
            (
                "12-21 20:11:23.789  5223  5223 I adb2wait: mark-1".into(),
                "adb2wait".into(),
                "1797858683.766410776".into()
            )
        );
        assert!(
            !f.calls[0].contains("mark-1"),
            "the regex text is not on the command line"
        );
        // logcat failing is a device error carrying its status
        f.watch = Some(Box::new(|s| {
            (
                vec![format!("{s} T 1.5\n{s} B log\n\n{s} E log 1\n").into_bytes()],
                Some(0),
            )
        }));
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.log","params":{"regex":"x"}}"#,
        );
        assert_eq!(r["error"]["code"], ERR_DEVICE);
        assert_eq!(r["error"]["data"]["exit_code"], 1);
    }

    #[test]
    fn wait_boot_keeps_polling_while_the_device_is_absent_like_the_cli() {
        // review of #166, S1: the server FAILs before any service request; nothing ran
        let mut f = Fake {
            watch: Some(boot_rounds(&["1"])),
            watch_fails: vec![
                "device 'emu-1' not found",
                "no devices/emulators found",
                "device offline",
            ],
            ..Default::default()
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.boot","params":{"timeout_ms":5000}}"#,
        );
        assert_eq!(r["result"]["boot_completed"], true, "{r}");
        assert_eq!(f.calls.len(), 4);
        // the three absent attempts count as polls, as the CLI counts them
        assert_eq!(r["result"]["polls"], 4, "{r}");
        // only `wait.boot` and `ready` wait for the device: `wait.log` on an absent device ends at once
        let mut f = Fake {
            watch: Some(boot_rounds(&["1"])),
            watch_fails: vec!["device 'emu-1' not found"; 3],
            ..Default::default()
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.log","params":{"regex":"x","timeout_ms":5000}}"#,
        );
        assert_eq!(r["error"]["code"], ERR_DEVICE, "{r}");
        assert_eq!(f.calls.len(), 1);
        // what waiting cannot fix ends it at once
        for msg in ["device unauthorized.", "more than one device/emulator"] {
            let mut f = Fake {
                watch: Some(boot_rounds(&["1"])),
                watch_fails: vec![msg],
                ..Default::default()
            };
            let r = call(
                &mut f,
                r#"{"jsonrpc":"2.0","id":1,"method":"wait.boot","params":{"timeout_ms":5000}}"#,
            );
            assert_eq!(r["error"]["code"], ERR_DEVICE, "{msg}");
            assert_eq!(f.calls.len(), 1, "{msg}");
        }
        // a device that never appears ends with the budget, typed as a timeout
        let mut f = Fake {
            watch: Some(boot_rounds(&["1"])),
            watch_fails: vec!["device 'emu-1' not found"; 100],
            ..Default::default()
        };
        let t = std::time::Instant::now();
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.boot","params":{"timeout_ms":300}}"#,
        );
        assert_eq!(r["error"]["code"], ERR_TIMEOUT, "{r}");
        // a timeout counts the absent attempts too (the CLI counts them the same way: about 15, measured 14-15, at --timeout 1500)
        assert_eq!(r["error"]["data"]["polls"], f.calls.len(), "{r}");
        assert!(f.calls.len() >= 2, "{r}");
        assert!(t.elapsed() < Duration::from_secs(3));
    }

    fn a04(name: &str) -> String {
        std::fs::read_to_string(format!(
            "{}/../adb2-core/tests/fixtures/wait/a04/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }

    /// Rounds of named sections `(name, stdout, status)`, framed like the device loop.
    fn section_rounds(
        rounds: Vec<Vec<(&'static str, String, i32)>>,
        exit: Option<i32>,
    ) -> WatchAnswer {
        Box::new(move |s| {
            (
                rounds
                    .iter()
                    .map(|r| {
                        r.iter()
                            .map(|(n, out, c)| format!("{s} B {n}\n{out}\n{s} E {n} {c}\n"))
                            .collect::<String>()
                            .into_bytes()
                    })
                    .collect(),
                exit,
            )
        })
    }

    #[test]
    fn the_pr2_methods_answer_with_their_fields_and_their_own_default_timeouts() {
        let l = "com.sec.android.emergencylauncher";
        type Case = (String, WatchAnswer, u64, Vec<(&'static str, Value)>);
        let cases: Vec<Case> = vec![
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"ready","params":{"min_free_mb":1000}}"#.into(),
                section_rounds(
                    vec![vec![
                        ("boot", "1".into(), 0),
                        (
                            "pm",
                            "package:/system/framework/framework-res.apk".into(),
                            0,
                        ),
                        ("data_df", a04("data_df.txt"), 0),
                        ("keyguard", a04("keyguard_locked.txt"), 0),
                    ]],
                    None,
                ),
                180,
                vec![
                    ("boot_completed", true.into()),
                    ("package_manager", true.into()),
                    ("data_free_mb", 11307.into()),
                    ("min_free_mb", 1000.into()),
                    ("keyguard_locked", true.into()),
                ],
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"wait.gone","params":{"package":"com.x"}}"#
                    .into(),
                section_rounds(
                    vec![
                        vec![("pids", "5 6".into(), 0)],
                        vec![("pids", String::new(), 1)],
                    ],
                    None,
                ),
                30,
                vec![("pids", serde_json::json!([])), ("polls", 2.into())],
            ),
            (
                format!(
                    r#"{{"jsonrpc":"2.0","id":1,"method":"wait.activity","params":{{"activity":"{l}/.LauncherActivity"}}}}"#
                ),
                section_rounds(vec![vec![("foreground", a04("foreground.txt"), 0)]], None),
                30,
                vec![("activity", format!("{l}/{l}.LauncherActivity").into())],
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"wait.cool","params":{"max_temp":40}}"#.into(),
                section_rounds(
                    vec![vec![
                        ("battery", "356".into(), 0),
                        ("thermal", a04("thermalservice.txt"), 0),
                    ]],
                    None,
                ),
                900,
                vec![
                    ("battery_c", 35.6.into()),
                    ("skin_c", 38.0.into()),
                    ("thermal_status", 0.into()),
                    ("max_temp", 40.0.into()),
                ],
            ),
        ];
        for (req, watch, default_s, fields) in cases {
            let mut f = Fake {
                watch: Some(watch),
                ..Default::default()
            };
            let r = call(&mut f, &req);
            let v = &r["result"];
            assert_eq!(
                (v["ok"].clone(), v["via"].clone()),
                (true.into(), "shell-v2".into()),
                "{req}: {r}"
            );
            for (k, want) in fields {
                assert_eq!(v[k], want, "{req}: {k}");
            }
            let b = f.budget.unwrap();
            assert!(
                b > Duration::from_secs(default_s - 1) && b <= Duration::from_secs(default_s),
                "{req}: {b:?}"
            );
        }
    }

    #[test]
    fn ready_below_min_free_at_the_deadline_is_a_device_error_with_the_reason() {
        let rounds = || {
            section_rounds(
                vec![vec![
                    ("boot", "1".into(), 0),
                    (
                        "pm",
                        "package:/system/framework/framework-res.apk".into(),
                        0,
                    ),
                    ("data_df", a04("data_df.txt"), 0),
                    ("keyguard", a04("keyguard_locked.txt"), 0),
                ]],
                Some(0),
            )
        };
        let mut f = Fake {
            watch: Some(rounds()),
            ..Default::default()
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"ready","params":{"min_free_mb":50000}}"#,
        );
        let e = &r["error"];
        assert_eq!(e["code"], ERR_DEVICE, "{r}");
        assert_eq!(
            (e["data"]["kind"].clone(), e["data"]["exit_code"].clone()),
            ("data_free_below_min".into(), 20.into())
        );
        assert!(
            e["message"]
                .as_str()
                .unwrap()
                .contains("11307 MB free, below min_free_mb 50000"),
            "{r}"
        );
        // without a minimum the same rounds are a plain timeout
        let mut f = Fake {
            watch: Some(section_rounds(
                vec![vec![
                    ("boot", "0".into(), 0),
                    ("pm", String::new(), 20),
                    ("data_df", a04("data_df.txt"), 0),
                    ("keyguard", a04("keyguard_locked.txt"), 0),
                ]],
                Some(0),
            )),
            ..Default::default()
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"ready","params":{"min_free_mb":50000}}"#,
        );
        assert_eq!(r["error"]["code"], ERR_TIMEOUT, "{r}");
    }

    #[test]
    fn the_pr2_methods_refuse_bad_params_before_running_anything() {
        let mut f = Fake::default();
        for bad in [
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.gone","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.gone","params":{"package":"a;b"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.gone","params":{"package":5}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.activity","params":{"activity":"a/b/c"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.activity","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.cool","params":{"max_temp":"hot"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.cool","params":{"max_temp":120}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"ready","params":{"min_free_mb":-1}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"ready","params":{"min_free_mb":18446744073709551615}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"ready","params":{"unlocked":"yes"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"ready","params":{"interval_ms":1}}"#,
        ] {
            let r = call(&mut f, bad);
            assert_eq!(r["error"]["code"], ERR_INVALID_PARAMS, "{bad}: {r}");
        }
        assert!(f.calls.is_empty(), "{:?}", f.calls);
    }

    #[test]
    fn ready_waits_for_an_absent_device_like_wait_boot_and_gone_does_not() {
        let round = || {
            section_rounds(
                vec![vec![
                    ("boot", "1".into(), 0),
                    (
                        "pm",
                        "package:/system/framework/framework-res.apk".into(),
                        0,
                    ),
                    ("data_df", a04("data_df.txt"), 0),
                    ("keyguard", a04("keyguard_locked.txt"), 0),
                ]],
                None,
            )
        };
        let mut f = Fake {
            watch: Some(round()),
            watch_fails: vec!["device 'emu-1' not found", "device offline"],
            ..Default::default()
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"ready","params":{"timeout_ms":5000}}"#,
        );
        assert_eq!(
            (r["result"]["ok"].clone(), r["result"]["polls"].clone()),
            (true.into(), 3.into()),
            "{r}"
        );
        let mut f = Fake {
            watch: Some(section_rounds(vec![vec![("pids", String::new(), 1)]], None)),
            watch_fails: vec!["device 'emu-1' not found"],
            ..Default::default()
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.gone","params":{"package":"a","timeout_ms":5000}}"#,
        );
        assert_eq!(r["error"]["code"], ERR_DEVICE, "{r}");
        assert_eq!(f.calls.len(), 1);
    }

    #[test]
    fn wait_loop_that_exits_early_is_a_device_error_not_a_timeout() {
        let mut f = Fake {
            watch: Some(Box::new(|s| {
                (
                    vec![format!("{s} B boot\n0\n{s} E boot 0\n").into_bytes()],
                    Some(143),
                )
            })),
            ..Default::default()
        };
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":1,"method":"wait.boot","params":{"timeout_ms":60000}}"#,
        );
        assert_eq!(r["error"]["code"], ERR_DEVICE, "{r}");
        assert_eq!(r["error"]["data"]["exit_code"], 143);
    }
}
