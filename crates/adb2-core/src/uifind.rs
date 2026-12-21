//! Finding nodes in a `uiautomator dump` document (#73, reused by #37's compact model). Sans-IO:
//! bytes in, nodes out, so both routes (the helper's dump and the stock recipe's) are matched by
//! the same code and an agent gets the same answer from either.
//!
//! The document is what `uiautomator dump` writes (`DumpCommand`, `AccessibilityNodeInfoDumper`,
//! android-17.0.0_r2): `<hierarchy rotation="0">` holding `<node .../>` elements, nested like the
//! view tree, each with `text`, `resource-id`, `class`, `package`, `content-desc`, boolean
//! attributes and `bounds="[l,t][r,b]"`. Attribute values are double-quoted XML text.

use std::borrow::Cow;

/// A node's rectangle, in screen pixels (`bounds="[l,t][r,b]"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Bounds {
    /// The tap point: the middle of the rectangle, rounded down.
    pub fn center(&self) -> (i32, i32) {
        (
            self.left + (self.right - self.left) / 2,
            self.top + (self.bottom - self.top) / 2,
        )
    }
}

/// One `<node>` of the dump.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Position among the `<node>` siblings at each level, from the document root down: `[0, 2, 1]`
    /// is the second child of the third child of the first top-level node. Stable for one dump.
    pub path: Vec<u32>,
    pub text: String,
    pub resource_id: String,
    pub content_desc: String,
    pub class: String,
    pub package: String,
    pub bounds: Bounds,
    pub clickable: bool,
    pub enabled: bool,
    pub focused: bool,
}

/// Which attribute a query compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Text,
    ResourceId,
    ContentDesc,
}

impl Field {
    pub fn name(self) -> &'static str {
        match self {
            Field::Text => "text",
            Field::ResourceId => "id",
            Field::ContentDesc => "desc",
        }
    }
}

/// `field` equals `value` (the default) or contains it (`contains`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub field: Field,
    pub value: String,
    pub contains: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// No `<hierarchy` element: not a UI dump.
    NotADump,
    /// A `<node>` the dumper could not have written (bad `bounds`, an unterminated tag).
    Malformed(String),
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::NotADump => write!(f, "not a uiautomator dump (no <hierarchy> element)"),
            ParseError::Malformed(m) => write!(f, "malformed uiautomator dump: {m}"),
        }
    }
}

impl Query {
    fn matches(&self, n: &Node) -> bool {
        let have = match self.field {
            Field::Text => &n.text,
            Field::ResourceId => &n.resource_id,
            Field::ContentDesc => &n.content_desc,
        };
        if self.contains {
            have.contains(&self.value)
        } else {
            *have == self.value
        }
    }
}

/// Every node of the dump that satisfies `q`, in document order.
pub fn find(xml: &[u8], q: &Query) -> Result<Vec<Node>, ParseError> {
    let mut all = nodes(xml)?;
    all.retain(|n| q.matches(n));
    Ok(all)
}

/// Every node of the dump, in document order.
///
/// A scanner, not an XML parser: the dumper writes a fixed shape (elements `hierarchy` and `node`,
/// double-quoted attributes, five named entities and numeric references), and a dependency for it
/// would be more code than this. Invalid UTF-8 (a text cut mid-character) is replaced, as `adb`
/// prints it.
pub fn nodes(xml: &[u8]) -> Result<Vec<Node>, ParseError> {
    let doc = String::from_utf8_lossy(xml);
    let s: &str = &doc;
    let mut out = Vec::new();
    let mut saw_hierarchy = false;
    // `path` is the ordinals of the open nodes; `next[d]` the ordinal the next node at depth d gets
    let mut path: Vec<u32> = Vec::new();
    let mut next: Vec<u32> = vec![0];
    let mut at = 0;
    while let Some(rel) = s[at..].find('<') {
        let lt = at + rel;
        let rest = &s[lt + 1..];
        if rest.starts_with("/node") {
            path.pop();
            next.pop();
            if next.is_empty() {
                next.push(0);
            }
            at = tag_end(s, lt)?.0 + 1;
            continue;
        }
        let name_len = rest
            .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .unwrap_or(rest.len());
        let name = &rest[..name_len];
        let (end, self_closing) = tag_end(s, lt)?;
        match name {
            "hierarchy" => saw_hierarchy = true,
            "node" => {
                let attrs = &s[lt + 1 + name_len..end - usize::from(self_closing)];
                let depth = path.len();
                let ordinal = next[depth];
                next[depth] += 1;
                let mut p = path.clone();
                p.push(ordinal);
                out.push(read_node(attrs, p)?);
                if !self_closing {
                    path.push(ordinal);
                    next.push(0);
                }
            }
            _ => {}
        }
        at = end + 1;
    }
    if !saw_hierarchy {
        return Err(ParseError::NotADump);
    }
    Ok(out)
}

