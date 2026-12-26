use super::*;
use conductor::{audition_heard, Conductor, PaletteId, LOOKS};
use core_types::{LampKind, LampPlace, SafetyPolicy};
use serde::{Deserialize, Serialize};

const NAMES: [&str; 9] = [
    "漂う",
    "受け渡し",
    "余白",
    "鼓動",
    "満ち引き",
    "掛け合い",
    "入れ替え",
    "全景",
    "せり上がり",
];
const DIFFERENCE: [&str; 3] = ["はっきり違う", "なんとなく違う", "分からない"];
const DARK: [&str; 3] = ["色まで分かる", "点いているのは分かる", "消えて見える"];
const BRIGHT: [&str; 3] = ["暗い", "ちょうどよい", "まぶしい"];

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Poll,
    Compare,
    Replay,
    Earlier,
    Later,
    Answer(u8),
}
#[derive(Serialize)]
pub struct View {
    pub step: usize,
    elapsed: u64,
    comparing: bool,
    pub warning: bool,
    delay: u64,
    next_flash: Option<u64>,
}
#[derive(Clone, Copy)]
pub(super) struct Plan {
    step: usize,
    since: u64,
    revision: u64,
}
impl Plan {
    fn elapsed(self, now: u64) -> u64 {
        now.saturating_sub(self.since)
    }
    pub(super) fn policy(self) -> SafetyPolicy {
        SafetyPolicy {
            brightness_limit: match self.step {
                10 | 11 | 13 => 0.50,
                14 => 0.70,
                _ => 0.30,
            },
            ..SafetyPolicy::default()
        }
    }
}
pub(super) struct Trial {
    plan: Plan,
    comparing: bool,
    warning: bool,
    pub(super) last_input: u64,
    delay: u64,
    answers: [usize; 15],
    counts: [(u64, u64); 9],
    pub(super) master: Number,
}
impl Trial {
    pub(super) fn new(now: u64, master: Number) -> Self {
        Self {
            plan: Plan {
                step: 0,
                since: now,
                revision: 0,
            },
            comparing: false,
            warning: false,
            last_input: now,
            delay: 120,
            answers: [0; 15],
            counts: [(0, 0); 9],
            master,
        }
    }
    fn reset(&mut self, now: u64) {
        self.plan.since = now;
        self.plan.revision += 1;
    }
    pub(super) fn begin(&mut self, now: u64) {
        self.reset(now);
        self.last_input = now;
    }
    pub(super) fn expired(&self, now: u64) -> bool {
        now.saturating_sub(self.last_input) >= 600_000 || self.plan.step == 15
    }
    pub(super) fn current(&mut self, now: u64) -> Plan {
        let elapsed = self.plan.elapsed(now);
        if self.comparing && elapsed >= 8000 {
            self.comparing = false;
            self.reset(now);
        }
        if self.warning && elapsed >= 3000 {
            self.warning = false;
            self.reset(now);
        }
        let mut p = self.plan;
        if self.comparing || self.warning {
            p.step -= 1;
        }
        p
    }
    pub(super) fn record(&mut self, p: Plan, limited: bool) {
        if let Some((n, held)) = self.counts.get_mut(p.step) {
            *n += 1;
            *held += u64::from(limited);
        }
    }
    fn action(&mut self, now: u64, action: Action) -> Result<View, Fault> {
        let step = self.plan.step;
        match action {
            Action::Poll => {}
            _ if self.comparing || self.warning || step >= 15 => return Err(stale()),
            Action::Earlier if step == 9 => self.delay = (self.delay + 40).min(400),
            Action::Later if step == 9 => self.delay = self.delay.saturating_sub(40),
            Action::Compare if (1..9).contains(&step) => {
                self.comparing = true;
                self.reset(now);
            }
            Action::Replay if step != 9 => self.reset(now),
            Action::Answer(a) if a < 3 && (a == 0 || step != 0 && step != 9) => {
                self.answers[step] = a as usize;
                self.plan.step += 1;
                self.warning = self.plan.step == 14;
                self.reset(now);
            }
            _ => return Err(stale()),
        }
        if !matches!(action, Action::Poll) {
            self.last_input = now;
        }
        let elapsed = self.plan.elapsed(now);
        let next_flash = (self.plan.step == 9).then(|| {
            let unix = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            unix + 1000 - elapsed % 1000
        });
        Ok(View {
            step: self.plan.step,
            elapsed,
            comparing: self.comparing,
            warning: self.warning,
            delay: self.delay,
            next_flash,
        })
    }
    fn report(&self) -> String {
        let count = |answer| self.answers[1..9].iter().filter(|&&a| a == answer).count();
        let unsure = (1..9)
            .filter(|&i| self.answers[i] == 2)
            .map(|i| NAMES[i])
            .collect::<Vec<_>>()
            .join("、");
        let detail = if unsure.is_empty() {
            String::new()
        } else {
            format!("({unsure})")
        };
        let mut lines = vec![
            format!(
                "見分け  はっきり {}  なんとなく {}  分からない {}{detail}",
                count(0),
                count(1),
                count(2)
            ),
            format!("遅れ　 灯を {} ミリ秒 早めると合う", self.delay),
            format!(
                "暗さ　 待つ {}　しずか {}",
                DARK[self.answers[10]], DARK[self.answers[11]]
            ),
            format!(
                "上限  30% {}　50% {}　70% {}",
                BRIGHT[self.answers[12]], BRIGHT[self.answers[13]], BRIGHT[self.answers[14]]
            ),
            format!(
                "huebeat {}　見分け（括弧内は点滅制限で止めた割合）",
                env!("TRIAL_REVISION")
            ),
        ];
        for (i, name) in NAMES.iter().enumerate() {
            let (n, held) = self.counts[i];
            let answer = if i == 0 {
                "見るだけ"
            } else {
                DIFFERENCE[self.answers[i]]
            };
            let ratio = if n == 0 {
                "未測定".into()
            } else {
                format!("{:.1}%", 100. * held as f64 / n as f64)
            };
            lines.push(format!("{name}　{answer}（{ratio}）"));
        }
        lines.join("\n")
    }
}
impl Session {
    pub fn start_trial(&self, target: Target, generation: u64) -> Result<Snapshot, Fault> {
        self.begin(target, SessionMode::Trial, None, None, generation)
    }
    pub fn trial_action(&self, id: &str, step: usize, action: Action) -> Result<View, Fault> {
        let mut state = self.state.lock().unwrap();
        if state.snapshot.session_id.as_deref() != Some(id)
            || state.snapshot.mode != Some(SessionMode::Trial)
        {
            return Err(stale());
        }
        let poll = matches!(action, Action::Poll);
        if !poll
            && (state.snapshot.state != SessionState::Running
                || state.snapshot.blackout
                || !state.snapshot.armed)
        {
            return Err(stale());
        }
        let trial = state.trial.as_mut().ok_or_else(stale)?;
        if !poll && trial.plan.step != step {
            return Err(stale());
        }
        trial.action(self.clock.now_ms(), action)
    }
    pub fn trial_report(&self) -> Result<String, Fault> {
        let state = self.state.lock().unwrap();
        if state.snapshot.state != SessionState::Idle
            || state.snapshot.restore.is_some()
            || state.journal_fault
        {
            return Err(stale());
        }
        state
            .trial
            .as_ref()
            .filter(|t| t.plan.step == 15)
            .map(Trial::report)
            .ok_or_else(stale)
    }
}

