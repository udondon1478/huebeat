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
                .unwrap_or(250);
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

pub(crate) fn canonical_scene_id(id: &str) -> &str {
    match id {
        "sim" | "calm" => Preset::Calm.id(),
        "floor-kick" => Preset::FloorKick.id(),
        "sweep" => Preset::Sweep.id(),
        "split" => Preset::Split.id(),
        "unison" => Preset::Unison.id(),
        "full" => Preset::Full.id(),
        _ => id,
    }
}

pub fn scenes() -> Vec<Scene> {
    Preset::ALL
        .into_iter()
        .map(|scene| {
            let (name, effect, low, high, decay, chase, period) = match scene {
                Preset::Calm => ("しずか", Effect::Breathe, 0.16, 0.42, 1400, 0, 4),
                Preset::FloorKick => ("床でキック", Effect::Pulse, 0.05, 1.0, 330, 0, 1),
                Preset::Sweep => ("左から右", Effect::Chase, 0.05, 1.0, 300, 0, 1),
                Preset::Split => ("高さで分担", Effect::Split, 0.08, 0.95, 260, 80, 1),
                Preset::Sparse => ("まばら", Effect::Pulse, 0.03, 0.9, 420, 0, 1),
                Preset::Unison => ("いっせい", Effect::Pulse, 0.04, 1.0, 240, 0, 1),
                Preset::Afterglow => ("余韻", Effect::Wash, 0.12, 0.8, 1100, 0, 2),
                Preset::Full => ("全開", Effect::Build, 0.35, 1.0, 380, 60, 1),
            };
            Scene {
                id: scene.id().into(),
                name: name.into(),
                effect,
                palette_id: scene.default_genre().as_str().into(),
                strength: 1.into(),
                period_beats: period.into(),
                group: if scene == Preset::FloorKick {
                    Group::Lowest { count: 2.into() }
                } else {
                    Group::All
                },
                crossfade_ms: 250.into(),
                builtin: true,
                brightness_min: crate::session::number(low),
                brightness_max: crate::session::number(high),
                fade_ms: decay.into(),
                chase_ms: (!matches!(scene, Preset::Sweep | Preset::Afterglow))
                    .then(|| chase.into()),
                probability: if scene == Preset::Sparse {
                    crate::session::number(0.38)
                } else {
                    1.into()
                },
                bands: match scene {
                    Preset::Split | Preset::Full => {
                        vec![Band::Low, Band::LowMid, Band::HighMid, Band::High]
                    }
                    _ => vec![Band::Low],
                },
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
    output_selected: bool,
) -> Result<Vec<ScenePreview>, Fault> {
    if area.is_none() && output_selected {
        return Ok(Vec::new());
    }
    let mut lamps: Vec<_> = area.map_or_else(super::sim::lamps, |area| {
        area.lamps
            .iter()
            .map(|lamp| OutputLamp {
                id: lamp.id.clone(),
                name: lamp.name.clone(),
                archetype: lamp.archetype.clone(),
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
    });
    let coordinate =
        |lamp: &OutputLamp, axis: usize| lamp.position.map_or(0.0, |point| point[axis]);
    lamps.sort_by(|a, b| {
        coordinate(b, 2)
            .total_cmp(&coordinate(a, 2))
            .then_with(|| coordinate(a, 0).total_cmp(&coordinate(b, 0)))
            .then_with(|| a.id.cmp(&b.id))
    });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_uses_selected_lamps_in_ceiling_then_left_order() {
        let settings = crate::settings::defaults().settings;
        let mut area = crate::session::wire_area(
            &core_types::OutputTarget::Sim,
            crate::adapters::sim::lamps(),
        );
        let args = || ScenePreviewsArgs {
            scene_ids: vec!["floor_kick".into()],
            color: ColorChoice::Scene,
        };
        assert!(previews(args(), &settings, None, true).unwrap().is_empty());
        assert_eq!(
            previews(args(), &settings, None, false).unwrap()[0].steps[0]
                .lamps
                .len(),
            4
        );
        area.lamps.remove(3);
        let preview = previews(args(), &settings, Some(&area), true)
            .unwrap()
            .remove(0);
        for step in &preview.steps {
            assert_eq!(
                step.lamps
                    .iter()
                    .map(|lamp| lamp.lamp_id.as_str())
                    .collect::<Vec<_>>(),
                ["sim-3", "sim-1", "sim-2"]
            );
        }
        let full = crate::session::wire_area(
            &core_types::OutputTarget::Sim,
            crate::adapters::sim::lamps(),
        );
        let score = previews(args(), &settings, Some(&full), true)
            .unwrap()
            .remove(0);
        assert_eq!(
            score.steps[0]
                .lamps
                .iter()
                .map(|lamp| lamp.lamp_id.as_str())
                .collect::<Vec<_>>(),
            ["sim-3", "sim-4", "sim-1", "sim-2"]
        );
        let peak = |index: usize| {
            score
                .steps
                .iter()
                .map(|step| {
                    step.lamps[index].channels[0]
                        .rgb
                        .iter()
                        .map(|component| component.as_u64().unwrap())
                        .sum::<u64>()
                })
                .max()
                .unwrap()
        };
        assert!(peak(0) < peak(2) && peak(1) < peak(3));
    }
}