/// The index of the `>` that ends the tag starting at `lt`, and whether it is `/>`. A `>` inside a
/// quoted value does not count.
fn tag_end(s: &str, lt: usize) -> Result<(usize, bool), ParseError> {
    let b = s.as_bytes();
    let mut quote = None;
    for (i, &c) in b.iter().enumerate().skip(lt + 1) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(c),
            (None, b'>') => return Ok((i, b[i - 1] == b'/')),
            (None, _) => {}
        }
    }
    Err(ParseError::Malformed("a tag is not terminated".into()))
}

fn read_node(attrs: &str, path: Vec<u32>) -> Result<Node, ParseError> {
    let mut n = Node {
        path,
        text: String::new(),
        resource_id: String::new(),
        content_desc: String::new(),
        class: String::new(),
        package: String::new(),
        bounds: Bounds {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        clickable: false,
        enabled: false,
        focused: false,
    };
    let mut bounds = None;
    let mut rest = attrs;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() || rest == "/" {
            break;
        }
        let Some(eq) = rest.find('=') else {
            return Err(ParseError::Malformed(format!(
                "attribute without a value: {rest}"
            )));
        };
        let name = rest[..eq].trim();
        let after = rest[eq + 1..].trim_start();
        let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            return Err(ParseError::Malformed(format!("unquoted value for {name}")));
        };
        let body = &after[1..];
        let Some(close) = body.find(quote) else {
            return Err(ParseError::Malformed(format!(
                "unterminated value for {name}"
            )));
        };
        let raw = &body[..close];
        rest = &body[close + 1..];
        match name {
            "text" => n.text = unescape(raw).into_owned(),
            "resource-id" => n.resource_id = unescape(raw).into_owned(),
            "content-desc" => n.content_desc = unescape(raw).into_owned(),
            "class" => n.class = unescape(raw).into_owned(),
            "package" => n.package = unescape(raw).into_owned(),
            "clickable" => n.clickable = raw == "true",
            "enabled" => n.enabled = raw == "true",
            "focused" => n.focused = raw == "true",
            "bounds" => bounds = Some(parse_bounds(raw)?),
            _ => {}
        }
    }
    n.bounds = bounds.ok_or_else(|| ParseError::Malformed("a node has no bounds".into()))?;
    Ok(n)
}

/// `[l,t][r,b]`, each a signed integer.
fn parse_bounds(v: &str) -> Result<Bounds, ParseError> {
    let bad = || ParseError::Malformed(format!("bounds=\"{v}\""));
    let inner = v
        .strip_prefix('[')
        .and_then(|x| x.strip_suffix(']'))
        .ok_or_else(bad)?;
    let (a, b) = inner.split_once("][").ok_or_else(bad)?;
    let pair = |p: &str| -> Result<(i32, i32), ParseError> {
        let (x, y) = p.split_once(',').ok_or_else(bad)?;
        Ok((x.parse().map_err(|_| bad())?, y.parse().map_err(|_| bad())?))
    };
    let (left, top) = pair(a)?;
    let (right, bottom) = pair(b)?;
    Ok(Bounds {
        left,
        top,
        right,
        bottom,
    })
}

