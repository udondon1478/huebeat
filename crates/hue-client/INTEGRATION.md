# Hue integration

- Discover only on explicit request with `discover_bridges`. A manual IP can
  be used to form a `SocketAddr` on port 443. Call `pin::probe` without
  credentials and display its SHA-256 fingerprint for owner approval. Persist
  the approved fingerprint with the selected bridge ID and endpoint.
  After approval, call `TrustedBridge::bridge_id` to read the lowercase
  16-digit hardware ID from credential-free, pinned HTTPS `/api/config`.
  When an endpoint changes, verify both this ID and the original pin before
  updating the endpoint. The hardware ID alone does not establish trust.
- Call `pair_trusted` from the physical-button pairing flow. It returns
  `Credentials` for the credential store. Authenticate an existing selection
  through `HueClient::with_trust`. The legacy `pair` and `HueClient::new`
  signatures return `TrustRequired`; keep keys out of all IPC and telemetry.
- For migration, validate and parse the legacy settings under the settings
  writer lock before calling `credentials::migrate_legacy`. Use
  `replace_legacy_settings` in the replacement callback with a freshly
  serialized secret-free settings type and the exact source bytes. Use
  `WindowsCredentials` with an app-specific namespace.
- Use `area_lamps` for lamp names, positions and channel IDs, and
  `identify_lamp` to identify one member in an inactive area. For a stream,
  read the application ID from the authenticated client. Use the selected
  Bridge/area pair for the entire operation and serialize start, stop and
  recovery under the app latch.
- Before opening DTLS, call `AreaLease::start_with_checkpoint`. Persist the
  journal alongside the bridge ID before START. Retain the lease on timeout
  or cancellation. On restart, load the journal as unresolved output state
  and use `AreaLease::resume` with the same approved bridge and credentials.
- Start `AreaMonitor::poll` at its 2.5-second interval independently of the
  frame loop. Treat inactivity, missing area, changed or unknown ownership,
  or two consecutive probe failures as lost. A failed send is an immediate
  transport fault. `HueStreamer::submit` uses the application monotonic clock
  and returns the shared `Submission` type. A successful send is unconfirmed.
  Call `HueStreamer::can_submit(now_ms)` before computing the governed
  frame, using the same timestamp for `submit`. For forced blackout or the
  final black before STOP, call `submit_forced_black` with all participating
  channels. Its payload is black regardless of the supplied RGB values.
- Stop frame submission and close DTLS before calling
  `stop_restore_with_checkpoint` with a fresh cleanup deadline. Persist each
  checkpoint, including the list after each restored lamp. Keep the lease for
  retry when the method reports remaining IDs or an unresolved CLIP state.
  An ambiguous START while CLIP is inactive keeps its journal for explicit
  reconciliation. Same-target re-arm and blackout behavior live in the session
  controller.
- For recovery after closing a lost DTLS transport, retain the same lease and
  call `restart_for_recovery` with the same journal writer on each attempt.
  Keep the validated target across attempts. Open DTLS only on returned
  matching active ownership. After installing the new transport, call
  `finish_recovery()` so a later transport loss starts a new recovery.

The guarded recovery stops our own active session before restarting. This
matches [Hyperion's openStream sequence](https://raw.githubusercontent.com/hyperion-project/hyperion.ng/master/libsrc/leddevice/dev_net/LedDevicePhilipsHue.cpp).
Unknown or different owners prevent STOP, including when retrying a
throttled action. A confirmed STOP and START are retained across recovery
attempts. Bridge-side authorization between the final status read and the
STOP request still needs firmware verification.

The status read before STOP reduces the ownership race. Confirm the bridge
firmware rejects a STOP from credentials that do not own the current stream,
since separate CLIP reads and writes cannot provide an atomic owner check.
Verify the CLIP owner field, gradient membership and restoration, identify
behavior, and the wire settings in `hue-stream/src/unverified.rs` on the
target firmware. The official specification pages were unavailable during
implementation.
