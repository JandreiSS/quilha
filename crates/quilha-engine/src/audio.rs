//! Sounds, behind an interface of our own.
//!
//! The game adds sounds made of samples and plays them. [`Audio`] starts silent
//! and only reaches a device once the app is on a real window, so tests and
//! headless runs never make a noise. Nothing here is read by the rules of a
//! game, so sound never changes what a run does.

use glam::{Quat, Vec3};
use kira::backend::Backend;
use kira::listener::ListenerHandle;
use kira::sound::PlaybackState;
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle, StaticSoundSettings};
use kira::track::{MainTrackHandle, SpatialTrackBuilder, TrackBuilder, TrackHandle};
use kira::{AudioManager, AudioManagerSettings, Decibels, DefaultBackend, Frame, Tween, Value};

use crate::Eye;

/// Metres from the eye within which a placed sound is at full volume, and at
/// which it is no longer heard.
const DISTANCES: (f32, f32) = (1.0, 15.0);

/// A sound as samples.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundData {
    /// Samples per second.
    pub rate: u32,
    /// -1 to 1, one channel.
    pub samples: Vec<f32>,
}

/// A sound added to an [`Audio`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sound(usize);

/// One playing of a sound, to stop it with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Voice(u64);

/// How to play a sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Play {
    /// Where it comes from. Without a place it is heard as it is, even while the
    /// game is paused, as a click of a menu must be.
    pub at: Option<Vec3>,
    /// Times the loudness of the samples.
    pub volume: f32,
    /// Times the speed of the samples; faster is also higher.
    pub speed: f32,
    /// Goes around until stopped.
    pub repeat: bool,
}

impl Default for Play {
    fn default() -> Self {
        Self {
            at: None,
            volume: 1.0,
            speed: 1.0,
            repeat: false,
        }
    }
}

/// What the report says of each sound played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Played {
    voice: Voice,
    pub step: u64,
    pub name: &'static str,
    /// The step in which the game stopped it.
    pub stopped: Option<u64>,
}

/// The sounds of a game and what is playing.
pub struct Audio {
    sounds: Vec<(&'static str, StaticSoundData)>,
    volume: f32,
    paused: bool,
    eye: Eye,
    voices: u64,
    /// Kept while silent too, to start them when the device opens.
    loops: Vec<(Voice, Sound, Play)>,
    step: u64,
    log: Vec<Played>,
    output: Option<Output>,
    warned: bool,
}

/// What is left of an [`AudioManager`] once its backend is not named.
trait Manager {
    fn main_track(&mut self) -> &mut MainTrackHandle;
    #[cfg(test)]
    fn as_any(&mut self) -> &mut dyn std::any::Any;
}

impl<B: Backend + 'static> Manager for AudioManager<B> {
    fn main_track(&mut self) -> &mut MainTrackHandle {
        AudioManager::main_track(self)
    }