/// The five predefined entities and numeric references; anything else stays as written.
fn unescape(v: &str) -> Cow<'_, str> {
    if !v.contains('&') {
        return Cow::Borrowed(v);
    }
    let mut out = String::with_capacity(v.len());
    let mut rest = v;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let decoded = rest.find(';').and_then(|semi| {
            let ent = &rest[1..semi];
            let c = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => ent.strip_prefix('#').and_then(|n| {
                    let code = match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16),
                        None => n.parse(),
                    };
                    code.ok().and_then(char::from_u32)
                }),
            };
            c.map(|c| (c, semi + 1))
        });
        match decoded {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: &[u8] = include_bytes!("../tests/fixtures/ui/find/settings.xml");

    fn q(field: Field, value: &str, contains: bool) -> Query {
        Query {
            field,
            value: value.into(),
            contains,
        }
    }

    // a dump of two windows, from the stock format (attribute order and spelling as written by
    // AccessibilityNodeInfoDumper); `&amp;`, `&lt;`, `&quot;` and `&#10;` are how it escapes
    const TWO: &[u8] = b"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation=\"1\"><node index=\"0\" text=\"\" resource-id=\"\" class=\"android.widget.FrameLayout\" package=\"p.one\" content-desc=\"\" checkable=\"false\" checked=\"false\" clickable=\"false\" enabled=\"true\" focusable=\"false\" focused=\"false\" scrollable=\"false\" long-clickable=\"false\" password=\"false\" selected=\"false\" bounds=\"[0,0][1080,2424]\" drawing-order=\"0\" hint=\"\"><node index=\"0\" text=\"A &amp; B &lt;c&gt; &quot;d&quot;&#10;e\" resource-id=\"p.one:id/t\" class=\"android.widget.TextView\" package=\"p.one\" content-desc=\"desc &gt; x\" checkable=\"false\" checked=\"false\" clickable=\"true\" enabled=\"false\" focusable=\"true\" focused=\"true\" scrollable=\"false\" long-clickable=\"false\" password=\"false\" selected=\"false\" bounds=\"[10,21][31,40]\" drawing-order=\"1\" hint=\"\" /><node index=\"1\" text=\"x\" resource-id=\"\" class=\"android.widget.Button\" package=\"p.one\" content-desc=\"\" checkable=\"false\" checked=\"false\" clickable=\"true\" enabled=\"true\" focusable=\"true\" focused=\"false\" scrollable=\"false\" long-clickable=\"false\" password=\"false\" selected=\"false\" bounds=\"[-5,0][5,3]\" drawing-order=\"2\" hint=\"\" /></node><node index=\"1\" text=\"x\" resource-id=\"\" class=\"android.widget.FrameLayout\" package=\"p.two\" content-desc=\"\" checkable=\"false\" checked=\"false\" clickable=\"false\" enabled=\"true\" focusable=\"false\" focused=\"false\" scrollable=\"false\" long-clickable=\"false\" password=\"false\" selected=\"false\" bounds=\"[0,0][10,10]\" drawing-order=\"0\" hint=\"\" /></hierarchy>";

    #[test]
    fn an_exact_match_reads_every_field_of_the_node() {
        let m = find(TWO, &q(Field::Text, "A & B <c> \"d\"\ne", false)).unwrap();
        assert_eq!(m.len(), 1);
        let n = &m[0];
        assert_eq!(n.path, [0, 0]);
        assert_eq!(n.resource_id, "p.one:id/t");
        assert_eq!(n.content_desc, "desc > x");
        assert_eq!(n.class, "android.widget.TextView");
        assert_eq!(n.package, "p.one");
        assert_eq!(
            n.bounds,
            Bounds {
                left: 10,
                top: 21,
                right: 31,
                bottom: 40
            }
        );
        // the middle, rounded down: (10+31)/2 = 20.5 -> 20, (21+40)/2 = 30.5 -> 30
        assert_eq!(n.bounds.center(), (20, 30));
        assert!(n.clickable && !n.enabled && n.focused);
    }

    #[test]
    fn matches_come_in_document_order_with_their_paths() {
        let m = find(TWO, &q(Field::Text, "x", false)).unwrap();
        let got: Vec<(&[u32], &str)> = m
            .iter()
            .map(|n| (&n.path[..], n.package.as_str()))
            .collect();
        assert_eq!(got, [(&[0u32, 1][..], "p.one"), (&[1u32][..], "p.two")]);
    }

    #[test]
    fn exact_is_not_a_substring_and_contains_is() {
        assert!(find(TWO, &q(Field::Text, "A &", false)).unwrap().is_empty());
        assert_eq!(find(TWO, &q(Field::Text, "A &", true)).unwrap().len(), 1);
        assert!(
            find(TWO, &q(Field::Text, "a & b", true))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn each_field_is_its_own_attribute() {
        assert_eq!(
            find(TWO, &q(Field::ResourceId, "p.one:id/t", false))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            find(TWO, &q(Field::ContentDesc, "desc > x", false))
                .unwrap()
                .len(),
            1
        );
        assert!(
            find(TWO, &q(Field::ContentDesc, "p.one:id/t", false))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn negative_bounds_parse() {
        let m = find(TWO, &q(Field::Text, "x", false)).unwrap();
        assert_eq!(m[0].bounds.left, -5);
        assert_eq!(m[0].bounds.center(), (0, 1));
    }

    #[test]
    fn a_real_settings_dump_matches_what_an_independent_parser_counts() {
        // counts and the path below come from Python's xml.etree on the same file
        assert_eq!(nodes(SETTINGS).unwrap().len(), 76);
        assert_eq!(
            find(SETTINGS, &q(Field::ResourceId, "android:id/title", false))
                .unwrap()
                .len(),
            10
        );
        assert_eq!(
            find(SETTINGS, &q(Field::Text, "vibration", true))
                .unwrap()
                .len(),
            1
        );
        let m = find(SETTINGS, &q(Field::Text, "Network & internet", false)).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].path, [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 1, 0]);
        assert_eq!(
            (
                m[0].bounds.left,
                m[0].bounds.top,
                m[0].bounds.right,
                m[0].bounds.bottom
            ),
            (221, 665, 566, 722)
        );
        assert_eq!(m[0].bounds.center(), (393, 693));
    }

    #[test]
    fn a_hierarchy_with_no_nodes_is_an_empty_answer_and_other_text_is_not_a_dump() {
        let empty =
            b"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation=\"0\" />";
        assert!(nodes(empty).unwrap().is_empty());
        assert_eq!(nodes(b"<html></html>"), Err(ParseError::NotADump));
        assert_eq!(nodes(b""), Err(ParseError::NotADump));
    }

    #[test]
    fn a_node_the_dumper_could_not_have_written_is_malformed() {
        let bad = b"<hierarchy><node index=\"0\" text=\"\" bounds=\"[0,0]\" /></hierarchy>";
        assert!(matches!(nodes(bad), Err(ParseError::Malformed(_))));
        let cut = b"<hierarchy><node index=\"0\" text=\"abc";
        assert!(matches!(nodes(cut), Err(ParseError::Malformed(_))));
    }

    #[test]
    fn a_greater_than_sign_inside_a_value_does_not_end_the_tag() {
        let xml = b"<hierarchy><node text=\"a>b\" class=\"c\" bounds=\"[1,2][3,4]\" /></hierarchy>";
        let m = nodes(xml).unwrap();
        assert_eq!(m[0].text, "a>b");
        assert_eq!(m[0].class, "c");
    }

    #[test]
    fn numeric_character_references_decode() {
        let xml =
            b"<hierarchy><node text=\"&#233;&#x1F600;&#9;\" bounds=\"[0,0][1,1]\" /></hierarchy>";
        assert_eq!(nodes(xml).unwrap()[0].text, "\u{e9}\u{1F600}\t");
    }
}
