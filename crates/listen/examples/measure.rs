#[cfg(windows)]
mod win {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
    };
    pub fn usage() -> (f64, u64) {
        let mut mem = PROCESS_MEMORY_COUNTERS::default();
        let mut times = [FILETIME::default(); 4];
        // SAFETY: current-process pseudo handle, four distinct writable output slots.
        unsafe {
            let h = GetCurrentProcess();
            assert_ne!(
                0,
                GetProcessTimes(
                    h,
                    &mut times[0],
                    &mut times[1],
                    &mut times[2],
                    &mut times[3]
                )
            );
            assert_ne!(
                0,
                K32GetProcessMemoryInfo(
                    h,
                    &mut mem,
                    std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32
                )
            );
        }
        let t = times[2..]
            .iter()
            .map(|v| v.dwLowDateTime as u64 + ((v.dwHighDateTime as u64) << 32))
            .sum::<u64>();
        (t as f64 / 10000., mem.PagefileUsage as u64 / 1024)
    }
}
#[cfg(not(windows))]
fn main() {}
#[cfg(windows)]
fn main() {
    use listen::{Error, Final0, Listener, Model, Neural, Output};
    use std::{
        path::Path,
        time::{Duration, Instant},
    };
    use win::usage;
    struct Replay(Output);
    impl Model for Replay {
        fn predict(&mut self, _: &[f32]) -> Result<Output, Error> {
            Ok(self.0)
        }
    }
    let args: Vec<_> = std::env::args().collect();
    let dir = Path::new(&args[1]);
    let load = || Final0::load(dir).unwrap();
    let data = std::fs::read(dir.join("real/house1.mel")).unwrap();
    let mel: Vec<_> = data
        .chunks_exact(524)
        .take(300)
        .flat_map(|x| {
            x[..512]
                .chunks_exact(4)
                .map(|v| f32::from_le_bytes(v.try_into().unwrap()))
        })
        .collect();
    let mut model = load();
    let y = model.predict(&mel).unwrap();
    let mode = args[2].as_str();
    if mode == "cpu" {
        let before = usage().0;
        let t = Instant::now();
        for _ in 0..20 {
            std::hint::black_box(model.predict(&mel).unwrap());
        }
        println!(
            "cpu_ms/window {:.3} wall {:.3}",
            (usage().0 - before) / 20.,
            t.elapsed().as_secs_f64() * 50.
        );
        return;
    }
    let pcm = std::fs::read(dir.join("clips/house1.f32")).unwrap();
    let pcm: Vec<_> = pcm
        .chunks_exact(4)
        .take(48000 * 30)
        .map(|x| f32::from_le_bytes(x.try_into().unwrap()))
        .collect();
    if mode == "load" {
        let go = std::sync::atomic::AtomicBool::new(true);
        std::thread::scope(|s| {
            for _ in 0..9 {
                s.spawn(|| {
                    let mut m = load();
                    while go.load(std::sync::atomic::Ordering::Relaxed) {
                        m.predict(&mel).unwrap();
                    }
                });
            }
            let mut l = Listener::new(48000, 1, 0, Neural::live(model).unwrap()).unwrap();
            let t = Instant::now();
            let _audio = listen::AudioThread::register().unwrap();
            let mut calls = 0;
            let mut missed = 0;
            let mut pushes = Vec::with_capacity(1500);
            let start_cpu = usage().0;
            let mut count = 0;
            for (i, x) in pcm.chunks_exact(960).enumerate() {
                let mut conf = 0.;
                let begin = Instant::now();
                l.push(x, |h| {
                    count += 1;
                    conf = h.grid.map_or(0., |g| g.confidence)
                })
                .unwrap();
                pushes.push(begin.elapsed().as_micros());
                let st = l.source().stats();
                if st.calls != calls {
                    println!("{} {st:?} conf {conf}", i * 20);
                    calls = st.calls;
                }
                let deadline = Duration::from_millis((i as u64 + 1) * 20);
                if t.elapsed() > deadline {
                    missed += 1
                }
                std::thread::sleep(deadline.saturating_sub(t.elapsed()));
            }
            go.store(false, std::sync::atomic::Ordering::Relaxed);
            pushes.sort_unstable();
            println!(
                "heard {count} missed {missed} push p99 {}us max {}us cpu cores {:.2}",
                pushes[1485],
                pushes[1499],
                (usage().0 - start_cpu) / 30000.
            );
            assert_eq!(count, 1500);
        });
        return;
    }
    let mut l = Listener::new(48000, 1, 0, Neural::offline(Replay(y))).unwrap();
    let mut us = Vec::with_capacity(720000);
    let t = Instant::now();
    for i in 0..720000 {
        let j = i % 1500 * 960;
        let begin = Instant::now();
        l.push(&pcm[j..j + 960], |h| {
            std::hint::black_box(h);
        })
        .unwrap();
        us.push(begin.elapsed().as_micros());
        if (i + 1) % 90000 == 0 {
            println!("{} min commit KiB {}", (i + 1) / 3000, usage().1)
        }
    }
    us.sort_unstable();
    println!(
        "4h in {:.2}s mean {:.2}us p99 {}us max {}us",
        t.elapsed().as_secs_f64(),
        us.iter().sum::<u128>() as f64 / 720000.,
        us[712800],
        us[719999]
    );
}
