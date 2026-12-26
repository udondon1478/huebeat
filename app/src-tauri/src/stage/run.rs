use super::*;
use conductor::{Conductor, Kind, LookId, PaletteId};
use core_types::{Delivery, LightChannel, LightFrame, OutputLamp, SinkHealth};
use guard::{Guard, Policy};
use std::io::{BufWriter, Write};
use std::sync::atomic::{AtomicU64, Ordering};
fn seed() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let _ = NEXT.compare_exchange(
        0,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
            | 1,
        Ordering::Relaxed,
        Ordering::Relaxed,
    );
    NEXT.fetch_add(1, Ordering::Relaxed) % 2147483646 + 1
}
#[test]
fn seeds_and_recovery_master() {
    let seeds: std::collections::HashSet<_> = (0..1000).map(|_| seed()).collect();
    assert_eq!(seeds.len(), 1000);
    assert!(seeds.iter().all(|s| (1..=2147483646).contains(s)));
    for (time, value) in [(500, 0.), (2000, 0.5), (3500, 1.), (4000, 1.)] {
        assert_eq!(master(time, Some(500), false), value);
        assert_eq!(master(time, Some(500), true), 0.);
    }
}
fn frame(lamps: &[OutputLamp], rgb: &guard::Light) -> LightFrame {
    LightFrame {
        channels: lamps
            .iter()
            .zip(rgb)
            .flat_map(|(lamp, color)| {
                lamp.channels.iter().map(move |&channel_id| LightChannel {
                    lamp_id: lamp.id.clone(),
                    channel_id,
                    rgb: color.map(|x| x as f32),
                })
            })
            .collect(),
    }
}
fn flow(k: Kind) -> &'static str {
    match k {
        Kind::Idle => "待つ",
        Kind::Quiet => "しずか",
        Kind::Break => "息つぎ",
        Kind::Build => "高まり",
        Kind::Groove => "流れ",
        Kind::Drive => "力強く",
        Kind::Peak => "山場",
    }
}
fn master(now: u64, reconnected: Option<u64>, black: bool) -> f64 {
    if black {
        0.
    } else {
        reconnected.map_or(1., |since| {
            (now.saturating_sub(since) as f64 / 3000.).min(1.)
        })
    }
}
fn record(dir: &Path, seed: u64) -> std::io::Result<BufWriter<std::fs::File>> {
    let dir = dir.join("performances");
    std::fs::create_dir_all(&dir)?;
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let current = dir.join(format!("{timestamp}-{seed}.csv"));
    let mut out = BufWriter::new(std::fs::File::create_new(&current)?);
    // The Hue lease excludes other performances. Protect the open path even
    // if the wall clock went backwards since the previous recording.
    if prune(&dir, &current, 64, 128 * 1024 * 1024).is_err() {
        tracing::warn!("Could not rotate performance records");
    }
    writeln!(
        out,
        "ms,flow,look,palette,beat,held,send_ms,reconnect,black,flashes,master"
    )?;
    Ok(out)
}

fn prune(dir: &Path, current: &Path, limit: usize, bytes: u64) -> std::io::Result<()> {
    let mut recordings = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path == current || !entry.file_type()?.is_file() {
            continue;
        }
        let Some((timestamp, seed)) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".csv"))
            .and_then(|n| n.split_once('-'))
        else {
            continue;
        };
        let (Ok(timestamp), Ok(_)) = (timestamp.parse::<u128>(), seed.parse::<u64>()) else {
            continue;
        };
        recordings.push((timestamp, path, entry.metadata()?.len()));
    }
    recordings.sort_unstable();
    let mut total: u64 = recordings.iter().map(|entry| entry.2).sum();
    let mut count = recordings.len();
    for (_, path, size) in recordings {
        if count <= limit && total <= bytes {
            break;
        }
        std::fs::remove_file(path)?;
        total -= size;
        count -= 1;
    }
    Ok(())
}

