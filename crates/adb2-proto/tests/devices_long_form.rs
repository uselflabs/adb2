use adb2_proto::smart::parse_devices;
// Build a line exactly as append_transport does: "%-22s %s" + tail (transport.cpp:1489-1500).
fn l(serial: &str, state: &str, tail: &str) -> String {
    format!("{serial:<22} {state}{tail}")
}
fn one(s: &str) -> adb2_proto::smart::DeviceEntry {
    let mut v = parse_devices(s);
    assert_eq!(v.len(), 1, "{s:?} -> {v:?}");
    v.remove(0)
}
const URL: &str = "http://developer.android.com/tools/device.html"; // diagnose_usb.cpp:33

#[test]
fn r01_serial_with_state_word_inside() {
    let e = one(&l("my device 1", "device", " usb:1-1 transport_id:3"));
    assert_eq!(
        (e.serial.as_str(), e.state.as_str(), e.devpath.as_deref()),
        ("my device 1", "device", Some("usb:1-1"))
    );
}
#[test]
fn r02_serial_starting_with_state_word() {
    let e = one(&l("offline box", "device", " usb:1-1 transport_id:3"));
    assert_eq!(
        (e.serial.as_str(), e.state.as_str()),
        ("offline box", "device")
    );
}
#[test]
fn r03_serial_ending_with_state_word() {
    let e = one(&l("box offline", "unauthorized", " usb:1-1 transport_id:3"));
    assert_eq!(
        (e.serial.as_str(), e.state.as_str()),
        ("box offline", "unauthorized")
    );
}
#[test]
fn r04_serial_is_state_word() {
    let e = one(&l("device", "offline", " transport_id:9"));
    assert_eq!(
        (e.serial.as_str(), e.state.as_str(), e.transport_id),
        ("device", "offline", Some(9))
    );
}
#[test]
fn r05_multiple_spaces_in_serial() {
    let e = one(&l("A  B   C", "device", " usb:1-1 transport_id:3"));
    assert_eq!(
        (e.serial.as_str(), e.state.as_str()),
        ("A  B   C", "device")
    );
}
#[test]
fn r06_long_serial_no_padding() {
    let s = "0123456789abcdefghijklmnopqrstuv"; // 32 > 22
    let e = one(&l(
        s,
        "device",
        " usb:1-1 product:p model:M device:d transport_id:3",
    ));
    assert_eq!(
        (e.serial.as_str(), e.state.as_str(), e.transport_id),
        (s, "device", Some(3))
    );
}
#[test]
fn r07_long_serial_with_spaces() {
    let s = "My Vendor Serial Number 0001";
    let e = one(&l(s, "device", " usb:1-1 transport_id:3"));
    assert_eq!((e.serial.as_str(), e.state.as_str()), (s, "device"));
}
#[test]
fn r08_noperm_plain() {
    let st = format!("no permissions; see [{URL}]");
    let e = one(&l("0123456789ABCDEF", &st, " usb:1-1 transport_id:5"));
    assert_eq!(
        (
            e.serial.as_str(),
            e.state.as_str(),
            e.devpath.as_deref(),
            e.transport_id
        ),
        ("0123456789ABCDEF", st.as_str(), Some("usb:1-1"), Some(5))
    );
}
#[test]
fn r09_noperm_missing_udev() {
    let st =
        format!("no permissions (missing udev rules? user is in the plugdev group); see [{URL}]"); // diagnose_usb.cpp:70
    let e = one(&l("(no serial number)", &st, " usb:1-1 transport_id:5"));
    assert_eq!(
        (e.serial.as_str(), e.state.as_str(), e.transport_id),
        ("(no serial number)", st.as_str(), Some(5))
    );
}
#[test]
fn r10_noperm_older_text() {
    let st =
        format!("no permissions (user in plugdev group; are your udev rules wrong?); see [{URL}]");
    let e = one(&l("ABC", &st, " usb:1-1 transport_id:5"));
    assert_eq!((e.serial.as_str(), e.state.as_str()), ("ABC", st.as_str()));
}
#[test]
fn r11_noperm_serial_with_spaces() {
    let st = format!("no permissions; see [{URL}]");
    let e = one(&l("ABC 123", &st, " usb:1-1 transport_id:5"));
    assert_eq!(
        (e.serial.as_str(), e.state.as_str()),
        ("ABC 123", st.as_str())
    );
}
#[test]
fn r12_host_state() {
    let e = one(&l("host-19", "host", " transport_id:2"));
    assert_eq!(
        (e.serial.as_str(), e.state.as_str(), e.transport_id),
        ("host-19", "host", Some(2))
    );
}
#[test]
fn r13_unknown_state_keeps_tail_out_of_state() {
    // not in adb.cpp:144-173; e.g. a newer server. Old parser (origin/main) put usb into devpath.
    let e = one(&l(
        "ABC",
        "fastbootd",
        " usb:1-1 product:p model:M device:d transport_id:3",
    ));
    assert_eq!((e.serial.as_str(), e.state.as_str()), ("ABC", "fastbootd"));
    assert_eq!(
        (
            e.devpath.as_deref(),
            e.product.as_deref(),
            e.model.as_deref(),
            e.device.as_deref()
        ),
        (Some("usb:1-1"), Some("p"), Some("M"), Some("d"))
    );
}
#[test]
fn r14_empty_lines_and_crlf() {
    let t = format!(
        "\n{}\r\n\r\n{}\n",
        l("A", "device", " transport_id:1"),
        l("B", "offline", " transport_id:2")
    );
    let v = parse_devices(&t);
    assert_eq!(v.len(), 2, "{v:?}");
    assert_eq!(
        (v[0].state.as_str(), v[0].transport_id, v[1].state.as_str()),
        ("device", Some(1), "offline")
    );
}
#[test]
fn r15_bare_state_no_tail_crlf() {
    let e = one(&format!("{}\r", l("A", "device", "")));
    assert_eq!((e.serial.as_str(), e.state.as_str()), ("A", "device"));
}
#[test]
fn r16_product_contains_model_key() {
    // product sanitized only for '\n' (transport.cpp:1402-1407, 1493)
    let e = one(&l(
        "emulator-5554",
        "device",
        " product:a model:b model:M device:d transport_id:1",
    ));
    assert_eq!(
        (e.product.as_deref(), e.model.as_deref()),
        (Some("a model:b"), Some("M"))
    );
}
#[test]
fn r17_device_contains_transport_id_key() {
    // transport.cpp:1497-1498: "anyone parsing ... can always find it by scanning backwards"
    let e = one(&l(
        "emulator-5554",
        "device",
        " product:p model:M device:x transport_id:9 transport_id:1",
    ));
    assert_eq!(
        (e.device.as_deref(), e.transport_id),
        (Some("x transport_id:9"), Some(1))
    );
}
#[test]
fn r18_values_with_spaces_and_missing_keys() {
    let e = one(&l(
        "emulator-5554",
        "device",
        " product:my prod device:my dev x transport_id:4",
    ));
    assert_eq!(
        (
            e.product.as_deref(),
            e.model.as_deref(),
            e.device.as_deref(),
            e.transport_id
        ),
        (Some("my prod"), None, Some("my dev x"), Some(4))
    );
}
#[test]
fn r19_product_contains_state_word() {
    let e = one(&l(
        "emulator-5554",
        "device",
        " product:my offline thing model:M device:d transport_id:4",
    ));
    assert_eq!(
        (e.state.as_str(), e.product.as_deref()),
        ("device", Some("my offline thing"))
    );
}
#[test]
fn r20_macos_devpath_is_serial_with_spaces() {
    let e = one(&l(
        "AB CD",
        "device",
        " AB CD product:p model:M device:d transport_id:2",
    ));
    assert_eq!(
        (
            e.serial.as_str(),
            e.devpath.as_deref(),
            e.product.as_deref()
        ),
        ("AB CD", Some("AB CD"), Some("p"))
    );
}
#[test]
fn r21_devpath_macos_usb_location() {
    let e = one(&l(
        "XYZ",
        "device",
        " usb:336592896X product:p model:M device:d transport_id:2",
    ));
    assert_eq!(e.devpath.as_deref(), Some("usb:336592896X"));
}
#[test]
fn r22_noserial_offline_short_and_long() {
    let e = one(&l("(no serial number)", "offline", " transport_id:4"));
    assert_eq!(
        (e.serial.as_str(), e.state.as_str()),
        ("(no serial number)", "offline")
    );
}
