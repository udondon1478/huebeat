use core_types::{AnalysisFrame, BandBeatEvent, BeatUpdate};
use tokio::sync::mpsc;

struct Packet {
    bpm: Option<f32>,
    intensity: Option<f32>,
    beats: Vec<BandBeatEvent>,
    genre: Option<String>,
    palette: Option<String>,
}

#[derive(Default)]
pub struct Output {
    target: Option<String>,
    packets: Option<mpsc::Sender<Packet>>,
    next_update: u64,
    genre: Option<String>,
    palette: Option<String>,
}

impl Output {
    pub fn update(
        &mut self,
        target: Option<&str>,
        now: u64,
        beat: &BeatUpdate,
        analysis: Option<&AnalysisFrame>,
        genre: Option<&str>,
        palette: Option<&str>,
    ) {
        if self.target.as_deref() != target {
            self.target = target.map(str::to_owned);
            self.packets = target.map(connect);
            self.next_update = 0;
        }
        let Some(packets) = &self.packets else { return };
        let periodic = now >= self.next_update;
        let genre_changed = self.genre.as_deref() != genre;
        let palette_changed = self.palette.as_deref() != palette;
        if !periodic && beat.band_hits.is_empty() && !genre_changed && !palette_changed {
            return;
        }
        let packet = Packet {
            bpm: if periodic { beat.grid.bpm } else { None },
            intensity: if periodic {
                analysis.map(|frame| frame.intensity)
            } else {
                None
            },
            beats: beat.band_hits.clone(),
            genre: if genre_changed {
                genre.map(str::to_owned)
            } else {
                None
            },
            palette: if palette_changed {
                palette.map(str::to_owned)
            } else {
                None
            },
        };
        if packets.try_send(packet).is_ok() {
            if periodic {
                self.next_update = now.saturating_add(250);
            }
            self.genre = genre.map(str::to_owned);
            self.palette = palette.map(str::to_owned);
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
            if let Some(bpm) = packet.bpm {
                let _ = sender.send_bpm(bpm);
            }
            if let Some(intensity) = packet.intensity {
                let _ = sender.send_intensity(intensity);
            }
            if let Some(genre) = packet.genre {
                let _ = sender.send_genre(&genre);
            }
            if let Some(palette_id) = packet.palette {
                if let Some(genre) = core_types::Genre::ALL
                    .iter()
                    .find(|genre| genre.as_str() == palette_id)
                {
                    let _ = sender.send_palette(&palette::default_palette(*genre));
                }
            }
            for beat in packet.beats {
                let _ = sender.send_beat(beat.band, beat.strength);
            }
        }
    });
    send
}
