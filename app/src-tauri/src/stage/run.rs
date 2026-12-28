use super::*;
mod recording;
use conductor::{Conductor, Kind, LookId, PaletteId, Source};
use core_types::{Delivery, LightChannel, LightFrame, OutputLamp, SinkHealth};
use guard::{Guard, Policy};
use recording::{Recording, Row};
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
pub(super) fn flow(k: Kind) -> &'static str {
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
fn record(
    dir: &Path,
    seed: u64,
    path: &std::sync::OnceLock<PathBuf>,
) -> std::io::Result<BufWriter<std::fs::File>> {
    let dir = dir.join("performances");
    std::fs::create_dir_all(&dir)?;
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let current = dir.join(format!("{timestamp}-{seed}.csv"));
    let mut out = BufWriter::new(std::fs::File::create_new(&current)?);
    let _ = path.set(current.clone());
    // The Hue lease excludes other performances. Protect the open path even
    // if the wall clock went backwards since the previous recording.
    if prune(&dir, &current, 64, 128 * 1024 * 1024).is_err() {
        tracing::warn!("Could not rotate performance records");
    }
    writeln!(
        out,
        "ms,flow,look,palette,beat,held,send_ms,reconnect,black,flashes,master,cue,src,why,low,mid,high,loud,conf,hit_low,hit_mid,hit_high,style,duck"
    )?;
    Ok(out)
}

pub(super) fn prune(dir: &Path, current: &Path, limit: usize, bytes: u64) -> std::io::Result<()> {
    let mut recordings = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file() {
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
        let note = seed.strip_suffix(".notes");
        let seed = note.unwrap_or(seed);
        if !timestamp
            .bytes()
            .chain(seed.bytes())
            .all(|c| c.is_ascii_digit())
        {
            continue;
        }
        let (Ok(timestamp), Ok(_)) = (timestamp.parse::<u128>(), seed.parse::<u64>()) else {
            continue;
        };
        if note.is_some() {
            if !path.with_extension("").with_extension("csv").try_exists()? {
                let _ = std::fs::remove_file(path);
            }
        } else if path != current {
            let notes = path.with_extension("notes.csv");
            let mut size = entry.metadata()?.len();
            if notes.try_exists()? {
                size += notes.symlink_metadata()?.len();
            }
            recordings.push((timestamp, path, size));
        }
    }
    recordings.sort_unstable();
    let mut total: u64 = recordings.iter().map(|entry| entry.2).sum();
    let mut count = recordings.len();
    for (_, path, size) in recordings {
        if count <= limit && total <= bytes {
            break;
        }
        if std::fs::remove_file(&path).is_err() {
            continue;
        }
        let notes = path.with_extension("notes.csv");
        let retained = if std::fs::remove_file(&notes).is_err() {
            notes.symlink_metadata().map_or(0, |m| m.len())
        } else {
            0
        };
        total = total.saturating_sub(size.saturating_sub(retained));
        count -= 1;
    }
    Ok(())
}

