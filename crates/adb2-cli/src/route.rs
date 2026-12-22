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
    /// The agent only when a resident daemon already answers (a connect, no process start);
    /// otherwise the stock recipe, silently (ADR-0004 §2, §4).
    Resident,
    Stock,
}

impl Route {
    fn name(self) -> &'static str {
        match self {
            Route::Native => "native",
            Route::Agent => "agent",
            Route::Resident => "resident",
            Route::Stock => "stock",
        }
    }
}

/// Saved runs, as paths from the repository root.
pub struct Evidence {
    pub emulator: &'static [&'static str],
    pub usb: &'static [&'static str],
}

const USB_A04: &str = "bench/results/adb2-usb-a04/20261220-234442";

pub struct Entry {
    pub name: &'static str,
    pub summary: &'static str,
    /// What the command does, for the index: at most 80 bytes. `summary` is the full row's.
    pub brief: &'static str,
    pub args: &'static str,
    /// Where `--via auto` goes (native commands still hand over to stock when the native path
    /// declines, ADR-0004 §2).
    pub route: Route,
    /// The `--via` values the command accepts besides `auto`.
    pub via: &'static [Via],
    /// The saved benchmark runs that justify a non-stock default (ADR-0004 §1): at least one on
    /// an emulator and one on a USB phone. `None` for a stock route and for a `meta` row.
    pub evidence: Option<Evidence>,
    /// Not a speed route (self-description): no evidence is owed.
    pub meta: bool,
    /// Only adb2 has this command. With a stock route its default is the written stock recipe,
    /// and the faster path is opt-in (`--via`).
    pub adb2_only: bool,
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
        brief: "run a command on the device; split stdout/stderr, device exit code",
        args: "[-e c] [-nTtx] [--exit-on-write-error] <command...>",
        route: Route::Native,
        via: &[Via::Native, Via::Stock],
        evidence: Some(Evidence {
            emulator: &["bench/results/adb2-native-execout/20261220-200428"],
            usb: &[USB_A04],
        }),
        meta: false,
        adb2_only: false,
        exit: EXIT_CMD,
        examples: &["adb2 --json -s emulator-5554 shell getprop ro.build.id"],
        stock: "adb -s SERIAL shell <command...>",
        changes_device: true,
    },
    Entry {
        name: "exec-out",
        summary: "run a command, raw binary stdout (screencap, tar)",
        brief: "run a command on the device, raw binary stdout",
        args: "<command...>",
        route: Route::Native,
        via: &[Via::Native, Via::Stock],
        evidence: Some(Evidence {
            emulator: &["bench/results/adb2-native-execout/20261220-200428"],
            usb: &[USB_A04],
        }),
        meta: false,
        adb2_only: false,
        exit: EXIT_CMD,
        examples: &["adb2 exec-out screencap -p > shot.png"],
        stock: "adb -s SERIAL exec-out <command...>",
        changes_device: true,
    },
    Entry {
        name: "devices",
        summary: "list devices with state (and -l details)",
        brief: "list devices and their state",
        args: "[-l]",
        route: Route::Native,
        via: &[Via::Native, Via::Stock],
        evidence: Some(Evidence {
            emulator: &["bench/results/adb2-native-execout/20261220-200428"],
            usb: &[USB_A04],
        }),
        meta: false,
        adb2_only: false,
        exit: EXIT_CMD,
        examples: &["adb2 --json devices -l"],
        stock: "adb devices [-l]",
        changes_device: false,
    },
    Entry {
        name: "serve",
        summary: "warm JSON-RPC 2.0 session on stdin/stdout; methods: ping devices getprop shell info settings.get settings.put wait.boot wait.log wait.gone wait.activity wait.cool ready agent.getprop agent.exec agent.stat agent.read_file ui.dump ui.find ui.release rpc.discover [command]; per-request timeout_ms",
        brief: "JSON-RPC session on stdin/stdout for many calls",
        args: "--stdio",
        route: Route::Agent,
        via: &[Via::Agent],
        evidence: Some(Evidence {
            emulator: &[
                "bench/results/perf-audit-pr24/AUDIT.md",
                "bench/results/perf-audit-pr24/20261220-2130/emu-probe",
            ],
            usb: &[
                "bench/results/perf-audit-pr24/20261220-2130/usb-probe",
                "bench/results/perf-audit-pr24/20261220-2130/usb-probe-warmall",
            ],
        }),
        meta: false,
        adb2_only: true,
        exit: &[0, 2],
        examples: &["adb2 -s emulator-5554 --timeout 5000 serve --stdio"],
        stock: "none: one `adb` process per call; use it for one or two calls",
        changes_device: true,
    },
    Entry {
        name: "agent getprop",
        summary: "read properties, one value per line. Default: a resident daemon when one answers (needs -s SERIAL and `agent up`: a connect, no process start), else the stock recipe, silently (JSON: via stock-adb with fallback_reason); a one-shot never starts a daemon. --via agent always uses the agent (no daemon: shell v2 now and a background start for the next call); for many reads use serve",
        brief: "read device properties by name",
        args: "<name>...",
        route: Route::Resident,
        via: &[Via::Agent, Via::Stock],
        evidence: Some(Evidence {
            emulator: &["bench/results/getprop-resident/emulator-20261221-131509"],
            usb: &["bench/results/getprop-resident/usb-a32-20261221-130602"],
        }),
        meta: false,
        adb2_only: true,
        exit: &[0, 2, 10, 11, 12, 13, 14, 30],
        examples: &["adb2 -s emulator-5554 agent getprop ro.build.id ro.product.model"],
        stock: "adb -s SERIAL shell 'getprop N1; getprop N2'",
        changes_device: false,
    },
    Entry {
        name: "agent up",
        summary: "make sure a resident adb2-agent daemon runs on the device (authenticated abstract socket, 10 min idle TTL); `agent getprop --via agent` then connects to it instead of starting a process. Needs -s SERIAL; adbd must not be root",
        brief: "start the resident device helper",
        args: "[--background]",
        route: Route::Agent,
        via: &[Via::Agent],
        evidence: None,
        meta: true,
        adb2_only: true,
        exit: &[0, 2, 10, 11, 12, 13, 14, 30],
        examples: &["adb2 -s emulator-5554 agent up"],
        stock: "none: stock adb has no resident helper",
        changes_device: true,
    },
    Entry {
        name: "agent down",
        summary: "stop the resident daemon (authenticated SHUTDOWN) and forget its host record; `stopped` says whether one was running",
        brief: "stop the resident device helper",
        args: "",
        route: Route::Agent,
        via: &[Via::Agent],
        evidence: None,
        meta: true,
        adb2_only: true,
        exit: &[0, 2, 10, 11, 12, 13, 14, 30],
        examples: &["adb2 -s emulator-5554 agent down"],
        stock: "none: stock adb has no resident helper",
        changes_device: true,
    },
    Entry {
        name: "agent status",
        summary: "is the recorded resident daemon reachable and the one that was verified? `running` and, when not, `reason` (the same text as a `fallback_reason`). Exit 0 either way",
        brief: "say whether the resident device helper is running",
        args: "",
        route: Route::Agent,
        via: &[Via::Agent],
        evidence: None,
        meta: true,
        adb2_only: true,
        exit: &[0, 2, 10, 11, 12, 13, 14, 30],
        examples: &["adb2 --json -s emulator-5554 agent status"],
        stock: "none: stock adb has no resident helper",
        changes_device: false,
    },
    Entry {
        name: "info",
        summary: "model, sdk, abi, screen, battery, foreground, ime, uptime, free /data in one call (stock: 13). Failed field = null. serve: info",
        brief: "model, sdk, screen, battery, foreground app and free space in one call",
        args: "",
        route: Route::Native,
        via: &[Via::Native, Via::Stock],
        evidence: Some(Evidence {
            emulator: &["bench/results/adb2-info-settings/emulator/20261221-140224"],
            usb: &["bench/results/adb2-info-settings/a32/20261221-140418"],
        }),
        meta: false,
        adb2_only: true,
        exit: EXIT_CMD,
        examples: &["adb2 --json -s emulator-5554 info"],
        stock: "adb -s SERIAL shell -n '<command>' per fact (13); --via stock",
        changes_device: false,
    },
    Entry {
        name: "settings get",
        summary: "read settings keys in one call; null = unset; a failed key is null and in errors (20). serve: settings.get",
        brief: "read settings keys",
        args: "<ns> <key>...",
        route: Route::Native,
        via: &[Via::Native, Via::Stock],
        evidence: Some(Evidence {
            emulator: &["bench/results/adb2-info-settings/emulator/20261221-140224"],
            usb: &["bench/results/adb2-info-settings/a32/20261221-140418"],
        }),
        meta: false,
        adb2_only: true,
        exit: EXIT_CMD,
        examples: &["adb2 --json -s emulator-5554 settings get global adb_enabled"],
        stock: "adb -s SERIAL shell -n 'settings get <ns> <key>' per key",
        changes_device: false,
    },
    Entry {
        name: "settings put",
        summary: "set key=value pairs, read each back; results[].ok needs a match (20 otherwise). serve: settings.put",
        brief: "write settings keys and check each one",
        args: "<ns> <key>=<value>...",
        route: Route::Native,
        via: &[Via::Native, Via::Stock],
        evidence: Some(Evidence {
            emulator: &["bench/results/adb2-info-settings/emulator/20261221-140224"],
            usb: &["bench/results/adb2-info-settings/a32/20261221-140418"],
        }),
        meta: false,
        adb2_only: true,
        exit: EXIT_CMD,
        examples: &["adb2 --json -s emulator-5554 settings put global key=value"],
        stock: "adb -s SERIAL shell -n 'settings put <ns> <k> <v>', then get, per pair",
        changes_device: true,
    },
    Entry {
        name: "screenshot",
        summary: "PNG of the screen, encoded on the device; stock if not covered",
        brief: "PNG of the screen, encoded on the device; stock if not covered",
        args: "[-o FILE]",
        route: Route::Native,
        via: &[Via::Native, Via::Stock],
        evidence: Some(Evidence {
            emulator: &["bench/results/screenshot-fast/20261221-220102-emu"],
            usb: &[
                "bench/results/screen-ui/20261221-211822-a04-nopowersave",
                "bench/results/screenshot-fast/20261222-002555-a04-r9",
            ],
        }),
        meta: false,
        adb2_only: true,
        exit: EXIT_CMD,
        examples: &["adb2 --json screenshot -o s.png"],
        stock: "adb exec-out screencap -p > s.png",
        changes_device: false,
    },
    Entry {
        name: "ui dump",
        summary: "UI tree XML, same bytes as `uiautomator dump`, via a resident helper (`ui release` frees its UiAutomation slot)",
        brief: "UI tree XML of the screen, as `uiautomator dump`",
        args: "[--idle MS] [--ttl SECS]",
        route: Route::Agent,
        via: &[Via::Agent, Via::Stock],
        evidence: Some(Evidence {
            emulator: &["bench/results/ui-find/20261222-055214-emulator"],
            usb: &["bench/results/ui-find/20261222-060508-a04"],
        }),
        meta: false,
        adb2_only: true,
        exit: &[0, 2, 10, 11, 12, 13, 14, 20, 30],
        examples: &["adb2 -s emulator-5554 ui dump"],
        stock: "adb shell 'uiautomator dump F; cat F' (check stderr)",
        changes_device: false,
    },
    Entry {
        name: "ui find",
        summary: "nodes of the UI tree by text, resource-id or content-desc, with their tap points (parsed on the host from the same dump as `ui dump`)",
        brief: "UI nodes by text, id or description, with their tap points",
        args: "(--text T | --id ID | --desc D) [--contains] [--idle MS] [--ttl SECS]",
        route: Route::Agent,
        via: &[Via::Agent, Via::Stock],
        evidence: Some(Evidence {
            emulator: &["bench/results/ui-find/20261222-055214-emulator"],
            usb: &["bench/results/ui-find/20261222-060508-a04"],
        }),
        meta: false,
        adb2_only: true,
        exit: &[0, 2, 10, 11, 12, 13, 14, 20, 30],
        examples: &["adb2 -s emulator-5554 ui find --text Settings"],
        stock: "adb shell 'uiautomator dump F; cat F' (check stderr), then parse the XML",
        changes_device: false,
    },
    Entry {
        name: "ui release",
        summary: "release this host's UI helper (frees its UiAutomation slot)",
        brief: "free the UI helper's UiAutomation slot",
        args: "",
        route: Route::Agent,
        via: &[Via::Agent],
        evidence: None,
        meta: true,
        adb2_only: true,
        exit: &[0, 2, 10, 11, 12, 13, 14, 20, 30],
        examples: &["adb2 -s emulator-5554 ui release"],
        stock: "none: stock has no resident helper",
        changes_device: true,
    },
    Entry {
        name: "wait",
        summary: "wait boot|log|gone|activity|cool: read-only, waited_ms. Timeouts 180/60/30/30/900 s [E]; cool: battery <= --max-temp, 35.0 C [E]. serve: wait.*",
        brief: "wait for boot, a log line, app exit, an activity or a cool battery",
        args: "boot | log <RE> [--tag T] | gone <pkg> | activity <A> | cool [--max-temp C]",
        route: Route::Stock,
        via: &[Via::Native, Via::Stock],
        evidence: None,
        meta: false,
        adb2_only: true,
        exit: EXIT_CMD,
        examples: &["adb2 --json -s emulator-5554 --timeout 120000 wait boot"],
        stock: "poll adb shell -n: getprop, logcat -d, pidof, dumpsys activity, cmd battery",
        changes_device: false,
    },
    Entry {
        name: "ready",
        summary: "booted+pm up, /data free >= --min-free-mb, keyguard reported (--unlocked). Only space short: 20. 180 s [E]",
        brief: "check boot, package manager, free space and keyguard",
        args: "[--boot] [--min-free-mb N] [--unlocked]",
        route: Route::Stock,
        via: &[Via::Native, Via::Stock],
        evidence: None,
        meta: false,
        adb2_only: true,
        exit: EXIT_CMD,
        examples: &["adb2 --json -s emulator-5554 ready --min-free-mb 2000"],
        stock: "poll adb shell -n: getprop, pm, df, dumpsys window",
        changes_device: false,
    },
    Entry {
        name: "help",
        summary: "the index of commands, or with a command its full rows (plain `adb2 help` is stock's text)",
        brief: "this list; `help <command> --json` gives a command in full",
        args: "[<command>...] --json",
        route: Route::Native,
        via: &[Via::Native],
        evidence: None,
        meta: true,
        adb2_only: true,
        exit: &[0, 2],
        examples: &["adb2 help --json", "adb2 help ui find --json"],
        stock: "none: stock has no machine-readable help; `adb help`",
        changes_device: false,
    },
    Entry {
        name: "*",
        summary: "every other adb command: stock adb runs it, output and status as stock's",
        brief: "any other adb command, run by stock adb",
        args: "<stock adb arguments>",
        route: Route::Stock,
        via: &[Via::Stock],
        evidence: None,
        meta: false,
        adb2_only: false,
        exit: EXIT_CMD,
        examples: &["adb2 --json -s emulator-5554 get-state"],
        stock: "adb <same arguments>",
        changes_device: true,
    },
];

