# Local USB patches

This is `adb_client` 4.0.1 from crates.io, published from
[upstream commit b7bd3a3](https://github.com/cocool97/adb_client/tree/b7bd3a3addfcc58b8b20f5d7b5f916b1f027f4ea/adb_client).

Compared to the earlier 3.2.3 vendored copy, these patches were dropped because
upstream `4.0.x` now includes equivalent behavior:

- Single bulk USB write in `USBTransport::write_bulk_data` (keeping the
  trailing zero-length packet).
- Skipping stale `OKAY`, `WRTE`, and `CLSE` stream packets during the
  handshake.
- Closing a failed push's specific ADB stream (`ADBSession::drop` now sends
  `CLSE` for the stream and unregisters it from `MessageDispatcher`).
- Default 15-second `USBTransport::read_message` override (`MessageDispatcher`
  polls at 100 ms, and `read_handshake_message` now always uses its own finite
  deadline).

Remaining local patches:

- `src/message_devices/adb_message_device.rs`: `read_handshake_message` always
  enforces a finite 10-second `Instant` deadline (failing with `TimedOut` if the
  remaining time rounds down to 0 ms, which libusb treats as unbounded), and
  `auth_handshake` verifies the post-signature reply is `AUTH` before sending
  `AUTH_RSAPUBLICKEY`.
- `src/message_devices/usb/usb_transport.rs`: `disconnect` takes and drops the
  connection handle and releases the USB interface without sending `CLSE(0, 0)`.
- `src/message_devices/usb/adb_usb_device.rs`,
  `src/message_devices/commands/push.rs`, and
  `src/message_devices/adb_session.rs`: `ADBUSBDevice::push_with_mtime` sends
  the source file's modification time in the push's final `DONE` message
  (`push` still sends the current time, matching upstream 4.0.1).
- `src/message_devices/adb_session.rs`: `finish_push` and `check_push_status`
  acknowledge and verify adbd's sync status before sending `QUIT`, accepting
  either order of the sync status and the transport `OKAY` for `DONE`, as well
  as statuses spanning multiple `WRTE` packets.

Switch the app back to the crates.io dependency when a published version
includes these changes.

## Upstream status

Checked on 2026-12-23: crates.io latest release is `4.0.1` (`b7bd3a3`).
Upstream still calls `read_handshake_message` with no timeout for the initial
`CNXN` reply and post-`AUTH_SIGNATURE` reply, sends `SystemTime::now()` for
`DONE` with no way to pass a file's own mtime, only reads a single `WRTE`
after `DONE` without checking for `FAIL` or accepting `WRTE` before `OKAY`, and
sends `CLSE(0, 0)` on `USBTransport::disconnect`.