#[test]
fn rotation_counts_nights_and_cleans_orphans() {
    let dir = std::env::temp_dir().join(format!("huebeat-pairs-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    for name in [
        "1-1.csv",
        "1-1.notes.csv",
        "2-2.csv",
        "2-2.notes.csv",
        "3-3.notes.csv",
        "other.notes.csv",
        "4-4.csv",
        "4-4.notes.csv",
    ] {
        std::fs::write(dir.join(name), b"data").unwrap();
    }
    let active = dir.join("4-4.csv");
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let locked = std::fs::File::options()
            .read(true)
            .share_mode(1)
            .open(dir.join("1-1.csv"))
            .unwrap();
        prune(&dir, &active, 1, 100).unwrap();
        assert!(dir.join("1-1.notes.csv").exists());
        assert!(!dir.join("2-2.notes.csv").exists() && !dir.join("2-2.csv").exists());
        drop(locked);
        for name in ["2-2.csv", "2-2.notes.csv"] {
            std::fs::write(dir.join(name), b"data").unwrap();
        }
    }
    prune(&dir, &active, 2, 100).unwrap();
    assert!(dir.join("1-1.notes.csv").exists());
    prune(&dir, &active, 1, 100).unwrap();
    for name in ["1-1.csv", "1-1.notes.csv", "3-3.notes.csv"] {
        assert!(!dir.join(name).exists());
    }
    assert!(dir.join("2-2.notes.csv").exists());
    prune(&dir, &active, 64, 7).unwrap();
    assert!(!dir.join("2-2.csv").exists() && !dir.join("2-2.notes.csv").exists());
    assert!(
        active.exists()
            && dir.join("4-4.notes.csv").exists()
            && dir.join("other.notes.csv").exists()
    );
    std::fs::remove_dir_all(dir).unwrap();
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
// Only the controls needed by a frame. Keep the cancellation token live
// even if a window snapshot temporarily prevents us reading fresh controls.
struct Controls {
    frame: Cancellation,
    blackout: bool,
    low: bool,
    cap: u8,
    ahead_ms: u64,
    brightness: u8,
    panel: bool,
    strength: f32,
    allowed: bool,
    cooldown: u64,
    identify: Option<String>,
    dark_test: bool,
}

impl Controls {
    fn render(&self, show: &mut Conductor, heard: &core_types::Heard, now: u64) -> guard::Light {
        show.set_low_stimulation(self.low);
        show.step(heard, now + self.ahead_ms)
    }

    fn strobe_allowed(s: &State) -> bool {
        !s.preview && s.prefs.setup.strobe_allowed && s.prefs.confirmed && !s.prefs.low
    }

    fn read(s: &State) -> Self {
        Self {
            frame: s.frame.clone(),
            blackout: s.prefs.blackout,
            low: s.prefs.low,
            cap: s.prefs.cap,
            ahead_ms: s.prefs.ahead_ms,
            brightness: s.desk.master,
            panel: s.desk.panel,
            strength: s.desk.strength,
            allowed: Self::strobe_allowed(s),
            cooldown: s.desk.cooldown,
            identify: s.view.setup.identifying.clone(),
            dark_test: s.view.screen == "setup-dark",
        }
    }
}

#[test]
fn ahead_advances_the_rendered_beat_by_the_selected_delay() {
    let dir = super::tests::location();
    let clock = Arc::new(core_types::sim::ManualClock::default());
    let stage = Stage::new(
        clock.clone(),
        Arc::new(Service::new(dir.clone(), clock)),
        dir,
        PathBuf::new(),
        &crate::settings::defaults().settings,
    );
    let beats = |ahead_ms| {
        let controls = {
            let mut s = stage.inner.lock().unwrap();
            s.prefs.low = false;
            s.prefs.ahead_ms = ahead_ms;
            Controls::read(&s)
        };
        let mut show = Conductor::new(
            &[core_types::LampPlace {
                lamp: "fixture".into(),
                kind: core_types::LampKind::Ribbon,
                x: 0.,
            }],
            7,
            None,
        );
        let mut times = vec![];
        for now in (20..=10000).step_by(20) {
            let mut heard = conductor::audition_heard(now - 10);
            heard.hits = [None; 3];
            heard.grid = Some(core_types::BeatGrid {
                period_ms: 500.,
                anchor_ms: (now / 500 * 500) as f64,
                downbeat: None,
                confidence: 1.,
            });
            let light = controls.render(&mut show, &heard, now);
            let v = show.view();
            if now > 5000 && v.cued {
                assert_eq!(v.src, Source::Grid);
                assert!(light[0].iter().any(|x| *x > 0.));
                times.push(now);
            }
        }
        times
    };
    let early = beats(120);
    // At this groove level the ribbon lights every other beat.
    assert_eq!(early, [5380, 6380, 7380, 8380, 9380]);
    assert_eq!(
        beats(40),
        early.into_iter().map(|t| t + 80).collect::<Vec<_>>()
    );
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
        let (previewing, noise, cue, style) = {
            let s = self.inner.lock().unwrap();
            (
                s.preview,
                s.prefs.noise_floor_db,
                s.prefs.cue,
                s.prefs.style,
            )
        };
        let mut review = notes::Review::default();
        let out = if previewing {
            None
        } else {
            self.csv_dropped.store(0, Ordering::Relaxed);
            Recording::start(self, seed, review.path.clone())
        };
        let mut record_failed = !previewing && out.is_none();
        let mut conductor = Conductor::new(&places, seed, noise);
        let mut p = {
            let mut s = self.inner.lock().unwrap();
            s.desk.release(self.clock.now_ms());
            let cooldown = s.desk.cooldown;
            s.desk = Default::default();
            s.desk.cooldown = cooldown;
            Controls::read(&s)
        };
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
        let sound = (!previewing).then(|| sound::start(self, input));
        let mut osc = sound
            .as_ref()
            .and(self.osc_target.as_deref())
            .map(crate::adapters::osc::Output::new);
        let mut due = self.clock.now_ms();
        let mut resumed = false;
        let mut stopping_frames = 0;
        let mut reconnected = None;
        let start = self.clock.now_ms();
        let mut pending =
            std::collections::VecDeque::<(u64, u64, guard::Light, &'static str)>::with_capacity(8);
        let mut initial_cue = Some(cue);
        loop {
            if !c.is_cancelled() {
                tokio::select! {_=time::sleep(Duration::from_millis(due.saturating_sub(self.clock.now_ms())))=>{},_=self.wake.notified()=>{}}
            } else {
                time::sleep(Duration::from_millis(20)).await;
            }
            let now = self.clock.now_ms();
            due = now + 20;
            let (strobe, mut actions) = match self.inner.try_lock() {
                Ok(mut s) => {
                    s.frame = Cancellation::default();
                    let enabled =
                        Controls::strobe_allowed(&s) && !s.prefs.blackout && !c.is_cancelled();
                    let tick = s.desk.tick(now, enabled);
                    p = Controls::read(&s);
                    tick
                }
                // Never extend a strobe lease from cached state.
                Err(std::sync::TryLockError::WouldBlock) => (false, Vec::new()),
                Err(std::sync::TryLockError::Poisoned(_)) => panic!("stage state poisoned"),
            };
            if let Some(cue) = initial_cue.take() {
                actions.insert(0, conductor::Hand::Cue(cue));
                actions.insert(0, conductor::Hand::Style(style));
            }
            conductor.set_low_stimulation(p.low);
            for &action in &actions {
                conductor.hand(action);
            }
            let stopping = c.is_cancelled();
            let black = p.blackout || stopping || p.dark_test || p.frame.is_cancelled();
            let op = if black {
                self.op(&Cancellation::default(), 250)
            } else {
                self.op(&p.frame, 250)
            };
            let identify = p.identify.clone();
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
                master: master(now, reconnected, black) * f64::from(p.brightness) / 100.,
                strobe_allowed: p.allowed,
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
            let mut light = p.render(show, &h, now);
            if let Some(id) = &identify {
                for (lamp, rgb) in lamps.iter().zip(&mut light) {
                    *rgb = if !p.dark_test && &lamp.id == id {
                        [0.45, 0.38, 0.30]
                    } else {
                        [0.; 3]
                    };
                }
            }
            let v = show.view();
            if !previewing && !black {
                review.capture(now - start, segment, v.changes);
            }
            let kind = if v.open || previewing {
                v.kind
            } else {
                Kind::Idle
            };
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
            let age = self.clock.now_ms().saturating_sub(now);
            let suspended = crate::platform::suspend_state().0;
            let cancelled = op.cancellation.is_cancelled();
            let note = |reason: &'static str, elapsed: u64| {
                hue_client::diag::try_frame(start, now - start, reason, elapsed, black);
            };
            if discard(black, age, suspended, cancelled) {
                note(
                    if cancelled {
                        "cancelled"
                    } else if suspended {
                        "suspended"
                    } else {
                        "stale"
                    },
                    age,
                );
                continue;
            }
            if !black && matches!(status, Ok(SinkHealth::Ready)) && !sink.can_submit(now) {
                note("rate_limit", age);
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
            let elapsed = done - now;
            if elapsed > 50 {
                note("slow", elapsed);
            }
            match result.as_ref().map(|r| &r.delivery) {
                Some(Delivery::NotSent) => note("not_sent", elapsed),
                Some(Delivery::Unknown) => note("unknown", elapsed),
                None if op.cancellation.is_cancelled() => note("cancelled", elapsed),
                None if !stopping && !matches!(status, Ok(SinkHealth::Ready)) => {
                    note("unavailable", elapsed)
                }
                None => note("failed", elapsed),
                _ => {}
            }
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
                if let Some(log) = &out {
                    record_failed |= !log.push(Row {
                        ms: done - start,
                        flow: kind,
                        heard: h,
                        view: v,
                        look: v.look,
                        palette: v.palette,
                        beat: h.grid.is_some(),
                        held,
                        send_ms: done - now,
                        reconnect: resumed,
                        black: dark,
                        flashes,
                        master: policy.master,
                    });
                }
                if !previewing {
                    if !black {
                        review.observe(done - start, segment, kind, v);
                    }
                    // Never wait for a history reader. Bound the backlog even
                    // if the reader is suspended while cloning a snapshot.
                    if let Ok(mut archive) = self.archive.try_lock() {
                        archive.start = start;
                        archive.since = since;
                        for (at, part, rgb, kind) in pending.drain(..) {
                            archive.record(at, part, &rgb, kind);
                        }
                        if !black {
                            archive.record(done, segment, &sent, flow(kind));
                        }
                    } else if !black {
                        if pending.len() == 8 {
                            pending.pop_front();
                        }
                        pending.push_back((done, segment, sent.clone(), flow(kind)));
                    }
                }
                resumed = false;
                let play = PlayView {
                    flow: flow(kind),
                    look: format!("{:?}", v.look),
                    palette: format!("{:?}", v.palette),
                    cue: v.cue,
                    style: v.style,
                    src: match v.src {
                        Source::Grid => "grid",
                        Source::Free => "free",
                        Source::Sound => "sound",
                    },
                    open: v.open,
                    ever: v.ever,
                    beat: (v.src == Source::Grid).then_some(v.k),
                    downbeat: v.downbeat,
                    period_ms: v.period_ms,
                    started_ms: start,
                    connected_since_ms: Some(reconnected.unwrap_or(start)),
                    confidence: v.confidence,
                    anchor_ms: v.anchor_ms,
                    remaining_s: v.remaining_s,
                    keep: v.keep,
                    strength: p.strength,
                    brightness: p.brightness,
                    hand: p.panel,
                    strobe_held: flashing,
                    strobe_cooldown_ms: p.cooldown.saturating_sub(now),
                    master: policy.master,
                    sent,
                    at_ms: done,
                    signal: h.signal,
                    held,
                    streaming: true,
                    ..Default::default()
                };
                // A missed display update is replaced by the next delivered frame.
                if let Ok(mut s) = self.inner.try_lock() {
                    s.desk.disconnected = None;
                    if s.view.screen == "resume" && !stopping {
                        s.view.screen = "play";
                    }
                    if previewing && !black && !s.prefs.blackout && !dark && !held {
                        if s.view.screen == "setup-lamps"
                            && identify == s.view.setup.identifying
                            && lamps.iter().zip(&play.sent).any(|(l, rgb)| {
                                Some(&l.id) == identify.as_ref() && rgb.iter().any(|v| *v > 0.)
                            })
                        {
                            s.emitting = identify;
                        }
                        if s.view.screen == "setup-bright" {
                            s.shown_cap = Some(p.cap);
                        }
                    }
                    s.trouble.record = record_failed;
                    s.trouble.model = !previewing && missing;
                    s.trouble.lost = !previewing && lost;
                    s.trouble.audio_stopped = audio_stopped;
                    if h.signal && !v.open {
                        s.trouble.waiting.get_or_insert(now);
                    } else {
                        s.trouble.waiting = None
                    }
                    s.view.play = Some(play);
                }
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
        // Black frames have already gone out. Close the producer first so the
        // writer can drain the tail even when no periodic flush was due.
        if let Some(log) = out {
            record_failed |= !log.finish().await;
        }
        if record_failed {
            self.inner.lock().unwrap().trouble.record = true;
        }
        if !previewing {
            review.finish_pull();
            self.archive.lock().unwrap().review = Some(Arc::new(Mutex::new(review)));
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
