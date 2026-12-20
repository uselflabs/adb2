//! Newline-delimited JSON-RPC 2.0 for `adb2 serve --stdio`. Pure: all device access goes through
//! [`Ops`], so routing and error shapes are tested without a device.

use serde_json::Value;
use std::sync::Arc;

pub const ERR_PARSE: i64 = -32700;
pub const ERR_INVALID_REQUEST: i64 = -32600;
pub const ERR_METHOD_NOT_FOUND: i64 = -32601;
pub const ERR_INVALID_PARAMS: i64 = -32602;
/// Server-defined: the device operation failed.
pub const ERR_DEVICE: i64 = -32000;

pub struct OpErr {
    pub msg: String,
    /// The operation may already have run on the device, so it must not be retried elsewhere.
    pub may_have_run: bool,
}

pub struct ExecResult {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub trait Ops {
    /// JSON array text of `{"serial":..,"state":..}`, from the track-devices cache.
    fn devices_json(&mut self) -> Arc<str>;
    fn agent_getprop(&mut self, serial: Option<&str>, name: &str) -> Result<Vec<u8>, OpErr>;
    fn agent_exec(&mut self, serial: Option<&str>, argv: &[String]) -> Result<ExecResult, OpErr>;
    fn shell_v2(&mut self, serial: Option<&str>, command: &str) -> Result<ExecResult, OpErr>;
}

/// A command with no shell syntax runs as plain argv; anything else needs `sh`.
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

struct RpcErr(i64, String);

fn err_line(id: &Value, code: i64, msg: &str) -> String {
    serde_json::json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":msg}}).to_string()
}

fn ok_line(id: &Value, result: Value) -> String {
    serde_json::json!({"jsonrpc":"2.0","id":id,"result":result}).to_string()
}

fn param_str<'a>(p: &'a Value, key: &str) -> Result<&'a str, RpcErr> {
    p.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| RpcErr(ERR_INVALID_PARAMS, format!("params.{key} must be a string")))
}

fn dev_err(e: OpErr) -> RpcErr {
    RpcErr(ERR_DEVICE, e.msg)
}

fn exec_json(r: ExecResult, via: &str) -> Value {
    serde_json::json!({
        "exit": r.code,
        "stdout": lossy(&r.stdout),
        "stderr": lossy(&r.stderr),
        "via": via,
    })
}

fn getprop_one(
    ops: &mut dyn Ops,
    serial: Option<&str>,
    name: &str,
) -> Result<(String, &'static str), RpcErr> {
    if simple_argv(name).is_none_or(|v| v.len() != 1) {
        return Err(RpcErr(ERR_INVALID_PARAMS, "bad property name".into()));
    }
    match ops.agent_getprop(serial, name) {
        Ok(v) => return Ok((lossy(&v), "agent")),
        Err(e) if e.may_have_run => return Err(dev_err(e)),
        Err(_) => {}
    }
    let r = ops
        .shell_v2(serial, &format!("getprop {name}"))
        .map_err(dev_err)?;
    let v = lossy(&r.stdout);
    Ok((v.strip_suffix('\n').unwrap_or(&v).to_string(), "shell-v2"))
}

fn dispatch(method: &str, params: &Value, ops: &mut dyn Ops) -> Result<Value, RpcErr> {
    let serial = params.get("serial").and_then(Value::as_str);
    match method {
        "ping" => Ok(Value::from("pong")),
        "getprop" | "agent.getprop" => {
            if let Some(names) = params.get("names").and_then(Value::as_array) {
                let mut values = Vec::new();
                let mut via = "agent";
                for n in names {
                    let n = n.as_str().ok_or_else(|| {
                        RpcErr(ERR_INVALID_PARAMS, "names must be strings".into())
                    })?;
                    let (v, w) = getprop_one(ops, serial, n)?;
                    if w != "agent" {
                        via = w;
                    }
                    values.push(v);
                }
                return Ok(serde_json::json!({"values": values, "via": via}));
            }
            let (value, via) = getprop_one(ops, serial, param_str(params, "name")?)?;
            Ok(serde_json::json!({"value": value, "via": via}))
        }
        "agent.exec" | "shell" => {
            let (argv, command) = if method == "agent.exec" {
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
                    RpcErr(
                        ERR_INVALID_PARAMS,
                        "params.argv must be a non-empty string array".into(),
                    )
                })?;
                let command = argv.join(" ");
                (Some(argv), command)
            } else {
                let c = param_str(params, "command")?;
                (simple_argv(c), c.to_string())
            };
            if let Some(argv) = argv {
                match ops.agent_exec(serial, &argv) {
                    Ok(r) => return Ok(exec_json(r, "agent")),
                    Err(e) if e.may_have_run => return Err(dev_err(e)),
                    Err(_) => {}
                }
            }
            Ok(exec_json(
                ops.shell_v2(serial, &command).map_err(dev_err)?,
                "shell-v2",
            ))
        }
        m => Err(RpcErr(ERR_METHOD_NOT_FOUND, format!("unknown method {m}"))),
    }
}

