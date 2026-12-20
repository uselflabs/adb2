#!/usr/bin/env python3
"""Turn a `uiautomator dump` XML into the compact, agent-sized view proposed for `adb2 ui` / `observe`.

One line per node an agent can act on or read: `#<id> <role> "<label>" @x,y [flags]`.
Kept: nodes with text or content-desc, or that are clickable/scrollable/checkable/editable.
ids are stable within a dump: the index in document order of kept nodes.

usage: python3 -I compact_ui.py <dump.xml> [--diff <older.xml>]
"""
import re, sys
import xml.etree.ElementTree as ET

def _label(a):
    return a.get("text") or a.get("content-desc") or ""

def _flags(a):
    return [f for f, k in (("tap", "clickable"), ("scroll", "scrollable"), ("check", "checkable"),
                           ("on", "checked"), ("focus", "focused"), ("off", "enabled")) if
            (a.get(k) == "true") != (k == "enabled")]

def rows(path):
    """Actionable nodes absorb the labels of their unlabeled-actionable-free subtree (a list row becomes
    one line: 'Network & internet · Mobile, Wi-Fi, hotspot'); plain labels outside actionable nodes stay."""
    root = ET.parse(path).getroot()
    out = []

    def walk(n, absorbed):
        a = n.attrib
        flags = _flags(a)
        act = bool({"tap", "check"} & set(flags)) or "EditText" in a.get("class", "")
        if act and not absorbed:
            labels = [_label(c.attrib) for c in n.iter("node") if _label(c.attrib)]
            for c in n.iter("node"):  # a row's switch/checkbox state bubbles up to the row
                ca = c.attrib
                if c is not n and ca.get("checkable") == "true":
                    flags = flags + ["check", "on" if ca.get("checked") == "true" else "unchecked"]
            emit(a, " · ".join(dict.fromkeys(labels)), list(dict.fromkeys(flags)))
            for c in n:
                walk(c, True)
            return
        if not absorbed and (_label(a) or "scroll" in flags):
            emit(a, _label(a), flags)
        for c in n:
            walk(c, absorbed)

    def emit(a, label, flags):
        m = re.match(r"\[(\d+),(\d+)\]\[(\d+),(\d+)\]", a.get("bounds", ""))
        x, y = ((int(m[1]) + int(m[3])) // 2, (int(m[2]) + int(m[4])) // 2) if m else (0, 0)
        role = a.get("class", "").rsplit(".", 1)[-1]
        rid = a.get("resource-id", "").split("/")[-1]
        key = f'{role} "{label[:80]}"' + (f" id={rid}" if rid and not label else "")
        out.append((key, f"@{x},{y}", " ".join(f"[{f}]" for f in flags)))

    for n in root:
        walk(n, False)
    return out

def fmt(rs):
    return "\n".join(f"#{i} {k} {xy} {fl}".rstrip() for i, (k, xy, fl) in enumerate(rs))

if __name__ == "__main__":
    new = rows(sys.argv[1])
    if len(sys.argv) > 3 and sys.argv[2] == "--diff":
        old = rows(sys.argv[3])
        ok = {k for k, _, _ in old}
        nk = {k for k, _, _ in new}
        added = [f"+ #{i} {k} {xy} {fl}".rstrip() for i, (k, xy, fl) in enumerate(new) if k not in ok]
        gone = [f"- {k}" for k in [k for k, _, _ in old] if k not in nk]
        # A new screen (most lines changed) is cheaper to send whole than as a diff.
        if len(added) + len(gone) > len(new):
            print("screen changed\n" + fmt(new))
        else:
            print("\n".join(added + gone) or "no change")
    else:
        print(fmt(new))
