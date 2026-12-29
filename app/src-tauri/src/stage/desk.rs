use super::*;
use conductor::{Hand, LookId::*, PaletteId::*};
use std::collections::VecDeque;
use view::SentLight;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Cue(Option<Cue>),
    Style {
        color: Option<bool>,
        duck: Option<conductor::Duck>,
        looks: Option<bool>,
    },
    Panel,
    Keep,
    Next,
    Auto,
    Look(usize),
    Palette(usize),
    Strength(usize),
    Master(u8),
    Adjust(i8),
    Strobe(bool),
    Sustain,
}

pub struct Desk {
    pub master: u8,
    pub panel: bool,
    pub strength: f32,
    pending: Vec<Hand>,
    until: u64,
    pressed: Option<u64>,
    lease: u64,
    pub cooldown: u64,
    pub disconnected: Option<u64>,
}
impl Default for Desk {
    fn default() -> Self {
        Self {
            master: 100,
            panel: false,
            strength: 1.,
            pending: vec![],
            until: 0,
            pressed: None,
            lease: 0,
            cooldown: 0,
            disconnected: None,
        }
    }
}
impl Desk {
    pub fn release(&mut self, now: u64) {
        if self.pressed.take().is_some() {
            self.cooldown = now + 10000;
        }
    }
    pub fn tick(&mut self, now: u64, allowed: bool) -> (bool, Vec<Hand>) {
        let mut actions = std::mem::take(&mut self.pending);
        if self.until != 0 && now >= self.until {
            actions.push(Hand::Auto);
            self.strength = 1.;
            self.panel = false;
            self.until = 0;
        }
        if !allowed
            || now >= self.lease
            || self.pressed.is_some_and(|t| now.saturating_sub(t) >= 5000)
        {
            self.release(now)
        }
        (self.pressed.is_some(), actions)
    }
    fn apply(
        &mut self,
        action: Control,
        now: u64,
        low: bool,
        allowed: bool,
        keep: bool,
    ) -> Result<(), ()> {
        if self.pending.len() >= 32 {
            return Err(());
        }
        match action {
            Control::Cue(_) | Control::Style { .. } => return Err(()),
            Control::Panel => self.panel = !self.panel,
            Control::Master(v) => self.master = v.min(100),
            Control::Adjust(d) => self.master = self.master.saturating_add_signed(d).min(100),
            Control::Next => {
                self.until = 0;
                self.pending.push(Hand::Next)
            }
            Control::Keep => self.pending.push(Hand::Keep(!keep)),
            Control::Auto => {
                self.panel = false;
                self.until = 0;
                self.strength = 1.;
                self.pending.push(Hand::Auto)
            }
            Control::Strength(i) => {
                self.strength = *[0.7, 1., 1.3].get(i).ok_or(())?;
                self.pending.push(Hand::Strength(self.strength))
            }
            Control::Look(_) | Control::Palette(_) => {
                let choice = match action {
                    Control::Look(i) if !low || i < 3 => Hand::Look(
                        *[Drift, Rest, Tide, Pass, Swap, Heart, Call, Full, Rise, Wipe]
                            .get(i)
                            .ok_or(())?,
                    ),
                    Control::Palette(i) => Hand::Palette(
                        *[
                            Embers, Dusk, Deepsea, Wisteria, Moss, Ice, Garnet, Amber, Mist, Neon,
                            Citrus, Candle,
                        ]
                        .get(i)
                        .ok_or(())?,
                    ),
                    _ => return Err(()),
                };
                self.pending.extend([Hand::Keep(false), choice]);
                self.until = now + 120000;
            }
            Control::Strobe(false) => self.release(now),
            Control::Strobe(true) if allowed && !low && now >= self.cooldown => {
                self.pressed.get_or_insert(now);
                self.lease = now + 250;
            }
            Control::Sustain if allowed && !low && self.pressed.is_some() && now < self.lease => {
                self.lease = now + 250;
            }
            Control::Strobe(true) | Control::Sustain => {}
        }
        Ok(())
    }
}

#[tauri::command]
pub fn play_control(stage: tauri::State<'_, Arc<Stage>>, action: Control) -> Result<(), ()> {
    control(&stage, action)
}