pub fn entry(name: &str) -> &'static Entry {
    TABLE.iter().find(|e| e.name == name).unwrap_or_else(|| {
        TABLE
            .last()
            .expect("the table ends with the stock catch-all")
    })
}

/// The row for a command line (the word after the global options, and the arguments after it).
/// `help` has a row only for its `--json` form: plain `adb2 help` is stock's.
/// `wait` and `ready` have no arm: under the name `adb` they are stock commands like any other (`*`
/// row), and under `adb2` `helpers::try_run` handles them before this is asked.
pub fn entry_for(word: Option<&str>, rest: &[String], json: bool) -> &'static Entry {
    match word {
        Some("agent") => match rest.first().map(String::as_str) {
            Some("up") => entry("agent up"),
            Some("down") => entry("agent down"),
            Some("status") => entry("agent status"),
            _ => entry("agent getprop"),
        },
        Some("help") if help_request(word, rest, json, true).is_some() => entry("help"),
        Some(w @ ("shell" | "exec-out" | "devices" | "serve" | "info" | "screenshot")) => entry(w),
        Some("ui") => match rest.first().map(String::as_str) {
            Some("dump") => entry("ui dump"),
            Some("find") => entry("ui find"),
            Some("release") => entry("ui release"),
            _ => entry("*"),
        },
        Some("settings") => match rest.first().map(String::as_str) {
            Some("get") => entry("settings get"),
            Some("put") => entry("settings put"),
            _ => entry("*"),
        },
        _ => entry("*"),
    }
}

