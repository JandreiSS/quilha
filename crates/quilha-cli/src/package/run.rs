//! Tries a package as a player would have it: somewhere else, with a space and an
//! accent in the way, and started from a third folder.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use quilha_player::LOG_FILE;

use super::{copy, fail, io_fail, walk};
use crate::CliError;

/// Far more than loading and 60 steps take.
const PATIENCE: Duration = Duration::from_secs(180);

const STEPS: u32 = 60;

/// Removed at the end, so the package never gets the log of the trial.
struct Trial(PathBuf);

impl Drop for Trial {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            tracing::warn!("could not remove {}: {error}", self.0.display());
        }
    }
}

pub(super) fn try_elsewhere(package: &Path, program: &str) -> Result<(), CliError> {
    let name = format!("quilha é prova {}", std::process::id());
    let base = std::env::temp_dir().join(name);
    fs::create_dir(&base).map_err(|e| io_fail("create", &base, &e))?;
    let trial = Trial(base);
    let copied = trial.0.join("o jogo");
    for file in walk(package)? {
        let relative = file.strip_prefix(package).unwrap_or(&file);
        copy(&file, &copied.join(relative))?;
    }
    let elsewhere = trial.0.join("outra pasta");
    fs::create_dir(&elsewhere).map_err(|e| io_fail("create", &elsewhere, &e))?;
    let create = |path: &Path| File::create(path).map_err(|e| io_fail("create", path, &e));
    let (report, errors) = (elsewhere.join("report.json"), elsewhere.join("errors.txt"));
    let picture = elsewhere.join("picture.png");

    tracing::info!("running the package from another folder");
    let mut child = Command::new(copied.join(program))
        .args(["--play", "--steps"])
        .arg(STEPS.to_string())
        .args(["--size", "320x180", "--out"])
        .arg(&picture)
        .current_dir(&elsewhere)
        // Whoever packages may have asked for a quieter log.
        .env_remove("QUILHA_LOG")
        .stdin(Stdio::null())
        .stdout(create(&report)?)
        .stderr(create(&errors)?)
        .spawn()
        .map_err(|error| fail(format!("the packaged program did not start: {error}")))?;
    let status = wait(&mut child)?;
    let log = || fs::read_to_string(copied.join(LOG_FILE)).unwrap_or_default();
    let said = || {
        let errors = fs::read_to_string(&errors).unwrap_or_default();
        format!("{}\n{}", errors.trim(), log().trim())
            .trim()
            .to_owned()
    };
    if !status.success() {
        return Err(fail(format!(
            "the packaged game failed ({status}). Without a GPU, use --skip-run. It said:\n{}",
            said()
        )));
    }
    check(&report, &picture, &log()).map_err(|why| {
        fail(format!(
            "the packaged game ran, but {why}. It said:\n{}",
            said()
        ))
    })
}

fn wait(child: &mut Child) -> Result<ExitStatus, CliError> {
    let start = Instant::now();
    loop {
        let ended = child
            .try_wait()
            .map_err(|error| fail(format!("lost the packaged program: {error}")))?;
        if let Some(status) = ended {
            return Ok(status);
        }
        if start.elapsed() > PATIENCE {
            // It is ours to stop: the one started above.
            let _ = child.kill();
            let _ = child.wait();
            return Err(fail(format!(
                "the packaged game did not end in {} s, so it was stopped",
                PATIENCE.as_secs()
            )));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// The report says that all the steps were taken, the picture has something in
/// it, and the log does not tell of anything of the scene that was left out.
fn check(report: &Path, picture: &Path, log: &str) -> Result<(), String> {
    // What the engine only warns about, such as a missing image or light, is a
    // hole in a package.
    let complaint = log.lines().map(str::trim_start).find(|line| {
        (line.starts_with("WARN ") || line.starts_with("ERROR "))
            && line.contains(" quilha_engine::scene")
    });
    if let Some(line) = complaint {
        return Err(format!("it could not use all of the scene: {line}"));
    }
    let text = fs::read_to_string(report).map_err(|e| format!("its report was lost: {e}"))?;
    let report: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("its report is not JSON: {e}"))?;
    if report["step"] != STEPS {
        return Err(format!("its report does not stop at step {STEPS}"));
    }
    let picture = image::open(picture)
        .map_err(|e| format!("its picture cannot be read: {e}"))?
        .to_rgba8();
    let mut pixels = picture.pixels();
    let first = pixels.next();
    if pixels.all(|pixel| Some(pixel) == first) {
        return Err("its picture is of a single color".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::TestFolder;

    #[test]
    fn a_program_that_fails_stops_the_package_and_says_why() {
        let folder = TestFolder::new("failing");
        let program = format!("game{}", std::env::consts::EXE_SUFFIX);
        // These tests stand for a player that cannot start: they refuse `--play`.
        let this = std::env::current_exe().unwrap();
        fs::copy(this, folder.0.join(&program)).unwrap();
        let error = try_elsewhere(&folder.0, &program).unwrap_err().to_string();
        assert!(
            error.contains("--skip-run") && error.contains("play"),
            "{error}"
        );
        // Nothing of the trial stays in the package.
        assert_eq!(walk(&folder.0).unwrap(), [folder.0.join(&program)]);
    }

    #[test]
    fn a_report_and_a_picture_with_something_are_required() {
        let folder = TestFolder::new("check");
        let report = folder.file("report.json", r#"{"step": 60}"#);
        let picture = folder.0.join("picture.png");
        let save = |second: u8| {
            let mut image = image::RgbaImage::new(2, 1);
            image.put_pixel(1, 0, image::Rgba([second, 0, 0, 0]));
            image.save(&picture).unwrap();
        };
        let checked = |log: &str| check(&report, &picture, log);
        assert!(checked("").unwrap_err().contains("picture"));
        save(0);
        assert!(checked("").unwrap_err().contains("single color"));
        save(9);
        let fine = " INFO quilha_engine::scene::player: loaded\n WARN quilha_render::gpu: slow";
        assert_eq!(checked(fine), Ok(()));
        for line in [
            " WARN quilha_engine::scene::sprites: a sprite is not drawn: x",
            "ERROR quilha_engine::scene::player: broken",
        ] {
            let error = checked(&format!("{fine}\n{line}")).unwrap_err();
            assert!(error.contains(line.trim()), "{error}");
        }
        for bad in ["", r#"{"step": 59}"#] {
            folder.file("report.json", bad);
            assert!(checked("").unwrap_err().contains("report"));
        }
    }
}
