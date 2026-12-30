//! The text of `quilha profile`.

use quilha_engine::render::{Resolution, Upscaler};
use quilha_engine::{Profile, Times};

use crate::{CliError, print};

pub fn report(profile: &Profile, as_json: bool) -> Result<(), CliError> {
    if profile.total.gpu.is_none() {
        tracing::warn!("this GPU cannot measure time, only the CPU times are known");
    }
    let text = if as_json {
        serde_json::to_string_pretty(profile)?
    } else {
        table(profile)
    };
    print(&text)
}

/// One line per pass and one for the whole frame, with the numbers aligned.
fn table(profile: &Profile) -> String {
    let device = &profile.device;
    let [width, height] = profile.size;
    let widest = profile
        .passes
        .iter()
        .map(|pass| pass.name.len())
        .fold("update".len(), usize::max);
    let line = |name: &str, [frames, a, b, c, d, e]: [String; 6]| {
        format!("{name:widest$}  {frames:>6}  {a:>10}  {b:>8}  {c:>8}  {d:>10}  {e:>8}")
    };
    let row = |name: &str, frames: u32, times: Times| {
        let number = |value: f64| format!("{value:.3}");
        let gpu = |value: Option<f64>| value.map_or_else(|| "-".to_owned(), number);
        let columns = [
            frames.to_string(),
            number(times.cpu.median),
            number(times.cpu.p95),
            number(times.cpu.max),
            gpu(times.gpu.map(|gpu| gpu.median)),
            gpu(times.gpu.map(|gpu| gpu.p95)),
        ];
        line(name, columns)
    };
    let header = [
        "frames",
        "CPU median",
        "CPU p95",
        "CPU max",
        "GPU median",
        "GPU p95",
    ];
    let mut lines = vec![
        format!("{} | {} | {}", device.name, device.backend, device.driver),
        format!(
            "{width}x{height}, {} frames after {} of warm-up, times in ms",
            profile.frames, profile.warmup
        ),
        lighting(profile) + &drawn(profile),
        String::new(),
        line("pass", header.map(str::to_owned)),
    ];
    lines.extend(
        profile
            .passes
            .iter()
            .map(|pass| row(pass.name, pass.frames, pass.times)),
    );
    // The rules of the game, physics and animation: before the frame.
    let update = Times {
        cpu: profile.update,
        gpu: None,
    };
    lines.push(row("update", profile.frames, update));
    lines.push(row("total", profile.frames, profile.total));
    lines.join("\n")
}

/// What lit the frames, and what was asked for when it could not be done.
fn lighting(profile: &Profile) -> String {
    let (asked, used) = (profile.asked_lighting, profile.lighting);
    if asked == used {
        format!("{used} light")
    } else {
        format!("{used} light, as this GPU cannot do {asked}")
    }
}

/// Of a picture that is drawn smaller than it is shown.
fn drawn(profile: &Profile) -> String {
    let mut text = String::new();
    if profile.resolution != Resolution::Native {
        let [width, height] = profile.drawn_size;
        let resolution = profile.resolution;
        text = format!(", {resolution} resolution: 3D in {width}x{height}");
    }
    if profile.upscaler == Upscaler::Dlss {
        text.push_str(", DLSS");
    }
    text
}

#[cfg(test)]
mod tests {
    use quilha_engine::render::Lighting;
    use quilha_engine::{Device, PassProfile, Spread};

    use super::*;

    fn measured(gpu: bool) -> Profile {
        let times = |ms: f64| Times {
            cpu: Spread {
                median: ms,
                p95: ms * 2.0,
                max: ms * 5.0,
            },
            gpu: gpu.then_some(Spread {
                median: ms * 3.0,
                p95: ms * 4.0,
                max: ms * 6.0,
            }),
        };
        Profile {
            device: Device {
                name: "Some GPU".to_owned(),
                backend: "Vulkan".to_owned(),
                driver: "1.0".to_owned(),
            },
            size: [2560, 1440],
            frames: 120,
            warmup: 30,
            asked_lighting: Lighting::Traced,
            lighting: Lighting::Baked,
            resolution: Resolution::Native,
            drawn_size: [2560, 1440],
            upscaler: Upscaler::Own,
            total: times(10.0),
            update: Spread {
                median: 0.25,
                p95: 0.5,
                max: 0.75,
            },
            passes: vec![PassProfile {
                name: "a long pass",
                frames: 7,
                times: times(0.5),
            }],
        }
    }

    #[test]
    fn the_table_is_aligned() {
        assert_eq!(
            table(&measured(true)),
            "Some GPU | Vulkan | 1.0\n\
             2560x1440, 120 frames after 30 of warm-up, times in ms\n\
             baked light, as this GPU cannot do traced\n\
             \n\
             pass         frames  CPU median   CPU p95   CPU max  GPU median   GPU p95\n\
             a long pass       7       0.500     1.000     2.500       1.500     2.000\n\
             update          120       0.250     0.500     0.750           -         -\n\
             total           120      10.000    20.000    50.000      30.000    40.000"
        );
        assert!(table(&measured(false)).ends_with("50.000           -         -"));
        let small = Profile {
            resolution: Resolution::Performance,
            drawn_size: [1280, 720],
            upscaler: Upscaler::Dlss,
            ..measured(true)
        };
        let text = table(&small);
        assert!(
            text.contains(", performance resolution: 3D in 1280x720, DLSS\n"),
            "{text}"
        );
    }

    #[test]
    fn json_has_every_field() {
        let json: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&measured(true)).unwrap()).unwrap();
        let expected = serde_json::json!({
            "device": { "name": "Some GPU", "backend": "Vulkan", "driver": "1.0" },
            "size": [2560, 1440],
            "frames": 120,
            "warmup": 30,
            "asked_lighting": "traced",
            "lighting": "baked",
            "resolution": "native",
            "drawn_size": [2560, 1440],
            "upscaler": "own",
            "total": {
                "cpu": { "median": 10.0, "p95": 20.0, "max": 50.0 },
                "gpu": { "median": 30.0, "p95": 40.0, "max": 60.0 },
            },
            "update": { "median": 0.25, "p95": 0.5, "max": 0.75 },
            "passes": [{
                "name": "a long pass",
                "frames": 7,
                "cpu": { "median": 0.5, "p95": 1.0, "max": 2.5 },
                "gpu": { "median": 1.5, "p95": 2.0, "max": 3.0 },
            }],
        });
        assert_eq!(json, expected);
        let without = serde_json::to_string(&measured(false)).unwrap();
        assert!(without.contains(r#""gpu":null"#), "{without}");
    }
}
