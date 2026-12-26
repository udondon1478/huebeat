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
    let mut out = BufWriter::new(std::fs::File::create_new(
        dir.join(format!("{timestamp}-{seed}.csv")),
    )?);
    writeln!(
        out,
        "ms,flow,look,palette,beat,held,send_ms,reconnect,black,flashes,master"
    )?;
    Ok(out)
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
        let places = crate::session::trial::places(lamps);
        let seed = seed();
        let mut out = (!self.inner.lock().unwrap().preview)
            .then(|| record(&self.dir, seed).ok())
            .flatten();
        let noise = self.inner.lock().unwrap().prefs.noise_floor_db;
        let mut conductor = Conductor::new(&places, seed, noise);
        let mut preview = conductor.clone();
        let mut guard = Guard::new(lamps.len());
        let sound = (!self.inner.lock().unwrap().preview).then(|| sound::start(self, input));
        let mut due = self.clock.now_ms();
        let mut resumed = false;
        let mut stopping_frames = 0;
        let mut reconnected = None;
        let start = self.clock.now_ms();
        let mut last_flush = start;
        loop {
            if !c.is_cancelled() {
                tokio::select! {_=time::sleep(Duration::from_millis(due.saturating_sub(self.clock.now_ms())))=>{},_=self.wake.notified()=>{}}
            } else {
                time::sleep(Duration::from_millis(20)).await;
            }
            let now = self.clock.now_ms();
            due = now + 20;
            let (p, op, previewing, identify, dark_test) = {
                let mut s = self.inner.lock().unwrap();
                s.frame = Cancellation::default();
                (
                    s.prefs.clone(),
                    self.op(&s.frame, 250),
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
            if now.saturating_sub(h.at_ms) > 150 || lost {
                h = sound::quiet(now)
            }
            if p.low {
                h.grid = None
            }
            let policy = Policy {
                blackout: black,
                cap: p.cap as f64 / 100.,
                master: master(now, reconnected, black),
                low_stimulation: p.low,
                strobe_allowed: !previewing && !p.low && p.setup.strobe_allowed,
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
            let ticket = guard.shape(now, light, &policy);
            let held = ticket.held;
            let packet = frame(lamps, ticket.out());
            let status = sink.health(&op).await;
            if !black
                && (self.clock.now_ms().saturating_sub(now) > 20
                    || crate::platform::suspend_state().0
                    || op.cancellation.is_cancelled())
            {
                continue;
            }
            if !black && matches!(status, Ok(SinkHealth::Ready)) && !sink.can_submit(now) {
                continue;
            }
            let result = if matches!(status, Ok(SinkHealth::Ready)) || stopping {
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
                resumed = false;
                let mut s = self.inner.lock().unwrap();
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
                if h.signal && v.kind == Kind::Idle {
                    s.trouble.waiting.get_or_insert(now);
                } else {
                    s.trouble.waiting = None
                }
                let mut night = s.view.play.take().map(|v| v.night).unwrap_or_default();
                if !previewing && !stopping && night.last().is_none_or(|v| done >= v.at_ms + 1000) {
                    if night.len() == 600 {
                        night.remove(0);
                    }
                    night.push(view::SentLight {
                        at_ms: done,
                        rgb: sent.clone(),
                    });
                }
                s.view.play = Some(PlayView {
                    night,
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
                    strength: 1.,
                    master: policy.master,
                    sent,
                    at_ms: done,
                    signal: h.signal,
                    held,
                    streaming: true,
                    ..Default::default()
                });
            } else if !stopping && !op.cancellation.is_cancelled() {
                if !self.recover(sink, target, c).await {
                    break;
                }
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