pub(super) fn control(stage: &Arc<Stage>, action: Control) -> Result<(), ()> {
    let mut s = stage.inner.lock().unwrap();
    let now = stage.clock.now_ms();
    if matches!(action, Control::Strobe(false)) {
        s.desk.release(now);
        return Ok(());
    }
    let Some(p) = s.view.play.as_ref() else {
        return Err(());
    };
    if s.view.screen != "play" || !p.streaming || s.prefs.blackout {
        return Ok(());
    }
    let (keep, low, allowed) = (p.keep, s.prefs.low, s.prefs.setup.strobe_allowed);
    if let Control::Style { color, duck, looks } = action {
        s.desk.pending.retain(|h| !matches!(h, Hand::Style(_)));
        if s.desk.pending.len() >= 32 {
            return Err(());
        }
        let prev = s.prefs.style;
        let style = conductor::Style {
            color: color.unwrap_or(prev.color),
            duck: duck.unwrap_or(prev.duck),
            looks: looks.unwrap_or(prev.looks),
        };
        s.prefs.style = style;
        s.desk.pending.push(Hand::Style(style));
    } else if let Control::Cue(choice) = action {
        if low {
            return Err(());
        }
        // Only the final choice before the next frame affects the conductor.
        s.desk.pending.retain(|h| !matches!(h, Hand::Cue(_)));
        if s.desk.pending.len() >= 32 {
            return Err(());
        }
        let cue = choice.unwrap_or(match s.prefs.cue {
            Cue::Beat => Cue::Sound,
            Cue::Sound => Cue::Beat,
        });
        s.desk.pending.push(Hand::Cue(cue));
        s.prefs.cue = cue;
    } else {
        return s.desk.apply(action, now, low, allowed, keep);
    }
    if !s.saving_cue {
        s.saving_cue = true;
        drop(s);
        let worker = stage.clone();
        if std::thread::Builder::new()
            .name("save-cue".into())
            .spawn(move || worker.save_cue())
            .is_err()
        {
            let mut s = stage.inner.lock().unwrap();
            s.saving_cue = false;
            s.trouble.cue_save_failed = true;
        }
    }
    Ok(())
}

// Independent of the fast view. Keep just one actual sample per score column
// and an online linear mean per 20 seconds. Never bridge a break in delivery.
#[derive(Default)]
pub struct Archive {
    pub(super) review: Option<Arc<Mutex<notes::Review>>>,
    pub start: u64,
    pub forecast: Arc<forecast::Mailbox>,
    pub since: u64,
    segment: u64,
    score: VecDeque<SentLight>,
    pub(super) night: VecDeque<SentLight>,
    count: u64,
}
impl Archive {
    pub fn record(&mut self, at: u64, segment: u64, rgb: &[[f64; 3]], flow: &'static str) {
        let bucket = (at - self.start) / 20000;
        let split = segment != self.segment;
        self.segment = segment;
        // End a band at its last observed frame, never at the next reconnect.
        if !split {
            for q in [self.score.back_mut(), self.night.back_mut()]
                .into_iter()
                .flatten()
            {
                q.end_ms = at;
            }
        }
        let sample = || SentLight {
            at_ms: at,
            end_ms: at + 20,
            rgb: rgb.to_vec(),
            flow,
        };
        if self
            .score
            .back()
            .is_none_or(|q| split || at - q.at_ms >= 40 || flow != q.flow)
        {
            self.score.push_back(sample());
            if self.score.len() > 800 {
                self.score.pop_front();
            }
        }
        self.score.back_mut().unwrap().end_ms = at + 20;
        if self
            .night
            .back()
            .is_none_or(|q| split || (q.at_ms - self.start) / 20000 != bucket)
        {
            self.night.push_back(sample());
            // Ten hours plus room for interrupted buckets.
            if self.night.len() > 2160 {
                self.night.pop_front();
            }
            self.count = 1;
        } else {
            self.night.back_mut().unwrap().end_ms = at + 20;
            self.count += 1;
            for (mean, value) in self
                .night
                .back_mut()
                .unwrap()
                .rgb
                .iter_mut()
                .flatten()
                .zip(rgb.iter().flatten())
            {
                *mean += (*value - *mean) / self.count as f64;
            }
        }
    }
}
#[derive(Serialize)]
pub struct Timeline {
    start: u64,
    now: u64,
    rows: VecDeque<SentLight>,
    ahead: Option<forecast::Forecast>,
}
#[tauri::command]
pub async fn play_archive(
    stage: tauri::State<'_, Arc<Stage>>,
    night: bool,
) -> Result<Timeline, ()> {
    let live = {
        let s = stage.inner.lock().map_err(|_| ())?;
        !night && !s.prefs.blackout && s.view.play.as_ref().is_some_and(|p| p.streaming)
    };
    let a = stage.archive.lock().map_err(|_| ())?;
    let (start, since, mail) = (a.start, a.since, a.forecast.clone());
    let rows = if night {
        a.night.clone()
    } else {
        a.score.clone()
    };
    drop(a);
    let now = stage.clock.now_ms();
    let ahead = if live { mail.request(now, since) } else { None };
    Ok(Timeline {
        start,
        now,
        rows,
        ahead,
    })
}

