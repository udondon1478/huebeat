use super::*;

// Export only known operations and typed counters. Never copy arbitrary
// transport errors, metadata or identifiers from the in-memory log.
fn sanitized(log: &str) -> String {
    use std::fmt::Write;
    let mut out = String::from("huebeat diagnostics v1\n");
    for line in log.lines() {
        let Some((at, body)) = line.split_once("ms ") else {
            continue;
        };
        let Ok(ms) = at.parse::<u64>() else { continue };
        if body == "OSC /hue2/genre retired; sending flow instead" {
            let _ = writeln!(out, "{ms}ms OSC genre retired, flow enabled");
            continue;
        }
        let mut fields = body.split_ascii_whitespace();
        let event = match fields.next() {
            Some(
                event @ ("launch" | "check" | "list_areas" | "certificate" | "identity"
                | "area_status" | "mapping" | "restore" | "first_send" | "start" | "stop"
                | "auth/v1" | "GET" | "PUT" | "POST" | "dtls"),
            ) => event,
            _ => continue,
        };
        let _ = write!(out, "{ms}ms {event}");
        for field in fields {
            match field {
                "ok=true" | "ok=false" | "incomplete" | "timeout" | "transport" => {
                    let _ = write!(out, " {field}");
                }
                _ => {
                    if let Some((key @ ("duration_ms" | "http"), value)) = field.split_once('=') {
                        if let Ok(n) = value.parse::<u32>() {
                            let _ = write!(out, " {key}={n}");
                        }
                    }
                }
            }
        }
        out.push('\n');
    }
    out
}

impl Stage {
    pub(crate) fn save_diagnostics(&self) -> Result<(), ()> {
        let mut s = self.inner.lock().unwrap();
        if !matches!(s.view.screen, "endfail" | "ended" | "error") {
            return Err(());
        }
        s.view.diagnostics_saved = false;
        let dir = self.dir.join("performances");
        let mut data = sanitized(&hue_client::diag::export());
        let dropped = self.csv_dropped.load(std::sync::atomic::Ordering::Relaxed);
        data.push_str(&format!("csv_dropped_rows={dropped}\n"));
        const FAILURE: &str = "診断記録を保存できません。保存先を確認してください";
        if std::fs::create_dir_all(&dir)
            .and_then(|_| {
                crate::settings::write_atomic(&dir.join("diagnostics.txt"), data.as_bytes())
            })
            .is_err()
        {
            s.trouble.bridge = Some(FAILURE);
            return Err(());
        }
        if s.trouble.bridge == Some(FAILURE) {
            s.trouble.bridge = None;
        }
        s.view.diagnostics_saved = true;
        Ok(())
    }
}

#[test]
fn export_retains_only_known_events_and_typed_fields() {
    let text = sanitized(concat!(
        "1ms GET private-area http=403 key=mock-secret 192.0.2.1\n",
        "2ms identity ok=false duration_ms=170 user=private-user\n",
        "3ms dtls_error=private-device private-path\n",
        "4ms POST file=/private-user/test http=secret\n",
        "5ms OSC /hue2/genre retired; sending flow instead\n",
    ));
    assert_eq!(
        text,
        concat!(
            "huebeat diagnostics v1\n1ms GET http=403\n",
            "2ms identity ok=false duration_ms=170\n4ms POST\n",
            "5ms OSC genre retired, flow enabled\n",
        )
    );
}
