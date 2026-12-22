//! What `ui tap` and `ui type` decide before anything is injected (#37 PR 1): which node is the
//! target, or why the command is refused. Sans-IO, on the nodes [`crate::uifind`] parsed, so both
//! read routes refuse the same things.

use crate::uifind::Node;

/// Why `ui tap` sends nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TapRefusal {
    NoMatch,
    /// More than one node: tapping "the first" would be a guess.
    Ambiguous(usize),
    Disabled,
    /// Empty or inverted bounds: there is no on-screen point that belongs to the node.
    NoArea,
}

/// The one node of `matches` to tap. `clickable` is not asked: a text query usually hits a label
/// inside a clickable row, and the row is what receives the tap.
pub fn tap_target(matches: &[Node]) -> Result<&Node, TapRefusal> {
    let [n] = matches else {
        return Err(match matches.len() {
            0 => TapRefusal::NoMatch,
            c => TapRefusal::Ambiguous(c),
        });
    };
    if !n.enabled {
        return Err(TapRefusal::Disabled);
    }
    if n.bounds.right <= n.bounds.left || n.bounds.bottom <= n.bounds.top {
        return Err(TapRefusal::NoArea);
    }
    Ok(n)
}

/// The node holding input focus, if the dump has one.
pub fn focused(nodes: &[Node]) -> Option<&Node> {
    nodes.iter().find(|n| n.focused)
}

/// Longest text `ui type` takes. 1000 characters arrived whole on an API 37 emulator in calls of
/// {CHUNK} at a load average of 34 (20 s); 500 stays well inside the default budget on a slow device.
pub const MAX_TEXT: usize = 500;
/// Characters per `input text` call. Every key event of one call carries the same time
/// (`KeyCharacterMap::getEvents` reads the clock once, frameworks/native
/// `libs/input/KeyCharacterMap.cpp:289`), and events older than 10 s are dropped
/// (`STALE_EVENT_TIMEOUT`, `services/inputflinger/dispatcher/InputDispatcher.cpp:137`,
/// android-17.0.0_r2) while `input`
/// still exits 0: one call with 500 characters typed only the first 194 on a loaded API 37 emulator
/// (`bench/results/ui-tap/20261222-113016-emulator-input-text/long_text.json`). 32 leaves 300 ms per character.
const CHUNK: usize = 32;

/// Why `ui type` sends nothing, before the device is contacted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextRefusal {
    Empty,
    /// Outside printable ASCII: `input text` throws on a character without a key
    /// (`KeyCharacterMap.getEvents` returns null).
    Unsupported,
    TooLong,
}

/// The device command that taps a point.
pub fn tap_script(x: i64, y: i64) -> String {
    format!("input tap {x} {y}")
}