/// The command words of a `help` that adb2 answers (none: the index); `None`: it is stock's.
/// Stock ignores every argument after `help` (`client/commandline.cpp:2188-2190`,
/// android-17.0.0_r2), so a JSON request can be ours without losing a stock meaning: `--json` as a
/// global option, or first or last after `help`. Under the name `adb` (`as_adb`) only `help --json`
/// and `--json help` are ours, so that no other spelling changes for a tool that expects stock.
pub fn help_request(
    word: Option<&str>,
    rest: &[String],
    json: bool,
    as_adb: bool,
) -> Option<Vec<String>> {
    let flag = |a: Option<&String>| a.is_some_and(|a| a == "--json");
    let ours = word == Some("help")
        && (rest == ["--json"]
            || (json && rest.is_empty())
            || (!as_adb && (json || flag(rest.first()) || flag(rest.last()))));
    ours.then(|| {
        rest.iter()
            .filter(|a| *a != "--json")
            .flat_map(|a| a.split_whitespace())
            .map(String::from)
            .collect()
    })
}

/// The rows `help <topic>` shows: the row of that name and the rows of the group it names
/// (`ui`, `agent`, `settings`). Otherwise the row of the first word (`wait boot`), and otherwise
/// the row dispatch would use, so an unknown `ui x` is the stock catch-all.
fn rows_for(topic: &[String]) -> Vec<&'static Entry> {
    let name = topic.join(" ");
    let group: Vec<&Entry> = TABLE
        .iter()
        .filter(|e| {
            e.name
                .strip_prefix(&name)
                .is_some_and(|more| more.is_empty() || more.starts_with(' '))
        })
        .collect();
    if !group.is_empty() {
        return group;
    }
    let (first, rest) = topic.split_first().expect("the index has no rows to pick");
    vec![
        TABLE
            .iter()
            .find(|e| e.name == first)
            .unwrap_or_else(|| entry_for(Some(first), rest, false)),
    ]
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// `--via auto`, or the one path the command has: dispatch as always.
    Proceed,
    /// `--via auto` on a [`Route::Resident`] row: try a resident daemon first (connect only,
    /// nothing is started); when none answers, run the stock recipe.
    Resident,
    /// Run the stock recipe. `reason` is the `fallback_reason` of the JSON envelope when stock is
    /// not this command's default route.
    Stock { reason: Option<&'static str> },
    /// The command has no such path: a usage error (status 2), nothing runs.
    Reject(String),
}