    #[cfg(test)]
    fn as_any(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct Output {
    manager: Box<dyn Manager>,
    /// Holds the placed sounds; pausing the game pauses it.
    game: TrackHandle,
    listener: ListenerHandle,
    playing: Vec<(Voice, StaticSoundHandle)>,
}

impl Audio {
    /// Takes a sound in. `name` is what the report calls it. One without samples
    /// is never heard.
    pub fn add(&mut self, name: &'static str, data: SoundData) -> Sound {
        if data.samples.is_empty() {
            tracing::warn!("the sound {name} has no samples and is not heard. Give it some");
        }
        let data = StaticSoundData {
            sample_rate: data.rate,
            frames: data.samples.into_iter().map(Frame::from_mono).collect(),
            settings: StaticSoundSettings::new(),
            slice: None,
        };
        self.sounds.push((name, data));
        Sound(self.sounds.len() - 1)
    }

    /// Plays a sound added to this `Audio`.
    pub fn play(&mut self, sound: Sound, play: Play) -> Voice {
        self.voices += 1;
        let voice = Voice(self.voices);
        let Some(&(name, _)) = self.sounds.get(sound.0) else {
            tracing::warn!("this sound was not added to this Audio. Use what `add` returned");
            return voice;
        };
        self.log.push(Played {
            voice,
            step: self.step,
            name,
            stopped: None,
        });
        if play.repeat {
            self.loops.push((voice, sound, play));
        }
        self.start(voice, sound, play);
        voice
    }

    pub fn stop(&mut self, voice: Voice) {
        self.loops.retain(|(looping, ..)| *looping != voice);
        // The latest are what is still heard.
        let mut played = self.log.iter_mut().rev();
        if let Some(played) = played.find(|played| played.voice == voice) {
            played.stopped.get_or_insert(self.step);
        }
        if let Some(output) = &mut self.output {
            for (playing, handle) in &mut output.playing {
                if *playing == voice {
                    handle.stop(Tween::default());
                }
            }
        }
    }

    /// The volume of everything, 0 to 1.
    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn set_volume(&mut self, volume: f32) {
        if volume.is_nan() {
            return;
        }
        self.volume = volume.clamp(0.0, 1.0);
        if let Some(output) = &mut self.output {
            let volume = decibels(self.volume);
            output
                .manager
                .main_track()
                .set_volume(volume, Tween::default());
        }
    }

    /// Records what is played without touching any device.
    pub(crate) fn silent() -> Self {
        Self {
            sounds: Vec::new(),
            volume: 1.0,
            paused: false,
            eye: Eye {
                position: Vec3::ZERO,
                direction: Vec3::NEG_Z,
            },
            voices: 0,
            loops: Vec::new(),
            step: 0,
            log: Vec::new(),
            output: None,
            warned: false,
        }
    }

    /// Starts making sound. Without a usable device it stays silent.
    pub(crate) fn open(&mut self) {
        if self.output.is_some() {
            return;
        }
        match AudioManager::<DefaultBackend>::new(AudioManagerSettings::default()) {
            Ok(manager) => self.connect(manager),
            Err(error) => tracing::warn!(
                "no sound: the audio device could not be opened: {error}. \
                 Connect or enable an output device and start again"
            ),
        }
    }

    fn connect<B: Backend + 'static>(&mut self, mut manager: AudioManager<B>) {
        let game = manager.add_sub_track(TrackBuilder::new());
        let listener = manager.add_listener(self.eye.position, orientation(self.eye.direction));
        let (Ok(mut game), Ok(listener)) = (game, listener) else {
            tracing::warn!("no sound: the audio mixer has no room for the game's track");
            return;
        };
        if self.paused {
            game.pause(Tween::default());
        }
        manager
            .main_track()
            .set_volume(decibels(self.volume), Tween::default());
        self.output = Some(Output {
            manager: Box::new(manager),
            game,
            listener,
            playing: Vec::new(),
        });
        for (voice, sound, play) in self.loops.clone() {
            self.start(voice, sound, play);
        }
    }

    fn start(&mut self, voice: Voice, sound: Sound, play: Play) {
        let Some(output) = &mut self.output else {
            return;
        };
        let (name, data) = &self.sounds[sound.0];
        // Repeating nothing would hang the thread that makes the sound.
        if data.frames.is_empty() {
            return;
        }
        let mut data = data.clone();
        data.settings = data
            .settings
            .volume(decibels(play.volume))
            .playback_rate(f64::from(play.speed));
        if play.repeat {
            data.settings = data.settings.loop_region(..);
        }

        let handle = match play.at {
            None => output
                .manager
                .main_track()
                .play(data)
                .map_err(|error| error.to_string()),
            Some(at) => {
                let track = SpatialTrackBuilder::new()
                    .persist_until_sounds_finish(true)
                    .distances(DISTANCES);
                // The track is let go right away: it lasts as long as its sound.
                output
                    .game
                    .add_spatial_sub_track(&output.listener, at, track)
                    .map_err(|error| error.to_string())
                    .and_then(|mut track| track.play(data).map_err(|error| error.to_string()))
            }
        };
        match handle {
            Ok(handle) => {
                output
                    .playing
                    .retain(|(_, handle)| handle.state() != PlaybackState::Stopped);
                output.playing.push((voice, handle));
            }
            Err(error) if !self.warned => {
                self.warned = true;
                tracing::warn!(
                    "could not play the sound {name}: {error}. Play fewer sounds at once"
                );
            }
            Err(_) => {}
        }
    }

    /// Hears from where the player looks. Once per frame.
    pub(crate) fn listen(&mut self, eye: Eye) {
        self.eye = eye;
        if let Some(output) = &mut self.output {
            output
                .listener
                .set_position(Value::Fixed(eye.position.into()), Tween::default());
            output.listener.set_orientation(
                Value::Fixed(orientation(eye.direction).into()),
                Tween::default(),
            );
        }
    }

    pub(crate) fn set_paused(&mut self, paused: bool) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        if let Some(output) = &mut self.output {
            if paused {
                output.game.pause(Tween::default());
            } else {
                output.game.resume(Tween::default());
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn is_paused(&self) -> bool {
        self.paused
    }

    /// The step that sounds played from now on are recorded with.
    pub(crate) fn set_step(&mut self, step: u64) {
        self.step = step;
    }

    /// Every sound played: the step and the name.
    pub(crate) fn log(&self) -> &[Played] {
        &self.log
    }
}

fn decibels(amplitude: f32) -> Decibels {
    if amplitude > 0.0 {
        Decibels((20.0 * amplitude.log10()).max(Decibels::SILENCE.0))
    } else {
        Decibels::SILENCE
    }
}

/// The turn of a head looking along `direction` without rolling.
fn orientation(direction: Vec3) -> Quat {
    let direction = direction.normalize_or(Vec3::NEG_Z);
    let yaw = (-direction.x).atan2(-direction.z);
    let pitch = direction.y.clamp(-1.0, 1.0).asin();
    Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch)
}

#[cfg(test)]
mod tests {
    use kira::backend::mock::{MockBackend, MockBackendSettings};

    use super::*;

    fn tone(audio: &mut Audio, name: &'static str) -> Sound {
        audio.add(
            name,
            SoundData {
                rate: 48_000,
                samples: vec![0.5; 4_800],
            },
        )
    }

    fn connect(audio: &mut Audio) {
        let settings = AudioManagerSettings::<MockBackend> {
            backend_settings: MockBackendSettings {
                sample_rate: 48_000,
            },
            ..Default::default()
        };
        audio.connect(AudioManager::new(settings).expect("the mock backend always opens"));
    }

    /// The sounds without a place, and the tracks of the placed ones.
    fn counts(audio: &mut Audio) -> (usize, usize) {
        let output = audio.output.as_mut().expect("connected");
        (
            output.manager.main_track().num_sounds(),
            output.game.num_sub_tracks(),
        )
    }

    /// Lets the mock device play long enough for fades to end.
    fn run(audio: &mut Audio) {
        let output = audio.output.as_mut().expect("connected");
        let manager = output
            .manager
            .as_any()
            .downcast_mut::<AudioManager<MockBackend>>()
            .expect("a mock manager");
        for _ in 0..16 {
            manager.backend_mut().on_start_processing();
            manager.backend_mut().process();
        }
    }

    fn states(audio: &Audio) -> Vec<PlaybackState> {
        let output = audio.output.as_ref().expect("connected");
        output.playing.iter().map(|(_, h)| h.state()).collect()
    }

    #[test]
    fn a_sound_without_samples_is_not_played() {
        let mut audio = Audio::silent();
        let nothing = SoundData {
            rate: 48_000,
            samples: Vec::new(),
        };
        let nothing = audio.add("nothing", nothing);
        let repeat = |at| Play {
            at,
            repeat: true,
            ..Default::default()
        };
        // Before and after there is a device.
        audio.play(nothing, repeat(None));
        connect(&mut audio);
        audio.play(nothing, repeat(Some(Vec3::ONE)));
        assert_eq!(counts(&mut audio), (0, 0));
        assert_eq!(audio.log().len(), 2);
        // It would never come back.
        run(&mut audio);
    }

    #[test]
    fn silent_audio_records_the_step_and_name_of_what_plays() {
        let mut audio = Audio::silent();
        let door = tone(&mut audio, "door");
        let wind = tone(&mut audio, "wind");

        audio.set_step(3);
        let first = audio.play(door, Play::default());
        audio.set_step(7);
        let second = audio.play(
            wind,
            Play {
                repeat: true,
                ..Play::default()
            },
        );

        assert_ne!(first, second);
        let log = audio.log().iter();
        let log: Vec<_> = log.map(|p| (p.step, p.name, p.stopped)).collect();
        assert_eq!(log, [(3, "door", None), (7, "wind", None)]);
        assert!(audio.output.is_none());
    }

    #[test]
    fn a_loop_asked_before_the_device_opens_starts_with_it() {
        let mut audio = Audio::silent();
        let hum = tone(&mut audio, "hum");
        let looped = Play {
            repeat: true,
            ..Play::default()
        };
        audio.play(hum, Play::default());
        audio.play(hum, looped);
        let stopped = audio.play(hum, looped);
        audio.stop(stopped);
        audio.play(
            hum,
            Play {
                at: Some(Vec3::X),
                ..looped
            },
        );

        connect(&mut audio);

        assert_eq!(counts(&mut audio), (1, 1));
    }

    #[test]
    fn a_loop_goes_around_and_stops_when_told() {
        let mut audio = Audio::silent();
        connect(&mut audio);
        let hum = tone(&mut audio, "hum");
        let looped = audio.play(
            hum,
            Play {
                repeat: true,
                ..Play::default()
            },
        );
        audio.play(hum, Play::default());

        // 16 buffers of 128 frames are fewer than the 4800 of the tone, so run
        // until well past its end.
        for _ in 0..4 {
            run(&mut audio);
        }
        assert_eq!(
            states(&audio),
            [PlaybackState::Playing, PlaybackState::Stopped]
        );

        audio.stop(looped);
        run(&mut audio);
        assert_eq!(states(&audio), [PlaybackState::Stopped; 2]);
    }

    #[test]
    fn pausing_holds_the_placed_sounds_only() {
        let mut audio = Audio::silent();
        audio.set_paused(true);
        connect(&mut audio);
        run(&mut audio);
        let game = |audio: &Audio| audio.output.as_ref().map(|output| output.game.state());
        assert_eq!(game(&audio), Some(kira::track::TrackPlaybackState::Paused));

        audio.set_paused(false);
        run(&mut audio);
        assert_eq!(game(&audio), Some(kira::track::TrackPlaybackState::Playing));
    }

    #[test]
    fn volume_stays_between_0_and_1_and_becomes_decibels() {
        let mut audio = Audio::silent();
        audio.set_volume(2.0);
        assert_eq!(audio.volume(), 1.0);
        audio.set_volume(-1.0);
        assert_eq!(audio.volume(), 0.0);
        audio.set_volume(f32::NAN);
        assert_eq!(audio.volume(), 0.0);

        assert_eq!(decibels(0.0), Decibels::SILENCE);
        assert_eq!(decibels(1.0), Decibels::IDENTITY);
        assert!((decibels(0.5).0 + 6.0206).abs() < 1e-3);
    }

    #[test]
    fn the_right_ear_follows_the_look_and_stays_level() {
        for (direction, right) in [
            (Vec3::NEG_Z, Vec3::X),
            (Vec3::X, Vec3::Z),
            (Vec3::new(1.0, 1.0, 0.0), Vec3::Z),
        ] {
            let turn = orientation(direction);
            assert!((turn * Vec3::X - right).length() < 1e-5, "{direction}");
            assert!((turn * Vec3::NEG_Z - direction.normalize()).length() < 1e-5);
        }
    }
}
