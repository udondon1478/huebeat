//! OSC stays outbound only. DNS and UDP never block the lighting loop.
use core_types::{linear_to_srgb8, Band, Heard, Palette};
use tokio::sync::mpsc;

struct Packet {
    periodic: bool,
    bpm: Option<f32>,
    intensity: f32,
    beat: Option<(Band, f32)>,
    flow: Option<String>,
    palette: Option<Palette>,
}

pub struct Output {
    queue: mpsc::Sender<Packet>,
    next_update: u64,
    cycle: Option<u64>,
    flow: Option<conductor::Kind>,
    palette: Option<conductor::PaletteId>,
}

impl Output {
    pub fn new(target: &str) -> Self {
        hue_client::diag::record("OSC /hue2/genre retired; sending flow instead".into());
        tracing::warn!("OSC /hue2/genre now reports musical flow, not genre");
        Self {
            queue: connect(target),
            next_update: 0,
            cycle: None,
            flow: None,
            palette: None,
        }
    }

    pub fn update(
        &mut self,
        now: u64,
        h: &Heard,
        v: &conductor::ConductorView,
        sent: &guard::Light,
    ) {
        let periodic = now >= self.next_update;
        let cycle = (v.src == conductor::Source::Grid).then(|| v.k.floor() as u64);
        let pulse = cycle.is_some() && self.cycle.is_some() && cycle != self.cycle;
        let changed = self.palette != Some(v.palette);
        let flow_changed = self.flow != Some(v.kind);
        if !pulse && !periodic && !changed && !flow_changed {
            self.cycle = cycle;
            return;
        }
        let packet = Packet {
            periodic,
            bpm: h
                .grid
                .filter(|g| g.period_ms > 0.)
                .map(|g| (60000. / g.period_ms) as f32),
            intensity: if h.signal {
                ((h.loud + 60.) / 60.).clamp(0., 1.)
            } else {
                0.
            },
            beat: pulse.then(|| {
                let band = if h.low >= h.mid && h.low >= h.high {
                    Band::Low
                } else if h.high >= h.mid {
                    Band::High
                } else {
                    Band::LowMid
                };
                (band, v.confidence.clamp(0., 1.))
            }),
            flow: flow_changed.then(|| format!("{:?}", v.kind)),
            palette: changed.then(|| Palette {
                name: format!("{:?}", v.palette),
                colors: sent
                    .iter()
                    .map(|c| linear_to_srgb8(c.map(|x| x as f32)))
                    .collect(),
            }),
        };
        if self.queue.try_send(packet).is_ok() {
            if periodic {
                self.next_update = now.saturating_add(250);
            }
            self.cycle = cycle;
            self.flow = Some(v.kind);
            self.palette = Some(v.palette);
        }
    }
}

fn connect(target: &str) -> mpsc::Sender<Packet> {
    let (send, mut receive) = mpsc::channel::<Packet>(8);
    let target = target.to_owned();
    tokio::spawn(async move {
        let resolved = tokio::net::lookup_host(&target)
            .await
            .ok()
            .and_then(|mut addresses| addresses.find(|address| address.is_ipv4()));
        let Some(resolved) = resolved else { return };
        let Ok(sender) = osc_io::OscSender::new(&resolved.to_string()) else {
            return;
        };
        while let Some(packet) = receive.recv().await {
            if packet.periodic {
                if let Some(bpm) = packet.bpm {
                    let _ = sender.send_bpm(bpm);
                }
                let _ = sender.send_intensity(packet.intensity);
            }
            if let Some(flow) = packet.flow {
                let _ = sender.send_genre(&flow);
            }
            if let Some(palette) = packet.palette {
                let _ = sender.send_palette(&palette);
            }
            if let Some((band, strength)) = packet.beat {
                let _ = sender.send_beat(band, strength);
            }
        }
    });
    send
}

#[tokio::test]
async fn v2_updates_reach_all_five_legacy_addresses() {
    let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut output = Output::new(&socket.local_addr().unwrap().to_string());
    let h = conductor::audition_heard(0);
    let mut view = conductor::Conductor::new(&[], 7, None).view();
    view.src = conductor::Source::Grid;
    view.confidence = 0.83;
    let dark = vec![[0.; 3]];
    output.update(0, &h, &view, &dark);
    view.k += 1.;
    let h = Heard { grid: None, ..h };
    output.update(20, &h, &view, &dark);
    for address in ["bpm", "intensity", "genre", "palette", "beat"] {
        let mut buf = [0; 512];
        let n = tokio::time::timeout(std::time::Duration::from_secs(2), socket.recv(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert!(buf[..n].starts_with(format!("/hue2/{address}\0").as_bytes()));
        if address == "beat" {
            assert_eq!(&buf[n - 4..n], &0.83f32.to_be_bytes());
        }
        if address == "palette" {
            assert!(buf[..n].windows(7).any(|x| x == b"#000000"));
        }
    }
    view.src = conductor::Source::Sound;
    view.k += 1.;
    output.update(40, &h, &view, &dark);
    let mut buf = [0; 512];
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), socket.recv(&mut buf))
            .await
            .is_err()
    );
}
