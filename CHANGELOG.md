# Changelog

## Unreleased

- `--json devices` now always asks the server for `host:devices-l` (with or without `-l`): `info` carries `product`, `model`, `device`, `transport_id` and `usb`, and `raw` / `raw_b64` is always the long form. Callers that compared `raw` with plain `adb devices` output must compare with `adb devices -l` (#99). Plain `devices` and `devices -l` are unchanged.
- The long-form parser splits on the state word and the `product:` / `model:` / `device:` / `transport_id:` keys, so serials and values with spaces and a bare macOS devpath parse correctly.