pub fn decide(via: Via, e: &Entry, word: &str) -> Decision {
    match via {
        // an adb2-only command whose default route is stock: the recipe runs unless the faster
        // path is asked for (ADR-0004 §1, §4)
        Via::Auto if e.route == Route::Resident => Decision::Resident,
        Via::Auto if e.adb2_only && e.route == Route::Stock => Decision::Stock {
            reason: Some("default for a one-shot is the stock recipe; --via agent uses the agent"),
        },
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
            // the row's own name (`settings get`); the catch-all is asked by the command's word
            let topic = if e.name == "*" { word } else { e.name };
            let topic: String = topic.split_whitespace().map(|w| format!("{w} ")).collect();
            Decision::Reject(format!(
                "--via {}: '{}' has no {} path (route: {}; accepts --via {}); `adb2 help {topic}--json` gives its routes and stock recipe",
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
pub const HELP_SCHEMA: u32 = 2;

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

/// How the index says where the rest of a row is. It names `adb2`: under the name `adb` the
/// per-command spellings are stock's.
const DETAIL_HINT: &str = "`adb2 help <name> --json`, not `adb` (serve: rpc.discover {\"command\":\"<name>\"}) adds args, route, exit, examples, stock recipe, evidence";

fn via_names(e: &Entry) -> Vec<&'static str> {
    std::iter::once("auto")
        .chain(e.via.iter().map(|p| p.name()))
        .collect()
}

/// An index row is built up from nothing, so a field added to [`Entry`] shows in the detail only.
/// No `changes_device` key means false.
fn index_row(e: &Entry) -> Value {
    let mut v = json!({"name": e.name, "summary": e.brief, "via": via_names(e)});
    if e.changes_device {
        v["changes_device"] = true.into();
    }
    v
}

fn full_row(e: &Entry) -> Value {
    let mut v = json!({
        "name": e.name,
        "summary": e.summary,
        "args": e.args,
        "route": e.route.name(),
        "via": via_names(e),
        "exit": e.exit,
        "examples": e.examples,
        "stock": e.stock,
        "changes_device": e.changes_device,
    });
    if e.meta {
        v["meta"] = true.into();
    }
    if let Some(ev) = &e.evidence {
        v["evidence"] = json!({"emulator": ev.emulator, "usb": ev.usb});
    }
    v
}

/// The fields `help --json` and `rpc.discover` carry, built from [`TABLE`]: the index for an empty
/// `topic`, else the full rows of [`rows_for`]. The detail leaves out what the index already says
/// once for every command (global options, exit code meanings).
pub fn help_fields(topic: &[String]) -> Vec<(&'static str, Value)> {
    let mut fields = vec![
        ("adb2_version", crate::selfversion::VERSION.into()),
        ("help_schema", HELP_SCHEMA.into()),
    ];
    if !topic.is_empty() {
        let rows = rows_for(topic).into_iter().map(full_row).collect();
        fields.push(("commands", Value::Array(rows)));
        return fields;
    }
    let codes: Vec<Value> = STATUS
        .iter()
        .map(|(c, m)| json!({"status": c, "meaning": m}))
        .collect();
    fields.extend([
        (
            "global_options",
            json!(
                "--json --via auto|native|agent|stock --timeout MS --idle-timeout SECONDS -s SERIAL -t ID -d -e -H HOST -P PORT -L SOCKET (before the command)"
            ),
        ),
        (
            "commands",
            Value::Array(TABLE.iter().map(index_row).collect()),
        ),
        ("exit_codes", Value::Array(codes)),
        ("detail", DETAIL_HINT.into()),
    ]);
    fields
}

pub fn help_value(topic: &[String]) -> Value {
    Value::Object(
        help_fields(topic)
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
            // the multi-call helpers are recipes over shell v2, not `Op`s
            .filter(|e| e.route == Route::Native && !e.meta && !e.adb2_only)
            .map(|e| e.name)
            .collect();
        let mut ops: Vec<&str> = NAMES.to_vec();
        native.sort();
        ops.sort();
        assert_eq!(native, ops);
    }

    #[test]
    fn a_non_stock_default_needs_valid_emulator_and_usb_runs_on_disk() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        // the benchmark file that exercises each native op, whose `.via` must say `native`
        let bench = |op: &str| match op {
            "shell" => Some("d_shell_true"),
            "exec-out" => Some("d_exec_out_true"),
            "devices" => Some("h_devices"),
            _ => None,
        };
        for e in TABLE {
            match (&e.evidence, e.route, e.meta) {
                (None, Route::Stock, _) | (None, _, true) => {}
                (Some(_), Route::Stock, _) | (Some(_), _, true) => {
                    panic!("{}: a stock or meta row owes no evidence", e.name)
                }
                (None, _, false) => panic!(
                    "{}: a non-stock default needs evidence (ADR-0004 §1)",
                    e.name
                ),
                (Some(ev), _, false) => {
                    assert!(!ev.emulator.is_empty(), "{}: no emulator run", e.name);
                    assert!(!ev.usb.is_empty(), "{}: no USB run", e.name);
                    for p in ev.emulator.iter().chain(ev.usb) {
                        assert!(p.starts_with("bench/results/"), "{}: {p}", e.name);
                        let d = root.join(p);
                        assert!(d.exists(), "{}: {p} is not a saved run", e.name);
                        assert!(
                            !d.join("INVALID.md").exists(),
                            "{}: {p} is marked INVALID",
                            e.name
                        );
                        if let Ok(t) = std::fs::read_to_string(d.join("SUMMARY.md")) {
                            assert!(
                                !t.contains("INVALID"),
                                "{}: {p}/SUMMARY.md says INVALID",
                                e.name
                            );
                        }
                    }
                    // a native row must be backed by runs in which that op really was native
                    if let (Route::Native, Some(f)) = (e.route, bench(e.name)) {
                        for p in ev.emulator.iter().chain(ev.usb) {
                            let d = root.join(p);
                            let via = [
                                d.join(format!("{f}.via")),
                                d.join("adb2").join(format!("{f}.via")),
                            ]
                            .iter()
                            .find_map(|v| std::fs::read_to_string(v).ok());
                            assert_eq!(
                                via.as_deref().map(str::trim),
                                Some("native"),
                                "{}: {p} does not show {f} served natively",
                                e.name
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn agent_getprop_goes_to_a_resident_daemon_when_one_answers_else_stock() {
        let e = entry_for(Some("agent"), &[], false);
        assert_eq!(e.route, Route::Resident);
        assert_eq!(decide(Via::Auto, e, "agent"), Decision::Resident);
        assert_eq!(decide(Via::Agent, e, "agent"), Decision::Proceed);
        assert_eq!(
            decide(Via::Stock, e, "agent"),
            Decision::Stock {
                reason: Some("--via stock")
            }
        );
        // serve is a session: it keeps its agent route
        let s = entry_for(Some("serve"), &[], false);
        assert_eq!(
            (s.route, decide(Via::Auto, s, "serve")),
            (Route::Agent, Decision::Proceed)
        );
    }

    #[test]
    fn the_helpers_have_rows_and_help_lists_them() {
        assert_eq!(entry_for(Some("info"), &[], false).name, "info");
        for (sub, row) in [("get", "settings get"), ("put", "settings put")] {
            let e = entry_for(Some("settings"), &[sub.to_string()], false);
            assert_eq!((e.name, e.route, e.adb2_only), (row, Route::Native, true));
        }
        assert_eq!(entry_for(Some("settings"), &[], false).name, "*");
        // `--via agent` has no path for them; `--via stock` is the recipe
        let e = entry_for(Some("info"), &[], false);
        assert!(matches!(decide(Via::Agent, e, "info"), Decision::Reject(_)));
        assert_eq!(decide(Via::Auto, e, "info"), Decision::Proceed);
        let help = serde_json::to_string(&help_value(&[])).unwrap();
        for name in ["\"info\"", "\"settings get\"", "\"settings put\""] {
            assert!(help.contains(&format!("\"name\":{name}")), "{name} missing");
        }
        // serve names the methods
        let serve = TABLE.iter().find(|e| e.name == "serve").unwrap();
        for m in ["info", "settings.get", "settings.put"] {
            assert!(serve.summary.contains(m), "{m}");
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
    fn the_wait_row_stays_stock_until_a_benchmark_flips_it() {
        let e = TABLE.iter().find(|e| e.name == "wait").expect("a wait row");
        assert_eq!(
            (e.route, e.adb2_only, e.changes_device),
            (Route::Stock, true, false)
        );
        assert!(
            e.evidence.is_none() && e.via.contains(&Via::Native) && e.via.contains(&Via::Stock)
        );
        assert!(!e.via.contains(&Via::Agent));
        // the dispatch of `wait` reads this row by name (helpers/wait.rs `default_route`)
        assert_eq!(TABLE.iter().filter(|e| e.name == "wait").count(), 1);
    }

    #[test]
    fn the_ready_row_stays_stock_and_serve_names_every_wait_method() {
        let e = TABLE
            .iter()
            .find(|e| e.name == "ready")
            .expect("a ready row");
        assert_eq!(
            (e.route, e.adb2_only, e.changes_device),
            (Route::Stock, true, false)
        );
        assert!(e.evidence.is_none() && !e.via.contains(&Via::Agent));
        // helpers/wait.rs reads this row by name for `ready`
        assert_eq!(TABLE.iter().filter(|e| e.name == "ready").count(), 1);
        let serve = TABLE.iter().find(|e| e.name == "serve").unwrap();
        for m in [
            "wait.boot",
            "wait.log",
            "wait.gone",
            "wait.activity",
            "wait.cool",
            "ready",
        ] {
            assert!(serve.summary.contains(m), "{m}");
        }
    }

    /// The detail carries every field and value of a row. The destructuring is exhaustive, so a
    /// new field of [`Entry`] does not compile until it is placed here.
    #[test]
    fn the_detail_of_every_row_carries_all_its_fields() {
        for e in TABLE {
            let Entry {
                name,
                summary,
                brief: _,
                args,
                route,
                via,
                evidence,
                meta,
                adb2_only: _,
                exit,
                examples,
                stock,
                changes_device,
            } = e;
            let mut paths = vec!["auto"];
            paths.extend(via.iter().map(|v| v.name()));
            let mut want = json!({
                "name": name,
                "summary": summary,
                "args": args,
                "route": route.name(),
                "via": paths,
                "exit": exit,
                "examples": examples,
                "stock": stock,
                "changes_device": changes_device,
            });
            if *meta {
                want["meta"] = true.into();
            }
            if let Some(ev) = evidence {
                want["evidence"] = json!({"emulator": ev.emulator, "usb": ev.usb});
            }
            let topic: Vec<String> = name.split(' ').map(String::from).collect();
            let got = help_value(&topic);
            let row = got["commands"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["name"] == *name);
            assert_eq!(row, Some(&want), "{name}");
        }
    }

    /// Every row's `brief` is in the index, which is read once per session (~bytes/4 tokens).
    #[test]
    fn a_brief_is_at_most_80_bytes() {
        for e in TABLE {
            assert!(
                (1..=80).contains(&e.brief.len()),
                "{}: {} bytes",
                e.name,
                e.brief.len()
            );
        }
    }

    #[test]
    fn a_via_rejection_points_at_the_row_that_has_the_recipe() {
        for (word, rest, help) in [
            ("shell", &[][..], "`adb2 help shell --json`"),
            (
                "settings",
                &["get".to_string()],
                "`adb2 help settings get --json`",
            ),
            ("install", &[], "`adb2 help install --json`"),
            ("", &[], "`adb2 help --json`"),
        ] {
            let e = entry_for(Some(word), rest, false);
            let Decision::Reject(m) = decide(Via::Agent, e, word) else {
                panic!("{word}: not rejected")
            };
            assert!(m.contains(help), "{m}");
        }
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
