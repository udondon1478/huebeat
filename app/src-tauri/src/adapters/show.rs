use core_types::{BeatUpdate, Genre, LightFrame, OutputLamp, SafetyPolicy};
use effects::{Scene as Preset, ShowEngine};

use crate::{
    ipc::types::*,
    session::{fault, ShowRenderer},
};

#[derive(Default)]
pub struct Renderer {
    engine: Option<ShowEngine>,
    color: Option<core_types::Palette>,
    layout: Vec<OutputLamp>,
}

impl ShowRenderer for Renderer {
    fn render(
        &mut self,
        now: u64,
        snapshot: &Snapshot,
        show: &ShowSettings,
        lamps: &[OutputLamp],
        beat: &BeatUpdate,
        policy: &SafetyPolicy,
    ) -> LightFrame {
        let scene = snapshot
            .active_scene_id
            .as_deref()
            .and_then(preset)
            .unwrap_or(Preset::Calm);
        if self.engine.is_none() || self.layout != lamps {
            self.layout = lamps.to_vec();
            self.engine = Some(ShowEngine::new(lamps, scene, palette::default_palette));
        }
        let engine = self.engine.as_mut().expect("configured renderer");
        if engine.active() != scene {
            let fade = show
                .scenes
                .iter()
                .find(|value| value.id == scene.id())
                .and_then(|value| value.crossfade_ms.as_u64())
                .unwrap_or(300);
            engine.cue(scene, effects::CueWhen::Now, now, fade);
        }
        self.color = color_for(show, scene, &snapshot.color, snapshot.genre_id.as_deref());
        engine.set_color(self.color.clone());
        engine.ingest(beat, now, policy);
        engine.render_for_output(now, policy)
    }

    fn transition_until_ms(&self) -> Option<u64> {
        self.engine
            .as_ref()
            .and_then(ShowEngine::transition_until_ms)
    }
}

pub fn preset(id: &str) -> Option<Preset> {
    Preset::ALL.into_iter().find(|scene| scene.id() == id)
}

pub fn scenes() -> Vec<Scene> {
    Preset::ALL
        .into_iter()
        .map(|scene| {
            let (name, effect) = match scene {
                Preset::Calm => ("Calm", Effect::Wash),
                Preset::FloorKick => ("Floor Kick", Effect::Pulse),
                Preset::Sweep => ("Sweep", Effect::Chase),
                Preset::Split => ("Split", Effect::Split),
                Preset::Sparse => ("Sparse", Effect::Pulse),
                Preset::Unison => ("Unison", Effect::Pulse),
                Preset::Afterglow => ("Afterglow", Effect::Breathe),
                Preset::Full => ("Full", Effect::Build),
            };
            Scene {
                id: scene.id().into(),
                name: name.into(),
                effect,
                palette_id: scene.default_genre().as_str().into(),
                strength: 1.into(),
                period_beats: 4.into(),
                group: Group::All,
                crossfade_ms: 300.into(),
                builtin: true,
                brightness_min: 0.into(),
                brightness_max: 1.into(),
                fade_ms: 300.into(),
                chase_ms: 0.into(),
                probability: 1.into(),
                bands: vec![Band::Low],
            }
        })
        .collect()
}

pub fn palettes() -> Vec<Palette> {
    Genre::ALL
        .iter()
        .copied()
        .filter_map(|genre| {
            let value = palette::default_palette(genre);
            let colors = value
                .colors
                .into_iter()
                .map(|color| [color.r.into(), color.g.into(), color.b.into()])
                .collect::<Vec<_>>()
                .try_into()
                .ok()?;
            Some(Palette {
                id: genre.as_str().into(),
                name: value.name,
                colors,
            })
        })
        .collect()
}