pub(crate) fn places(lamps: &[OutputLamp]) -> Vec<LampPlace> {
    lamps
        .iter()
        .enumerate()
        .map(|(i, l)| LampPlace {
            lamp: l.id.clone(),
            kind: if l
                .archetype
                .as_deref()
                .is_some_and(|a| a.contains("lightstrip"))
            {
                LampKind::Ribbon
            } else {
                LampKind::Bulb
            },
            x: l.position.map_or_else(
                || {
                    if lamps.len() == 1 {
                        0.
                    } else {
                        2. * i as f32 / (lamps.len() - 1) as f32 - 1.
                    }
                },
                |p| p[0],
            ),
        })
        .collect()
}
#[derive(Default)]
pub(super) struct AuditionRenderer {
    pub(super) plan: Option<Plan>,
    playing: Option<(u64, Conductor, u64, LightFrame)>,
}
impl AuditionRenderer {
    fn frame(&mut self, now: u64, lamps: &[OutputLamp]) -> LightFrame {
        let p = self.plan.unwrap();
        let elapsed = p.elapsed(now);
        if p.step == 9 {
            return lamp_frame(
                lamps,
                if elapsed >= 1000 && elapsed % 1000 < 180 {
                    [1., 0.62, 0.30]
                } else {
                    [0.; 3]
                },
                None,
            );
        }
        if self.playing.as_ref().map(|s| s.0) != Some(p.revision) {
            let mut c = Conductor::new(&places(lamps), 7, None);
            let (look, level) = match p.step {
                0..=8 => (p.step, 0.56),
                10 => (0, 0.07),
                11 => (0, 0.11),
                _ => (7, 1.),
            };
            c.audition(LOOKS[look], level, PaletteId::Embers);
            self.playing = Some((p.revision, c, 0, LightFrame::default()));
        }
        let (_, c, next, frame) = self.playing.as_mut().unwrap();
        // Catch up on 20 ms boundaries even if the sink skipped a submission.
        while *next <= elapsed {
            let light = c.step(&audition_heard(*next), *next);
            *next += 20;
            if *next > elapsed {
                frame.channels.clear();
                for (lamp, rgb) in lamps.iter().zip(light) {
                    for &channel_id in &lamp.channels {
                        frame.channels.push(LightChannel {
                            lamp_id: lamp.id.clone(),
                            channel_id,
                            rgb: rgb.map(|x| x as f32),
                        })
                    }
                }
            }
        }
        frame.clone()
    }
}
impl ShowRenderer for AuditionRenderer {
    fn render(
        &mut self,
        now: u64,
        _: &Snapshot,
        _: &ShowSettings,
        lamps: &[OutputLamp],
        _: &BeatUpdate,
        _: &SafetyPolicy,
    ) -> LightFrame {
        self.frame(now, lamps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn audition_contract_before_and_after_governor() {
        let lamps: Vec<_> = [0., -0.8, 0.2, 0.8]
            .into_iter()
            .enumerate()
            .map(|(i, x)| OutputLamp {
                id: i.to_string(),
                name: String::new(),
                archetype: (i == 0).then(|| "hue_lightstrip_plus".into()),
                channels: vec![i as u8],
                position: Some([x, 0., 0.]),
            })
            .collect();
        let mut expected = include_str!("../../../../crates/conductor/expected-audition.csv")
            .lines()
            .skip(1);
        for step in [0, 2, 4, 1, 6, 3, 5, 7, 8] {
            let p = Plan {
                step,
                since: 0,
                revision: 0,
            };
            let mut r = AuditionRenderer {
                plan: Some(p),
                ..Default::default()
            };
            let mut governor = effects::OutputGovernor::default();
            let mut limited = 0;
            for line in include_str!("../../../../crates/conductor/audition-heard.csv")
                .lines()
                .skip(1)
            {
                let a: Vec<f64> = line.split(',').map(|v| v.parse().unwrap()).collect();
                let now = a[0] as u64;
                let h = audition_heard(now);
                let g = h.grid.unwrap();
                assert_eq!(
                    &a[1..],
                    &[
                        h.low as f64,
                        h.mid as f64,
                        h.high as f64,
                        h.loud as f64,
                        h.signal as u8 as f64,
                        g.period_ms,
                        g.anchor_ms,
                        g.downbeat.unwrap() as f64,
                        0.95
                    ]
                );
                let raw = r.frame(now, &lamps);
                let output = governor.apply(now, &p.policy(), FrameMode::Standard, raw.clone());
                governor.finish_submission(true);
                let held = output.general_limited || output.red_limited;
                if held {
                    limited += 1;
                }
                if now % 100 == 0 {
                    let mut row = expected.next().unwrap().split(',');
                    assert_eq!(
                        row.next().unwrap(),
                        format!("{:?}", LOOKS[step]).to_lowercase()
                    );
                    assert_eq!(row.next().unwrap(), now.to_string());
                    for (i, x) in row.enumerate() {
                        let x: f32 = x.parse().unwrap();
                        assert!(
                            (raw.channels[i / 3].rgb[i % 3] - x).abs() < 0.01,
                            "{step} {now} {i}"
                        );
                        if !held {
                            assert!(
                                (output.frame.channels[i / 3].rgb[i % 3] - x * 0.30).abs() < 0.01
                            );
                        }
                    }
                }
            }
            println!("{}: {limited}/1000", NAMES[step]);
        }
        assert!(expected.next().is_none());
    }
    #[test]
    fn layout_and_sync() {
        let lamps: Vec<_> = (0..3)
            .map(|i| OutputLamp {
                id: i.to_string(),
                name: String::new(),
                archetype: None,
                channels: vec![2 * i, 2 * i + 1],
                position: None,
            })
            .collect();
        assert_eq!(
            places(&lamps).iter().map(|p| p.x).collect::<Vec<_>>(),
            [-1., 0., 1.]
        );
        let mut t = Trial::new(0, 1.into());
        let mut r = AuditionRenderer {
            plan: Some(t.plan),
            ..Default::default()
        };
        for pair in r.frame(0, &lamps).channels.chunks(2) {
            assert_eq!(pair[0].rgb, pair[1].rgb);
        }
        t.plan.step = 9;
        r.plan = Some(t.plan);
        for now in [999, 1000, 1179, 1180, 1999, 2000] {
            let rgb = if matches!(now, 1000 | 1179 | 2000) {
                [1., 0.62, 0.30]
            } else {
                [0.; 3]
            };
            assert!(r.frame(now, &lamps).channels.iter().all(|c| c.rgb == rgb));
        }
        for _ in 0..12 {
            t.action(1, Action::Earlier).unwrap();
        }
        assert_eq!(t.delay, 400);
        for _ in 0..12 {
            t.action(2, Action::Later).unwrap();
        }
        assert_eq!(t.delay, 0);
        t.plan.step = 2;
        t.action(3, Action::Compare).unwrap();
        assert_eq!(t.current(8002).step, 1);
        assert_eq!(t.current(8003).step, 2);
        t.plan.step = 13;
        t.action(9000, Action::Answer(1)).unwrap();
        assert_eq!(t.current(11999).policy().brightness_limit, 0.5);
        assert_eq!(t.current(12000).policy().brightness_limit, 0.7);
        assert!(!t.expired(608999));
        assert!(t.expired(609000));
    }
}