/// Handle one request line; the returned string is the response line (no trailing newline).
pub fn handle_line(line: &str, ops: &mut dyn Ops) -> String {
    let Ok(req) = serde_json::from_str::<Value>(line) else {
        return err_line(&Value::Null, ERR_PARSE, "parse error");
    };
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let Some(method) = req.get("method").and_then(Value::as_str) else {
        return err_line(&id, ERR_INVALID_REQUEST, "missing method");
    };
    if method == "devices" {
        // Hot path: the cache is already JSON, splice it in without re-parsing.
        let devices = ops.devices_json();
        return format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{devices}}}"#);
    }
    let params = req.get("params").cloned().unwrap_or(Value::Null);
    match dispatch(method, &params, ops) {
        Ok(v) => ok_line(&id, v),
        Err(RpcErr(c, m)) => err_line(&id, c, &m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        agent_ok: bool,
        calls: Vec<String>,
    }

    impl Ops for Fake {
        fn devices_json(&mut self) -> Arc<str> {
            Arc::from(r#"[{"serial":"emulator-5568","state":"device"}]"#)
        }
        fn agent_getprop(&mut self, _s: Option<&str>, name: &str) -> Result<Vec<u8>, OpErr> {
            self.calls.push(format!("agent_getprop {name}"));
            if self.agent_ok {
                Ok(b"Pixel".to_vec())
            } else {
                Err(OpErr {
                    msg: "no agent".into(),
                    may_have_run: false,
                })
            }
        }
        fn agent_exec(&mut self, _s: Option<&str>, argv: &[String]) -> Result<ExecResult, OpErr> {
            self.calls.push(format!("agent_exec {argv:?}"));
            if self.agent_ok {
                Ok(ExecResult {
                    code: 0,
                    stdout: b"o".to_vec(),
                    stderr: vec![],
                })
            } else {
                Err(OpErr {
                    msg: "no agent".into(),
                    may_have_run: false,
                })
            }
        }
        fn shell_v2(&mut self, _s: Option<&str>, command: &str) -> Result<ExecResult, OpErr> {
            self.calls.push(format!("shell_v2 {command}"));
            Ok(ExecResult {
                code: 0,
                stdout: b"Pixel\n".to_vec(),
                stderr: b"w".to_vec(),
            })
        }
    }

    fn call(f: &mut Fake, line: &str) -> Value {
        serde_json::from_str(&handle_line(line, f)).unwrap()
    }

    fn fake(agent_ok: bool) -> Fake {
        Fake {
            agent_ok,
            calls: vec![],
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
    fn devices_come_from_the_cache() {
        let r = call(
            &mut fake(true),
            r#"{"jsonrpc":"2.0","id":2,"method":"devices"}"#,
        );
        assert_eq!(r["result"][0]["serial"], "emulator-5568");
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
    }

    #[test]
    fn shell_simple_argv_goes_to_agent_complex_to_sh() {
        let mut f = fake(true);
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":4,"method":"shell","params":{"command":"true"}}"#,
        );
        assert_eq!(
            (r["result"]["via"].as_str(), r["result"]["exit"].as_i64()),
            (Some("agent"), Some(0))
        );
        let r = call(
            &mut f,
            r#"{"jsonrpc":"2.0","id":5,"method":"shell","params":{"command":"echo a | cat"}}"#,
        );
        assert_eq!(r["result"]["via"], "shell-v2");
        assert_eq!(r["result"]["stderr"], "w");
        assert_eq!(f.calls, ["agent_exec [\"true\"]", "shell_v2 echo a | cat"]);
    }

    #[test]
    fn exec_failure_after_start_is_not_retried() {
        struct Dies(Vec<String>);
        impl Ops for Dies {
            fn devices_json(&mut self) -> Arc<str> {
                Arc::from("[]")
            }
            fn agent_getprop(&mut self, _: Option<&str>, _: &str) -> Result<Vec<u8>, OpErr> {
                unreachable!()
            }
            fn agent_exec(&mut self, _: Option<&str>, _: &[String]) -> Result<ExecResult, OpErr> {
                Err(OpErr {
                    msg: "stream closed".into(),
                    may_have_run: true,
                })
            }
            fn shell_v2(&mut self, _: Option<&str>, c: &str) -> Result<ExecResult, OpErr> {
                self.0.push(c.into());
                unreachable!()
            }
        }
        let mut d = Dies(vec![]);
        let r: Value = serde_json::from_str(&handle_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"agent.exec","params":{"argv":["reboot"]}}"#,
            &mut d,
        ))
        .unwrap();
        assert_eq!(r["error"]["code"], ERR_DEVICE);
        assert!(d.0.is_empty());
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
        assert!(f.calls.is_empty());
    }

    #[test]
    fn simple_argv_rules() {
        assert_eq!(
            simple_argv("getprop ro.x"),
            Some(vec!["getprop".into(), "ro.x".into()])
        );
        assert_eq!(simple_argv("echo $HOME"), None);
        assert_eq!(simple_argv("a;b"), None);
        assert_eq!(simple_argv("  "), None);
    }
}
