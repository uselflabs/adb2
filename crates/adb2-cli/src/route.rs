//! The route table (ADR-0004 §1): one place that says, per command or helper, which path serves it
//! by default (`native`, `agent` or `stock`), which `--via` values it accepts, the saved
//! benchmark that justifies a non-stock default, and the stock recipe it replaces. It is data:
//! dispatch asks [`decide`], and `help --json` / `rpc.discover` print [`help_value`] from the same
//! rows, so the documentation of a route cannot drift from the route.
//!
//! Plain-mode routing is unchanged by the table: `Via::Auto` proceeds exactly as before (native
//! where `opts::plan` accepts, else stock). Only an explicit `--via` changes anything.

use serde_json::{Value, json};

/// `--via`: which path must serve the command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Via {
    #[default]
    Auto,
    Native,
    Agent,
    Stock,
}

impl Via {
    pub fn parse(v: &str) -> Result<Via, String> {
        match v {
            "auto" => Ok(Via::Auto),
            "native" => Ok(Via::Native),
            "agent" => Ok(Via::Agent),
            "stock" => Ok(Via::Stock),
            _ => Err(format!(
                "--via takes auto, native, agent or stock, got '{v}'"
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Via::Auto => "auto",
            Via::Native => "native",
            Via::Agent => "agent",
            Via::Stock => "stock",
        }
    }
}

/// The path a command takes by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Native,
    Agent,
    Stock,
}

impl Route {
    fn name(self) -> &'static str {
        match self {
            Route::Native => "native",
            Route::Agent => "agent",
            Route::Stock => "stock",
        }
    }
}

pub struct Entry {
    pub name: &'static str,
    pub summary: &'static str,
    pub args: &'static str,
    /// Where `--via auto` goes (native commands still hand over to stock when the native path
    /// declines, ADR-0004 §2).
    pub route: Route,
    /// The `--via` values the command accepts besides `auto`.
    pub via: &'static [Via],
    /// The saved benchmark run that justifies a non-stock default (ADR-0004 §1). `None` exactly
    /// when the route is stock.
    pub evidence: Option<&'static str>,
    /// Process exit statuses of the JSON mode this command can produce (cli-contract.md).
    pub exit: &'static [u8],
    pub examples: &'static [&'static str],
    /// The stock recipe `--via stock` runs, or what to run by hand when it cannot.
    pub stock: &'static str,
    /// The command changes the device.
    pub changes_device: bool,
}

const EXIT_CMD: &[u8] = &[0, 2, 10, 11, 12, 13, 14, 20, 30];

pub static TABLE: &[Entry] = &[
    Entry {
        name: "shell",
        summary: "run a command on the device (shell v2, split stdout/stderr, device exit code)",
        args: "[-e c] [-nTtx] [--exit-on-write-error] <command...>",
        route: Route::Native,
        via: &[Via::Native, Via::Stock],
        evidence: Some("bench/results/adb2-native-shell/20261220-193351"),
        exit: EXIT_CMD,
        examples: &["adb2 --json -s emulator-5554 shell getprop ro.build.id"],
        stock: "adb -s SERIAL shell <command...>",
        changes_device: true,
    },
    Entry {
        name: "exec-out",
        summary: "run a command, raw binary stdout (screencap, tar)",
        args: "<command...>",
        route: Route::Native,
        via: &[Via::Native, Via::Stock],
        evidence: Some("bench/results/adb2-native-execout/20261220-200428"),
        exit: EXIT_CMD,
        examples: &["adb2 exec-out screencap -p > shot.png"],
        stock: "adb -s SERIAL exec-out <command...>",
        changes_device: true,
    },
    Entry {
        name: "devices",
        summary: "list devices with state (and -l details)",
        args: "[-l]",
        route: Route::Native,
        via: &[Via::Native, Via::Stock],
        evidence: Some("bench/results/adb2/20261220-205936"),
        exit: EXIT_CMD,
        examples: &["adb2 --json devices -l"],
        stock: "adb devices [-l]",
        changes_device: false,
    },
    Entry {
        name: "serve",
        summary: "warm JSON-RPC 2.0 session on stdin/stdout; methods: ping devices getprop shell agent.getprop agent.exec agent.stat agent.read_file rpc.discover; per-request timeout_ms",
        args: "--stdio",
        route: Route::Agent,
        via: &[Via::Agent],
        evidence: Some("bench/results/perf-audit-pr24/20261220-2130"),
        exit: &[0, 2],
        examples: &["adb2 -s emulator-5554 --timeout 5000 serve --stdio"],
        stock: "none: one `adb` process per call; use it for one or two calls",
        changes_device: true,
    },
    Entry {
        name: "agent getprop",
        summary: "read properties through the on-device agent, one value per line (cold start is slower than stock: use serve for many)",
        args: "<name>...",
        route: Route::Agent,
        via: &[Via::Agent, Via::Stock],
        evidence: Some("bench/results/perf-audit-pr24/20261220-2130"),
        exit: &[0, 1, 2],
        examples: &["adb2 -s emulator-5554 agent getprop ro.build.id ro.product.model"],
        stock: "adb -s SERIAL shell 'getprop N1; getprop N2'",
        changes_device: false,
    },
    Entry {
        name: "help",
        summary: "this document (plain `adb2 help` is stock's text)",
        args: "--json",
        route: Route::Native,
        via: &[Via::Native],
        evidence: Some("bench/results/adb2-json-mode/20261220-224025"),
        exit: &[0, 2],
        examples: &["adb2 help --json"],
        stock: "none: stock has no machine-readable help; `adb help`",
        changes_device: false,
    },
    Entry {
        name: "*",
        summary: "every other adb command: stock adb runs it, output and status as stock's",
        args: "<stock adb arguments>",
        route: Route::Stock,
        via: &[Via::Stock],
        evidence: None,
        exit: EXIT_CMD,
        examples: &["adb2 --json -s emulator-5554 get-state"],
        stock: "adb <same arguments>",
        changes_device: true,
    },
];