/// The device command that types `text` as given: `input text` calls joined by `&&`, so the first
/// failure stops the rest. All 95 printable ASCII characters arrive as given (API 37 emulator,
/// `bench/probes/ui-tap/typeable.py`). The one rewrite, `%s` into a space
/// (`InputShellCommand.java` `sendText`, android-17.0.0_r2), is avoided by ending a call between
/// the `%` and the `s`.
pub fn type_script(text: &str) -> Result<String, TextRefusal> {
    if text.is_empty() {
        return Err(TextRefusal::Empty);
    }
    if !text.bytes().all(|b| (b' '..=b'~').contains(&b)) {
        return Err(TextRefusal::Unsupported);
    }
    if text.len() > MAX_TEXT {
        return Err(TextRefusal::TooLong);
    }
    let mut calls = Vec::new();
    let mut piece = String::new();
    for c in text.chars() {
        if piece.len() == CHUNK || (c == 's' && piece.ends_with('%')) {
            calls.push(std::mem::take(&mut piece));
        }
        piece.push(c);
    }
    calls.push(piece);
    let calls: Vec<String> = calls
        .iter()
        .map(|p| format!("input text {}", crate::helper::quote(p)))
        .collect();
    Ok(calls.join(" && "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uifind::{Field, Query, find};

    /// Nodes as `uiautomator dump` writes them (API 37 emulator, Private DNS dialog, attributes
    /// the parser ignores left out): a label, a disabled field, an inverted clipped node.
    const XML: &[u8] = br#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation="0"><node index="0" text="OK" resource-id="android:id/button1" class="android.widget.Button" package="p" content-desc="" clickable="false" enabled="true" focused="false" bounds="[120,1233][968,1379]" /><node index="1" text="Off" resource-id="x:id/host" class="android.widget.EditText" package="p" content-desc="" clickable="true" enabled="false" focused="false" bounds="[120,1233][968,1379]" /><node index="2" text="Gone" resource-id="" class="android.view.View" package="p" content-desc="" clickable="true" enabled="true" focused="false" bounds="[221,2372][612,2361]" /><node index="3" text="Flat" resource-id="" class="android.view.View" package="p" content-desc="" clickable="true" enabled="true" focused="true" bounds="[10,20][10,40]" /><node index="4" text="Dup" resource-id="" class="android.view.View" package="p" content-desc="" clickable="true" enabled="true" focused="false" bounds="[0,0][2,2]" /><node index="5" text="Dup" resource-id="" class="android.view.View" package="p" content-desc="" clickable="true" enabled="true" focused="false" bounds="[0,2][2,4]" /></hierarchy>"#;

    fn matches(text: &str) -> Vec<Node> {
        find(
            XML,
            &Query {
                field: Field::Text,
                value: text.into(),
                contains: false,
            },
        )
        .unwrap()
    }

    #[test]
    fn one_enabled_node_is_the_target_clickable_or_not() {
        let m = matches("OK");
        assert_eq!(tap_target(&m).map(|n| n.bounds.center()), Ok((544, 1306)));
    }

    #[test]
    fn each_refusal() {
        for (text, want) in [
            ("nope", TapRefusal::NoMatch),
            ("Dup", TapRefusal::Ambiguous(2)),
            ("Off", TapRefusal::Disabled),
            ("Gone", TapRefusal::NoArea),
            ("Flat", TapRefusal::NoArea),
        ] {
            assert_eq!(tap_target(&matches(text)), Err(want), "{text}");
        }
    }

    #[test]
    fn a_tap_is_one_input_call() {
        assert_eq!(tap_script(544, 1306), "input tap 544 1306");
    }

    #[test]
    fn text_is_quoted_for_the_device_shell() {
        assert_eq!(
            type_script("Hello World").unwrap(),
            "input text 'Hello World'"
        );
        assert_eq!(type_script("-x").unwrap(), "input text '-x'");
        assert_eq!(
            type_script("a'b;$(id)").unwrap(),
            r#"input text 'a'\''b;$(id)'"#
        );
    }

    // the four cases as typed on the emulator (typeable.py, "split")
    #[test]
    fn a_literal_percent_s_is_split_between_two_calls() {
        for (text, want) in [
            ("%s", "input text '%' && input text 's'"),
            ("a%sb", "input text 'a%' && input text 'sb'"),
            ("%%s", "input text '%%' && input text 's'"),
            (
                "%s%s",
                "input text '%' && input text 's%' && input text 's'",
            ),
            ("50%", "input text '50%'"),
            ("%%", "input text '%%'"),
        ] {
            assert_eq!(type_script(text).unwrap(), want, "{text}");
        }
    }

    #[test]
    fn long_text_is_cut_into_calls_of_32() {
        let want = format!("input text '{}' && input text 'bbb'", "a".repeat(32));
        assert_eq!(
            type_script(&format!("{}bbb", "a".repeat(32))).unwrap(),
            want
        );
    }

    #[test]
    fn text_outside_the_set_or_the_limit_is_refused() {
        assert_eq!(type_script(""), Err(TextRefusal::Empty));
        for bad in ["caf\u{e9}", "a\nb", "a\tb", "\u{7f}", "\0"] {
            assert_eq!(type_script(bad), Err(TextRefusal::Unsupported), "{bad:?}");
        }
        assert!(type_script(&"x".repeat(MAX_TEXT)).is_ok());
        assert_eq!(
            type_script(&"x".repeat(MAX_TEXT + 1)),
            Err(TextRefusal::TooLong)
        );
    }

    #[test]
    fn the_focused_node_is_found_or_absent() {
        let all = crate::uifind::nodes(XML).unwrap();
        assert_eq!(focused(&all).map(|n| n.text.as_str()), Some("Flat"));
        assert_eq!(focused(&all[..3]), None);
    }
}