pub(crate) fn color_for(
    show: &ShowSettings,
    scene: Preset,
    choice: &ColorChoice,
    genre: Option<&str>,
) -> Option<core_types::Palette> {
    let id = palette_id(show, scene, choice, genre)?;
    let source = show.palettes.iter().find(|palette| palette.id == id);
    if let Some(source) = source {
        let colors = source
            .colors
            .iter()
            .map(|rgb| {
                let [r, g, b] = rgb.each_ref().map(|value| value.as_f64().unwrap() as u8);
                core_types::Color::new(r, g, b)
            })
            .collect();
        return Some(core_types::Palette {
            name: source.name.clone(),
            colors,
        });
    }
    Genre::ALL
        .iter()
        .find(|genre| genre.as_str() == id)
        .copied()
        .map(palette::default_palette)
}

pub(crate) fn palette_id<'a>(
    show: &'a ShowSettings,
    scene: Preset,
    choice: &'a ColorChoice,
    genre: Option<&'a str>,
) -> Option<&'a str> {
    match choice {
        ColorChoice::Scene => show
            .scenes
            .iter()
            .find(|entry| entry.id == scene.id())
            .map(|entry| entry.palette_id.as_str())
            .or_else(|| Some(scene.default_genre().as_str())),
        ColorChoice::Genre => genre,
        ColorChoice::Fixed { palette_id } => Some(palette_id.as_str()),
    }
}

pub fn previews(
    args: ScenePreviewsArgs,
    settings: &PublicSettings,
    area: Option<&Area>,
) -> Result<Vec<ScenePreview>, Fault> {
    let lamps: Vec<_> = area.filter(|area| !area.lamps.is_empty()).map_or_else(
        || {
            (0..4)
                .map(|channel| OutputLamp {
                    id: format!("preview-{channel}"),
                    name: format!("Lamp {}", channel + 1),
                    channels: vec![channel],
                    position: Some([channel as f32 / 1.5 - 1.0, 0.0, 0.0]),
                })
                .collect()
        },
        |area| {
            area.lamps
                .iter()
                .map(|lamp| OutputLamp {
                    id: lamp.id.clone(),
                    name: lamp.name.clone(),
                    channels: lamp
                        .channels
                        .iter()
                        .map(|channel| channel.as_f64().unwrap() as u8)
                        .collect(),
                    position: lamp
                        .position
                        .as_ref()
                        .map(|position| position.each_ref().map(crate::session::float)),
                })
                .collect()
        },
    );
    let policy = crate::settings::safety_policy(&settings.output);
    args.scene_ids
        .into_iter()
        .map(|id| {
            let scene = preset(&id).ok_or_else(|| {
                fault(
                    FaultCode::PreviewFailed,
                    FaultSource::Scene,
                    "Scene does not exist",
                )
            })?;
            let selected = color_for(&settings.show, scene, &args.color, None)
                .unwrap_or_else(|| palette::default_palette(scene.default_genre()));
            let score = effects::scene_score(&lamps, scene, selected, 120.0, &policy);
            let steps = score
                .into_iter()
                .enumerate()
                .map(|(step, frame)| {
                    let lamps = lamps
                        .iter()
                        .map(|lamp| LampFrame {
                            lamp_id: lamp.id.clone(),
                            channels: frame
                                .channels
                                .iter()
                                .filter(|channel| channel.lamp_id == lamp.id)
                                .map(|channel| {
                                    let rgb = core_types::linear_to_srgb8(channel.rgb);
                                    LampFrameChannelsItem {
                                        channel_id: channel.channel_id.into(),
                                        rgb: [rgb.r.into(), rgb.g.into(), rgb.b.into()],
                                    }
                                })
                                .collect(),
                            delivery: Delivery::Simulated,
                            last_sent_at_ms: None,
                        })
                        .collect();
                    ScenePreviewStepsItem {
                        step: step.into(),
                        lamps,
                    }
                })
                .collect();
            Ok(ScenePreview {
                scene_id: id,
                steps,
            })
        })
        .collect()
}