#[test]
fn interrupted_bucket_does_not_paint_across_outage() {
    let mut a = Archive::default();
    for at in [0, 20, 40, 60, 5000, 5020] {
        a.record(at, if at < 5000 { 0 } else { 1 }, &[[1.; 3]], "");
    }
    assert_eq!(a.night.len(), 2);
    assert_eq!((a.night[0].end_ms, a.night[1].at_ms), (80, 5000));
    assert_eq!((a.score[1].end_ms, a.score[2].at_ms), (80, 5000));
}

#[test]
fn permission_and_strobe_deadlines_are_enforced_without_the_window() {
    let mut d = Desk::default();
    for (low, allowed) in [(true, true), (false, false)] {
        d.apply(Control::Strobe(true), 0, low, allowed, false)
            .unwrap();
        assert!(!d.tick(0, true).0);
    }
    d.apply(Control::Strobe(true), 0, false, true, false)
        .unwrap();
    for now in (0..5000).step_by(100) {
        d.apply(Control::Sustain, now, false, true, false).unwrap();
        assert!(d.tick(now, true).0);
    }
    assert!(!d.tick(5000, true).0);
    for now in [5001, 14999, 15000] {
        d.apply(Control::Strobe(true), now, false, true, false)
            .unwrap();
        assert_eq!(d.tick(now, true).0, now == 15000);
    }
    assert!(!d.tick(15001, false).0);
    assert_eq!(d.cooldown, 25001);
}

#[test]
fn bounded_history_and_deadlines() {
    let mut a = Archive::default();
    for i in 0..360000 {
        a.record(i * 20, 0, &[[0.1; 3]; 4], "");
    }
    assert_eq!((a.score.len(), a.night.len()), (800, 360));
    assert_eq!(a.night[359].rgb, [[0.1; 3]; 4]);
    let mut d = Desk::default();
    let mut c = conductor::Conductor::new(&[], 1, None);
    c.hand(Hand::Cue(Cue::Sound));
    d.apply(Control::Palette(2), 0, false, false, false)
        .unwrap();
    d.apply(Control::Panel, 1, false, false, false).unwrap();
    d.apply(Control::Strobe(true), 2, false, true, false)
        .unwrap();
    let (held, actions) = d.tick(3, true);
    assert!(held);
    for action in actions {
        c.hand(action);
    }
    assert!(!d.tick(252, true).0);
    d.apply(Control::Sustain, 11000, false, true, false)
        .unwrap();
    assert!(!d.tick(11000, true).0);
    assert!(d.apply(Control::Look(3), 11000, true, true, false).is_err());
    d.apply(Control::Adjust(-5), 11000, true, true, false)
        .unwrap();
    assert_eq!(d.master, 95);
    d.tick(119999, true);
    assert!(d.panel);
    for action in d.tick(120000, true).1 {
        c.hand(action);
    }
    assert!(!d.panel && c.view().remaining_s == 0.);
    for hand in [Hand::Next, Hand::Keep(true), Hand::Auto] {
        c.hand(hand);
        assert_eq!(c.view().cue, Cue::Sound);
    }
}
