use super::*;
use std::fs;

#[test]
fn four_and_ten_hours_keep_early_peaks_and_exact_state() {
    for hours in [4, 10] {
        let mut r = Review::default();
        let mut v = conductor::Conductor::new(&[], 1, None).view();
        v.open = true;
        v.cued = true;
        let mut band = desk::Archive::default();
        band.start = 7800;
        for ms in (300..hours * 3600000).step_by(500) {
            r.capture(
                ms,
                0,
                conductor::Changes {
                    hit: true,
                    peak: ms % 60000 == 300,
                    ..Default::default()
                },
            );
            let flow = if ms % 60000 < 1000 {
                Kind::Peak
            } else {
                Kind::Drive
            };
            v.look = if flow == Kind::Peak {
                LookId::Full
            } else {
                LookId::Heart
            };
            r.observe(ms, 0, flow, v);
            band.record(ms + 7800, 0, &[[0.; 3]], run::flow(flow));
        }
        assert_eq!(r.events.iter().map(VecDeque::len).sum::<usize>(), LIMIT);
        assert_eq!(r.events[2].len() as u64, hours * 60);
        assert_eq!(r.moment(300).unwrap().nearest, Some((300, Event::Peak)));
        assert_eq!(r.moment(60299).unwrap().look, "Heart");
        assert_eq!(r.moment(60300).unwrap().flow, "山場");
        let first = band.night.front().unwrap().at_ms;
        assert_eq!(first - 7800, 300);
    }
}

#[test]
fn ordinary_cues_do_not_mask_an_unsent_strike() {
    let mut r = Review::default();
    let mut v = conductor::Conductor::new(&[], 1, None).view();
    v.open = true;
    v.cued = true;
    r.observe(10, 0, Kind::Drive, v);
    assert_eq!(r.moment(10).unwrap().nearest, None);
    r.capture(
        510,
        0,
        conductor::Changes {
            hit: true,
            ..Default::default()
        },
    );
    r.observe(1010, 0, Kind::Drive, v);
    assert_eq!(r.moment(1010).unwrap().nearest, Some((510, Event::Hit)));
    r.observe(30511, 0, Kind::Drive, v);
    assert_eq!(r.moment(30510).unwrap().nearest, Some((510, Event::Hit)));
    assert_eq!(r.moment(30511).unwrap().nearest, None);
}

#[test]
fn reconnect_gap_and_nearest_future_event_do_not_change_selected_scene() {
    let mut r = Review::default();
    let mut v = conductor::Conductor::new(&[], 1, None).view();
    v.palette = PaletteId::Ice;
    r.observe(500, 0, Kind::Build, v);
    v.palette = PaletteId::Dusk;
    r.capture(
        600,
        0,
        conductor::Changes {
            palette: true,
            ..Default::default()
        },
    );
    r.observe(600, 0, Kind::Build, v);
    r.observe(5000, 1, Kind::Peak, v);
    let n = r.moment(590).unwrap();
    assert_eq!(n.nearest, Some((600, Event::Palette)));
    assert_eq!(n.palette, "Ice");
    assert!(r.moment(499).is_none() && r.moment(700).is_none());
}

#[test]
fn stopped_recording_notes_survive_reopen_and_failed_replace() {
    let dir = std::env::temp_dir().join(format!("huebeat-notes-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let csv = dir.join("8-9.csv");
    let notes = csv.with_extension("notes.csv");
    fs::write(&csv, "ms,flow\n20,Quiet\n").unwrap();
    let mut r = Review::default();
    r.path.set(csv.clone()).unwrap();
    let v = conductor::Conductor::new(&[], 1, None).view();
    r.capture(
        30000,
        0,
        conductor::Changes {
            peak: true,
            ..Default::default()
        },
    );
    r.observe(30000, 0, Kind::Peak, v);
    let mut n = r.moment(30000).unwrap();
    r.toggle(&mut n, Choice::Good).unwrap();
    let saved = fs::read_to_string(&notes).unwrap();
    assert_eq!(
        saved.lines().nth(1).unwrap(),
        format!(
            "30000,Good,Peak,{:?},{:?},s000,30000,Peak,{}",
            v.look,
            v.palette,
            env!("CARGO_PKG_VERSION")
        )
    );
    fs::rename(&notes, dir.join("previous")).unwrap();
    fs::create_dir(&notes).unwrap();
    assert!(r.toggle(&mut n, Choice::Different).is_err());
    assert_eq!(r.moment(30000).unwrap().choice, Some(Choice::Good));
    fs::remove_dir(&notes).unwrap();
    fs::rename(dir.join("previous"), &notes).unwrap();
    let mut n = r.moment(30000).unwrap();
    r.toggle(&mut n, Choice::Good).unwrap();
    assert_eq!(fs::read_to_string(&notes).unwrap().lines().count(), 1);
    r.toggle(&mut n, Choice::Different).unwrap();
    drop(r);
    super::super::run::prune(&dir, &dir.join("10-1.csv"), 64, 128 * 1024 * 1024).unwrap();
    assert!(fs::read_to_string(&notes)
        .unwrap()
        .contains("30000,Different,"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn one_pull_with_duration_and_style_at_cursor() {
    let mut r = Review::default();
    let mut v = conductor::Conductor::new(&[], 7, None).view();
    v.style = conductor::Style {
        color: true,
        duck: conductor::Duck::Both,
        looks: false,
    };
    r.capture(
        100,
        0,
        conductor::Changes {
            pull: true,
            ..Default::default()
        },
    );
    r.observe(100, 0, Kind::Drive, v);
    r.observe(200, 0, Kind::Drive, v);
    r.capture(
        600,
        0,
        conductor::Changes {
            release: true,
            ..Default::default()
        },
    );
    v.style.looks = true;
    r.observe(600, 0, Kind::Drive, v);
    assert_eq!(r.events[1].len(), 1);
    let m = r.moment(200).unwrap();
    assert_eq!(m.nearest, Some((100, Event::Pull(500))));
    assert_eq!(m.style.to_string(), "s130");
}