fn entry(name: &str) -> &'static Entry {
    TABLE.iter().find(|e| e.name == name).unwrap_or_else(|| {
        TABLE
            .last()
            .expect("the table ends with the stock catch-all")
    })
}

/// The row for a command line (the word after the global options, and the arguments after it).
/// `help` has a row only for its `--json` form: plain `adb2 help` is stock's.
pub fn entry_for(word: Option<&str>, rest: &[String], json: bool) -> &'static Entry {
    match word {
        Some("agent") => entry("agent getprop"),
        Some("help") if rest == ["--json"] || (json && rest.is_empty()) => entry("help"),
        Some(w @ ("shell" | "exec-out" | "devices" | "serve")) => entry(w),
        _ => entry("*"),
    }
}

/// `adb2 help --json`, or `--json help`.
pub fn is_help_json(word: Option<&str>, rest: &[String], json: bool) -> bool {
    word == Some("help") && (rest == ["--json"] || (json && rest.is_empty()))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// `--via auto`, or the one path the command has: dispatch as always.
    Proceed,
    /// Run the stock recipe. `reason` is the `fallback_reason` of the JSON envelope when stock is
    /// not this command's default route.
    Stock { reason: Option<&'static str> },
    /// The command has no such path: a usage error (status 2), nothing runs.
    Reject(String),
}

pub fn decide(via: Via, e: &Entry, word: &str) -> Decision {
    match via {
        Via::Auto => Decision::Proceed,
        v if e.via.contains(&v) => match v {
            Via::Stock => Decision::Stock {
                reason: (e.route != Route::Stock).then_some("--via stock"),
            },
            _ => Decision::Proceed,
        },
        v => {
            let paths: Vec<&str> = std::iter::once("auto")
                .chain(e.via.iter().map(|p| p.name()))
                .collect();
            Decision::Reject(format!(
                "--via {}: '{}' has no {} path (route: {}; accepts --via {}); `adb2 help --json` lists every route and its stock recipe",
                v.name(),
                word,
                v.name(),
                e.route.name(),
                paths.join("|")
            ))
        }
    }
}

/// Version of the `commands` document layout (the `help` envelope's own `schema` is the JSON
/// contract's, 1).
pub const HELP_SCHEMA: u32 = 1;

const STATUS: &[(u8, &str)] = &[
    (0, "ok"),
    (2, "usage: nothing ran"),
    (10, "no_device / device_not_found"),
    (11, "multiple_devices: pick one with -s"),
    (12, "unauthorized: accept the RSA prompt on the device"),
    (13, "offline"),
    (14, "server / protocol / stock_adb / output_limit"),
    (20, "the command ran and exited non-zero (exit_code)"),
    (30, "timeout"),
];

/// The fields `help --json` and `rpc.discover` carry, built from [`TABLE`].
pub fn help_fields() -> Vec<(&'static str, Value)> {
    let commands: Vec<Value> = TABLE
        .iter()
        .map(|e| {
            let mut v = json!({
                "name": e.name,
                "summary": e.summary,
                "args": e.args,
                "route": e.route.name(),
                "via": std::iter::once("auto")
                    .chain(e.via.iter().map(|p| p.name()))
                    .collect::<Vec<_>>(),
                "exit": e.exit,
                "examples": e.examples,
                "stock": e.stock,
                "changes_device": e.changes_device,
            });
            if let Some(ev) = e.evidence {
                v["evidence"] = ev.into();
            }
            v
        })
        .collect();
    let codes: Vec<Value> = STATUS
        .iter()
        .map(|(c, m)| json!({"status": c, "meaning": m}))
        .collect();
    vec![
        ("help_schema", HELP_SCHEMA.into()),
        (
            "global_options",
            json!(
                "--json --via auto|native|agent|stock --timeout MS -s SERIAL -t ID -d -e -H HOST -P PORT -L SOCKET (before the command)"
            ),
        ),
        ("commands", Value::Array(commands)),
        ("exit_codes", Value::Array(codes)),
    ]
}

pub fn help_value() -> Value {
    Value::Object(
        help_fields()
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use adb2_core::ops::NAMES;

    #[test]
    fn the_native_rows_are_exactly_the_registered_ops() {
        let mut native: Vec<&str> = TABLE
            .iter()
            .filter(|e| e.route == Route::Native && e.name != "help")
            .map(|e| e.name)
            .collect();
        let mut ops: Vec<&str> = NAMES.to_vec();
        native.sort();
        ops.sort();
        assert_eq!(native, ops);
    }

    #[test]
    fn a_non_stock_default_needs_a_saved_run_on_disk_and_stock_needs_none() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for e in TABLE {
            match (e.route, e.evidence) {
                (Route::Stock, None) => {}
                (Route::Stock, Some(_)) => panic!("{}: a stock route needs no evidence", e.name),
                (_, None) => panic!(
                    "{}: a non-stock default needs evidence (ADR-0004 §1)",
                    e.name
                ),
                (_, Some(p)) => {
                    assert!(p.starts_with("bench/results/"), "{}: {p}", e.name);
                    assert!(root.join(p).is_dir(), "{}: {p} is not a saved run", e.name);
                }
            }
        }
    }

    #[test]
    fn rows_are_unique_end_in_the_catch_all_and_carry_a_recipe_and_an_example() {
        let mut names: Vec<_> = TABLE.iter().map(|e| e.name).collect();
        assert_eq!(names.last(), Some(&"*"));
        names.sort();
        names.dedup();
        assert_eq!(names.len(), TABLE.len());
        for e in TABLE {
            assert!(!e.stock.is_empty() && !e.examples.is_empty(), "{}", e.name);
            assert!(!e.via.contains(&Via::Auto), "{}: auto is implicit", e.name);
        }
    }

    #[test]
    fn help_is_within_budget() {
        let v = serde_json::to_string(&help_value()).unwrap();
        assert!(
            v.len() <= 7 * 1024,
            "{} bytes leaves no room for the envelope",
            v.len()
        );
    }

    #[test]
    fn decide_follows_the_rows() {
        let shell = entry_for(Some("shell"), &[], false);
        assert_eq!(decide(Via::Auto, shell, "shell"), Decision::Proceed);
        assert_eq!(decide(Via::Native, shell, "shell"), Decision::Proceed);
        assert_eq!(
            decide(Via::Stock, shell, "shell"),
            Decision::Stock {
                reason: Some("--via stock")
            }
        );
        assert!(
            matches!(decide(Via::Agent, shell, "shell"), Decision::Reject(m) if m.contains("no agent path"))
        );
        let other = entry_for(Some("install"), &[], false);
        assert_eq!(
            decide(Via::Stock, other, "install"),
            Decision::Stock { reason: None }
        );
        assert!(
            matches!(decide(Via::Native, other, "install"), Decision::Reject(m) if m.contains("'install'"))
        );
        let serve = entry_for(Some("serve"), &["--stdio".into()], false);
        assert!(matches!(
            decide(Via::Stock, serve, "serve"),
            Decision::Reject(_)
        ));
        // plain `help` is stock's; only the --json form has a row
        assert_eq!(entry_for(Some("help"), &[], false).name, "*");
        assert_eq!(
            entry_for(Some("help"), &["--json".into()], false).name,
            "help"
        );
        assert_eq!(entry_for(Some("help"), &[], true).name, "help");
    }
}