#[test]
fn retention_excludes_current_and_unrelated_files() {
    let dir = std::env::temp_dir().join(format!("huebeat-rotation-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    for name in ["1-1.csv", "9-2.csv", "10-1.csv", "11-1.csv", "my.csv"] {
        std::fs::write(dir.join(name), b"data").unwrap();
    }
    let active = dir.join("1-1.csv");
    prune(&dir, &active, 2, 100).unwrap();
    assert!(!dir.join("9-2.csv").exists() && dir.join("10-1.csv").exists());
    prune(&dir, &active, 2, 4).unwrap();
    assert!(!dir.join("10-1.csv").exists() && dir.join("11-1.csv").exists());
    assert!(active.exists() && dir.join("my.csv").exists());
    std::fs::remove_dir_all(dir).unwrap();
}
impl Stage {
    pub(super) async fn play(
        &self,
        sink: &mut dyn LightSink,
        target: &OutputTarget,
        lamps: &[OutputLamp],
        c: &Cancellation,
        input: Input,
    ) {
        let places = crate::adapters::places(lamps);
        let seed = seed();
        let mut out = (!self.inner.lock().unwrap().preview)
            .then(|| record(&self.dir, seed).ok())
            .flatten();
        let noise = self.inner.lock().unwrap().prefs.noise_floor_db;
        let mut conductor = Conductor::new(&places, seed, noise);
        {
            let mut s = self.inner.lock().unwrap();
            s.desk.release(self.clock.now_ms());
            let cooldown = s.desk.cooldown;
            s.desk = Default::default();
            s.desk.cooldown = cooldown;
        }
        let mail = {
            let mut archive = self.archive.lock().unwrap();
            *archive = Default::default();
            archive.forecast.clone()
        };
        let mut mirror = forecast::Mirror::start(places, seed, noise, self.clock.clone(), mail);
        let mut segment = 0;
        let mut since = 0;
        let mut preview = conductor.clone();
        let mut guard = Guard::new(lamps.len());
        let sound = (!self.inner.lock().unwrap().preview).then(|| sound::start(self, input));
        let mut osc = sound
            .as_ref()
            .and(self.osc_target.as_deref())
            .map(crate::adapters::osc::Output::new);
        let mut due = self.clock.now_ms();
        let mut resumed = false;
        let mut stopping_frames = 0;
        let mut reconnected = None;
        let start = self.clock.now_ms();
        let mut last_flush = start;
        let mut pending =
            std::collections::VecDeque::<(u64, u64, guard::Light, &'static str)>::with_capacity(8);
        let mut playing_since = None;
        loop {
            if !c.is_cancelled() {
                tokio::select! {_=time::sleep(Duration::from_millis(due.saturating_sub(self.clock.now_ms())))=>{},_=self.wake.notified()=>{}}
            } else {
                time::sleep(Duration::from_millis(20)).await;
            }
            let now = self.clock.now_ms();
            due = now + 20;
            let (
                p,
                op,
                brightness,
                panel,
                strength,
                allowed,
                strobe,
                cooldown,
                actions,
                previewing,
                identify,
                dark_test,
            ) = {
                let mut s = self.inner.lock().unwrap();
                s.frame = Cancellation::default();
                let allowed =
                    !s.preview && s.prefs.setup.strobe_allowed && s.prefs.confirmed && !s.prefs.low;
                let enabled = allowed && !s.prefs.blackout && !c.is_cancelled();
                conductor.set_low_stimulation(s.prefs.low);
                let (strobe, actions) = s.desk.tick(now, &mut conductor, enabled);
                (
                    s.prefs.clone(),
                    self.op(&s.frame, 250),
                    s.desk.master,
                    s.desk.panel,
                    s.desk.strength,
                    allowed,
                    strobe,
                    s.desk.cooldown.saturating_sub(now),
                    actions,
                    s.preview,
                    s.view.setup.identifying.clone(),
                    s.view.screen == "setup-dark",
                )
            };
            let stopping = c.is_cancelled();
            let black = p.blackout || stopping || dark_test;
            let (mut h, lost, missing) = sound
                .as_ref()
                .map_or((sound::quiet(now), false, false), |rx| *rx.borrow());
            let audio_stopped = sound.as_ref().is_some_and(sound::stopped);
            if audio_stopped || now.saturating_sub(h.at_ms) > 150 || lost {
                h = sound::quiet(now)
            }
            if p.low {
                h.grid = None
            }
            let policy = Policy {
                blackout: black,
                cap: p.cap as f64 / 100.,
                master: master(now, reconnected, black) * f64::from(brightness) / 100.,
                strobe_allowed: allowed,
                strobe_held: strobe,
                low_stimulation: p.low,
                ..Default::default()
            };
            let show = if !previewing {
                &mut conductor
            } else {
                h = conductor::audition_heard(now);
                if p.low {
                    h.grid = None
                }
                preview.set_low_stimulation(p.low);
                preview.audition(LookId::Tide, 1., PaletteId::Embers);
                &mut preview
            };
            show.set_low_stimulation(p.low);
            let mut light = show.step(&h, now + p.ahead_ms);
            if let Some(id) = &identify {
                for (lamp, rgb) in lamps.iter().zip(&mut light) {
                    *rgb = if !dark_test && &lamp.id == id {
                        [0.45, 0.38, 0.30]
                    } else {
                        [0.; 3]
                    };
                }
            }
            let v = show.view();
            if !previewing {
                if black || !actions.is_empty() {
                    since = now + 1;
                }
                if black {
                    segment = now + 1;
                }
                mirror.submit(forecast::Step {
                    heard: h,
                    output: now + p.ahead_ms,
                    at: now,
                    low: p.low,
                    actions,
                    master: policy.master,
                    cap: policy.cap,
                    black,
                });
            }
            let ticket = guard.shape(now, light, &policy);
            let held = ticket.held;
            let flashing = ticket.strobe;
            let packet = frame(lamps, ticket.out());
            let status = sink.health(&op).await;
            #[cfg(test)]
            let delayed = self.delay_candidate.lock().unwrap().take();
            #[cfg(test)]
            if delayed.is_some() {
                time::sleep(Duration::from_millis(35)).await;
            }
            if discard(
                black,
                self.clock.now_ms().saturating_sub(now),
                crate::platform::suspend_state().0,
                op.cancellation.is_cancelled(),
            ) {
                continue;
            }
            if !black && matches!(status, Ok(SinkHealth::Ready)) && !sink.can_submit(now) {
                continue;
            }
            let result = if matches!(status, Ok(SinkHealth::Ready)) || stopping {
                #[cfg(test)]
                if let Some(report) = delayed {
                    let _ = report.send(black);
                }
                sink.submit_at(&packet, now, black, &op).await.ok()
            } else {
                None
            };
            let done = self.clock.now_ms();
            if result.is_some_and(|r| {
                matches!(r.delivery, Delivery::SentUnconfirmed | Delivery::Simulated)
            }) {
                let sent = ticket.out().clone();
                guard.sent(ticket, done);
                if !stopping {
                    if let Some(output) = &mut osc {
                        output.update(done, &h, &v, &sent);
                    }
                }
                let counts = guard.counts();
                let flashes = counts
                    .lamps
                    .into_iter()
                    .chain([counts.mean, counts.marks, counts.jumps])
                    .max()
                    .unwrap_or(0);
                let dark = sent.iter().flatten().all(|x| *x == 0.);
                if let Some(log) = &mut out {
                    let result = writeln!(
                        log,
                        "{},{:?},{:?},{:?},{},{},{},{},{},{},{}",
                        done - start,
                        v.kind,
                        v.look,
                        v.palette,
                        h.grid.is_some(),
                        held,
                        done - now,
                        resumed,
                        dark,
                        flashes,
                        policy.master
                    )
                    .and_then(|_| {
                        if done - last_flush >= 1000 {
                            last_flush = done;
                            log.flush()
                        } else {
                            Ok(())
                        }
                    });
                    if result.is_err() {
                        out = None
                    }
                }
                if !previewing {
                    let origin = *playing_since.get_or_insert(done);
                    // Never wait for a history reader. Bound the backlog even
                    // if the reader is suspended while cloning a snapshot.
                    if let Ok(mut archive) = self.archive.try_lock() {
                        archive.start = origin;
                        archive.since = since;
                        for (at, part, rgb, kind) in pending.drain(..) {
                            archive.record(at, part, &rgb, kind);
                        }
                        if !black {
                            archive.record(done, segment, &sent, flow(v.kind));
                        }
                    } else if !black {
                        if pending.len() == 8 {
                            pending.pop_front();
                        }
                        pending.push_back((done, segment, sent.clone(), flow(v.kind)));
                    }
                }
                resumed = false;
                let mut s = self.inner.lock().unwrap();
                s.desk.disconnected = None;
                if s.view.screen == "resume" && !stopping {
                    s.view.screen = "play";
                }
                if previewing && !black && !s.prefs.blackout && !dark && !held {
                    if s.view.screen == "setup-lamps"
                        && identify == s.view.setup.identifying
                        && lamps.iter().zip(&sent).any(|(l, rgb)| {
                            Some(&l.id) == identify.as_ref() && rgb.iter().any(|v| *v > 0.)
                        })
                    {
                        s.emitting = identify;
                    }
                    if s.view.screen == "setup-bright" {
                        s.shown_cap = Some(p.cap);
                    }
                }
                s.trouble.record = !previewing && out.is_none();
                s.trouble.model = !previewing && missing;
                s.trouble.lost = !previewing && lost;
                s.trouble.audio_stopped = audio_stopped;
                if h.signal && v.kind == Kind::Idle {
                    s.trouble.waiting.get_or_insert(now);
                } else {
                    s.trouble.waiting = None
                }
                s.view.play = Some(PlayView {
                    flow: flow(v.kind),
                    look: format!("{:?}", v.look),
                    palette: format!("{:?}", v.palette),
                    w: v.w,
                    beat: h.grid.map(|_| v.k),
                    downbeat: h.grid.and_then(|g| g.downbeat),
                    period_ms: h.grid.map(|g| g.period_ms),
                    started_ms: start,
                    connected_since_ms: Some(reconnected.unwrap_or(start)),
                    confidence: h.grid.map_or(0., |g| g.confidence),
                    anchor_ms: h.grid.map(|g| g.anchor_ms),
                    remaining_s: v.remaining_s,
                    keep: v.keep,
                    strength,
                    brightness,
                    hand: panel,
                    strobe_held: flashing,
                    strobe_cooldown_ms: cooldown,
                    master: policy.master,
                    sent,
                    at_ms: done,
                    signal: h.signal,
                    held,
                    streaming: true,
                    ..Default::default()
                });
            } else if !stopping && !op.cancellation.is_cancelled() {
                {
                    let mut s = self.inner.lock().unwrap();
                    s.desk.disconnected.get_or_insert(done);
                    s.desk.release(done);
                    s.desk.panel = false;
                }
                if !self.recover(sink, target, c).await {
                    break;
                }
                segment = self.clock.now_ms();
                since = segment;
                resumed = true;
                due = self.clock.now_ms();
                reconnected = Some(due);
            }
            if stopping {
                stopping_frames += 1;
                if stopping_frames >= 3 {
                    break;
                }
            }
        }
    }
}

fn discard(black: bool, age: u64, suspended: bool, cancelled: bool) -> bool {
    !black && (age > 20 || suspended || cancelled)
}

#[test]
fn stale_candidate_is_discarded_but_black_is_sent() {
    assert!(!discard(false, 20, false, false));
    for (age, suspended, cancelled) in [(21, false, false), (0, true, false), (0, false, true)] {
        assert!(discard(false, age, suspended, cancelled));
        assert!(!discard(true, age, suspended, cancelled));
    }
}
