//! What each tool does. Knows nothing about the protocol.

use std::fs;
use std::io::{Cursor, Read};
use std::iter;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use quilha_engine::glam::Vec3;
use quilha_engine::render::RgbaImage;
use quilha_engine::scene::{
    Camera, Command, ComponentData, ComponentKind, DiskState, Document, EntityRecord,
    LightFileError, LightStatus, Problem, SceneApp, SceneError, SceneErrors, Transform,
    check_boxes, check_light, check_models,
};
use quilha_engine::{
    AssetKind, CaptureOptions, EngineError, Input, InputScript, ProfileOptions, Project,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::guide;

pub const MAX_COMMANDS: usize = 1000;
/// A list of `Duplicate` can double the scene again and again.
const MAX_ENTITIES: usize = 10_000;
/// How many ids the result of a list of commands tells.
const MAX_CHANGED: usize = 10_000;
const MAX_SIZE: (u32, u32) = (1920, 1080);
const MIN_SIDE: u32 = 16;
const MAX_FRAMES: u32 = 600;
/// Five minutes of game.
const MAX_STEPS: usize = 18_000;
const MAX_SCRIPT: usize = 1 << 20;

const NO_SCENE: &str = "no scene is open. Call open_scene with one of the scenes of list_files, or \
                        new_scene to start one";

/// What a tool gives back.
#[derive(Debug, Default)]
pub struct Reply {
    pub json: String,
    /// PNG.
    pub image: Option<Vec<u8>>,
}

impl Reply {
    /// Straight from the structs: going through [`Value`] would widen every `f32`
    /// and write 0.1 as 0.10000000149011612.
    fn of(value: &impl Serialize) -> Result<Self, String> {
        let json = serde_json::to_string(value)
            .map_err(|error| format!("could not write the result as JSON: {error}"))?;
        Ok(Self { json, image: None })
    }

    fn with_image(mut self, image: &RgbaImage) -> Result<Self, String> {
        let mut png = Cursor::new(Vec::new());
        image
            .write_to(&mut png, image::ImageFormat::Png)
            .map_err(|error| format!("could not encode the picture: {error}. Try again"))?;
        self.image = Some(png.into_inner());
        Ok(self)
    }
}

/// Where to look from.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct View {
    /// Where the eye is, in the world: meters, +Y up.
    pub position: [f32; 3],
    /// The point it looks at, in the world. Not the same as position.
    pub target: [f32; 3],
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct PlayOptions {
    /// What the player does, as RON text:
    /// `(version: 1, steps: [(count: 60, hold: [Forward]), (press: [Jump]), (count: 30, look: (10.0, 0.0))])`.
    /// Each entry lasts `count` steps (1 if omitted) of 1/60 s. `hold` keeps
    /// actions down, `press` pushes them once, in the first of these steps, and
    /// `look` is how much the mouse moves in each step: a Walker turns 0.1
    /// degree per unit, right for positive x and down for positive y. Actions:
    /// Forward, Back, Left, Right, Fast (run), Jump, Interact, Pause.
    pub script: Option<String>,
    /// A script file of the project, instead of `script`.
    pub script_file: Option<String>,
    /// How many steps to play, of 1/60 s each: 60 is one second. At most 18000.
    /// By default, as many as the script has, or 60 without one. After the end
    /// of the script the player does nothing.
    pub steps: Option<u32>,
    /// Also return a picture of the last step, through the camera of the scene.
    pub image: bool,
}

/// The scene being edited.
#[derive(Clone)]
struct Open {
    /// From the project folder, with `/`. [`Project`] judges it again each time.
    name: String,
    document: Document,
}

/// A project and the scene open in it. One call at a time.
pub struct Desk {
    project: Project,
    open: Option<Open>,
    notes: Vec<String>,
    writing: Arc<Mutex<()>>,
}

impl Desk {
    pub fn new(project: Project) -> Self {
        Self {
            project,
            open: None,
            notes: Vec::new(),
            writing: Arc::default(),
        }
    }

    /// Held while a scene is written: whoever takes it can end the process
    /// without leaving a file by half.
    pub(crate) fn writing(&self) -> Arc<Mutex<()>> {
        self.writing.clone()
    }

    /// What the caller must know besides the result, or the error, of the last
    /// call.
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// Runs one tool. A bug that panics does not take the open scene with it.
    pub(crate) fn guarded(
        &mut self,
        work: impl FnOnce(&mut Self) -> Result<Reply, String>,
    ) -> Result<Reply, String> {
        self.notes.clear();
        let before = self.open.clone();
        // Whatever the panic left half done is thrown away right below.
        catch_unwind(AssertUnwindSafe(|| work(self))).unwrap_or_else(|_| {
            self.open = before;
            Err(
                "a bug in Quilha stopped this tool. The open scene is as it was before the call, \
                 with its unsaved changes. The log of the server (its stderr) has the details. Do \
                 it another way, and save_scene to be safe"
                    .to_owned(),
            )
        })
    }

    pub fn schema(&mut self, component: Option<&str>) -> Result<Reply, String> {
        let Some(name) = component else {
            return Reply::of(&guide::guide());
        };
        let known = ComponentKind::ALL.iter().copied();
        let kind = known.clone().find(|kind| kind.name() == name);
        let kind = kind.ok_or_else(|| {
            let known: Vec<_> = known.map(ComponentKind::name).collect();
            format!(
                "unknown component {name:?}. Use one of: {}",
                known.join(", ")
            )
        })?;
        Reply::of(&guide::component(kind))
    }

    pub fn list_files(&mut self) -> Result<Reply, String> {
        #[derive(Serialize)]
        struct File {
            path: String,
            kind: &'static str,
            bytes: u64,
            /// Only of models, and only with a scene open.
            #[serde(skip_serializing_if = "Option::is_none")]
            model_path: Option<String>,
        }
        #[derive(Serialize)]
        struct Files {
            open_scene: Option<String>,
            files: Vec<File>,
        }

        let scene = self.open.as_ref().and_then(|open| open.document.path());
        let files = self.project.assets().into_iter().map(|asset| File {
            kind: match asset.kind {
                AssetKind::Scene => "scene",
                AssetKind::Model => "model",
                AssetKind::Script => "script",
                AssetKind::Image => "image",
            },
            bytes: asset.bytes,
            model_path: scene
                .filter(|_| asset.kind == AssetKind::Model)
                .and_then(|scene| self.project.model_path(scene, &asset.path).ok()),
            path: asset.path,
        });
        Reply::of(&Files {
            files: files.collect(),
            open_scene: self.open.as_ref().map(|open| open.name.clone()),
        })
    }

    pub fn new_scene(&mut self, path: &str, discard_changes: bool) -> Result<Reply, String> {
        self.may_leave(discard_changes)?;
        let file = self
            .project
            .writable(path, "ron")
            .map_err(|error| error.to_string())?;
        if file.exists() {
            return Err(format!(
                "{path:?} already exists. Call open_scene to edit it, or use another path"
            ));
        }
        self.open = Some(Open {
            name: with_slashes(path),
            document: Document::new_at(file),
        });
        self.summary()
    }

    pub fn open_scene(&mut self, path: &str, discard_changes: bool) -> Result<Reply, String> {
        self.may_leave(discard_changes)?;
        let open = read(&self.project, &with_slashes(path))?;
        self.open = Some(open);
        self.note_comments();
        self.summary()
    }

    pub fn inspect(&mut self, ids: Option<&[String]>) -> Result<Reply, String> {
        #[derive(Serialize)]
        struct Line<'a> {
            id: &'a str,
            name: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            parent: Option<&'a str>,
            components: Vec<&'static str>,
        }
        #[derive(Serialize)]
        struct Scene<'a, T> {
            path: &'a str,
            modified: bool,
            entities: Vec<T>,
        }

        self.refresh()?;
        let Open { name, document } = current(&mut self.open)?;
        let modified = document.is_modified();
        let Some(ids) = ids else {
            let entities = document.entities().iter().map(|entity| Line {
                id: &entity.id,
                name: &entity.name,
                parent: entity.parent.as_deref(),
                components: entity
                    .components
                    .iter()
                    .map(|data| data.kind().name())
                    .collect(),
            });
            return Reply::of(&Scene {
                path: name,
                modified,
                entities: entities.collect(),
            });
        };
        let mut entities: Vec<&EntityRecord> = Vec::new();
        let mut missing = Vec::new();
        for id in ids {
            match document.entity(id) {
                Some(entity) => entities.push(entity),
                None => missing.push(format!("{id:?}")),
            }
        }
        if !missing.is_empty() {
            return Err(format!(
                "no entity has the id {}. Call inspect without `entities` to list the ids",
                missing.join(", ")
            ));
        }
        Reply::of(&Scene {
            path: name,
            modified,
            entities,
        })
    }

    /// Runs a list as a whole, as [`Document::apply_all`] does.
    pub fn apply(&mut self, commands: Vec<Value>) -> Result<Reply, String> {
        #[derive(Serialize)]
        struct Done {
            command: &'static str,
            changed: Vec<String>,
        }
        #[derive(Serialize)]
        struct Applied {
            done: Vec<Done>,
            entities: usize,
            modified: bool,
        }

        if commands.is_empty() {
            return Err("the list has no commands. Give at least one; `schema` lists them".into());
        }
        if commands.len() > MAX_COMMANDS {
            return Err(format!(
                "the list has {} commands, and the most is {MAX_COMMANDS}. Split it. Nothing was \
                 changed",
                commands.len()
            ));
        }
        let commands = decode(commands)?;
        self.refresh()?;
        let open = current(&mut self.open)?;
        let mut draft = open.document.clone();
        let mut done = Vec::with_capacity(commands.len());
        let (mut room, mut cut) = (MAX_CHANGED, false);
        for (index, (name, command)) in commands.into_iter().enumerate() {
            let failed =
                |why: &str| format!("commands[{index}] ({name}): {why}\nNothing was changed.");
            let before = draft.entities().len();
            let outcome = draft
                .apply(command)
                .map_err(|errors| failed(&explain(&errors)))?;
            // One that already has more can still be worked on.
            let count = draft.entities().len();
            if count > MAX_ENTITIES && count > before {
                return Err(failed(&format!(
                    "the scene would have more than {MAX_ENTITIES} entities. Use fewer, or a model \
                     with many things in it"
                )));
            }
            // A list can change everything again and again, and all of it would
            // be in memory at once.
            let mut changed = outcome.changed;
            if changed.len() > room {
                changed.truncate(room);
                changed.shrink_to_fit();
                cut = true;
            }
            room -= changed.len();
            done.push(Done {
                command: outcome.command,
                changed,
            });
        }
        open.document = draft;
        if cut {
            self.notes.push(format!(
                "Every command was run, but `changed` lists only the first {MAX_CHANGED} ids. Call \
                 inspect to see the scene as it is."
            ));
        }
        Reply::of(&Applied {
            done,
            entities: open.document.entities().len(),
            modified: open.document.is_modified(),
        })
    }

    pub fn save_scene(&mut self, path: Option<&str>, overwrite: bool) -> Result<Reply, String> {
        #[derive(Serialize)]
        struct Saved<'a> {
            path: &'a str,
            /// `false` if the file already had this scene.
            written: bool,
        }

        // Taking the version on disk would undo what `overwrite` asks for.
        if !overwrite {
            self.refresh()?;
        }
        let Open { name, document } = current(&mut self.open)?;
        let target = path.map_or_else(|| name.clone(), with_slashes);
        if target == *name && !document.is_modified() && document.disk_state() == DiskState::Same {
            return Reply::of(&Saved {
                path: name,
                written: false,
            });
        }
        let file = self
            .project
            .writable(&target, "ron")
            .map_err(|error| error.to_string())?;

        let writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder).map_err(|error| {
                format!(
                    "could not create the folder of {target:?}: {error}. Check its permissions, or \
                     save to another path"
                )
            })?;
        }
        document
            .apply(Command::Save {
                path: Some(file),
                overwrite,
            })
            .map_err(|errors| explain(&errors))?;
        drop(writing);

        let moved = folder_of(name) != folder_of(&target);
        let has_models = components(document).any(|data| data.kind() == ComponentKind::Model);
        if moved && has_models {
            self.notes.push(
                "The scene is now in another folder, and each Model.path starts at the folder of \
                 the scene. Call check to find the ones that lead nowhere, and list_files for the \
                 right ones."
                    .to_owned(),
            );
        }
        name.clone_from(&target);
        Reply::of(&Saved {
            path: name,
            written: true,
        })
    }

    pub fn check(&mut self) -> Result<Reply, String> {
        #[derive(Serialize)]
        struct Checked {
            ok: bool,
            entities: usize,
            problems: Vec<String>,
        }

        self.refresh()?;
        let Open { document, .. } = current(&mut self.open)?;
        let mut problems = Vec::new();
        let mut add = |result: Result<(), SceneErrors>| {
            if let Err(errors) = result {
                problems.extend(errors.0.iter().map(explain_one));
            }
        };
        add(check_boxes(document));
        let references = self.project.check_references(document);
        let inside = references.is_ok();
        add(references);
        // Neither models nor light are read from outside of the project.
        if inside {
            let models = check_models(document);
            let readable = models.is_ok();
            add(models);
            match check_light(document) {
                Ok(status) => self.notes.extend(light_note(status)),
                Err(error) if readable || !matches!(error, LightFileError::Model(_)) => {
                    problems.push(for_tools(&error.to_string()));
                }
                // Already reported with its entity.
                Err(_) => {}
            }
        } else {
            self.notes.push(
                "The rest of the models and the light were not read. Fix these problems and call \
                 check again."
                    .to_owned(),
            );
        }
        Reply::of(&Checked {
            ok: problems.is_empty(),
            entities: document.entities().len(),
            problems,
        })
    }

    pub fn screenshot(
        &mut self,
        width: Option<u32>,
        height: Option<u32>,
        view: Option<View>,
    ) -> Result<Reply, String> {
        let size = size(width, height)?;
        self.prepare()?;
        let Open { document, .. } = current(&mut self.open)?;
        let mut app = match view {
            Some(view) => SceneApp::from_document("", &seen_from(document, view)?),
            None => SceneApp::from_document("", document),
        };
        let options = CaptureOptions {
            size,
            ..Default::default()
        };
        let image = quilha_engine::capture(&mut app, options).map_err(say)?;
        if let Ok(status) = check_light(document) {
            self.notes.extend(light_note(status));
        }
        Reply::of(&Picture::of(size))?.with_image(&image)
    }

    pub fn bake(&mut self) -> Result<Reply, String> {
        #[derive(Serialize)]
        struct Baked {
            light: String,
        }

        self.prepare()?;
        let Open { name, document } = current(&mut self.open)?;
        if document.is_modified() || document.disk_state() != DiskState::Same {
            return Err(
                "the scene has changes that are not in its file, and the light belongs to the \
                 file. Call save_scene first"
                    .to_owned(),
            );
        }
        let light = Path::new(name).with_extension("light");
        let light = with_slashes(&light.to_string_lossy());
        self.project
            .writable(&light, "light")
            .map_err(|error| error.to_string())?;
        quilha_engine::bake(document).map_err(|error| match error {
            // As the paths of the project are given, and not the whole one.
            EngineError::NotOurLight { .. } => say(EngineError::NotOurLight {
                path: light.clone().into(),
            }),
            other => say(other),
        })?;
        Reply::of(&Baked { light })
    }

    pub fn profile(
        &mut self,
        width: Option<u32>,
        height: Option<u32>,
        frames: Option<u32>,
    ) -> Result<Reply, String> {
        let defaults = ProfileOptions::default();
        let frames = frames.unwrap_or(defaults.frames);
        if !(1..=MAX_FRAMES).contains(&frames) {
            return Err(format!(
                "frames is {frames}. Use a number from 1 to {MAX_FRAMES}"
            ));
        }
        let options = ProfileOptions {
            size: size(width, height)?,
            frames,
            ..defaults
        };
        self.prepare()?;
        let Open { document, .. } = current(&mut self.open)?;
        let mut app = SceneApp::from_document("", document);
        Reply::of(&quilha_engine::profile(&mut app, options).map_err(say)?)
    }

    pub fn play(&mut self, options: PlayOptions) -> Result<Reply, String> {
        let script = self.script(&options)?;
        let steps = match (options.steps, &script) {
            (Some(steps), _) => usize::try_from(steps).unwrap_or(usize::MAX),
            (None, Some(script)) => script.len(),
            (None, None) => 60,
        };
        if !(1..=MAX_STEPS).contains(&steps) {
            return Err(format!(
                "that is {steps} steps. Play from 1 to {MAX_STEPS} (5 minutes), with a shorter \
                 script or with `steps`"
            ));
        }
        let inputs = script
            .iter()
            .flat_map(InputScript::inputs)
            .chain(iter::repeat_with(Input::default))
            .take(steps);

        self.prepare()?;
        let Open { document, .. } = current(&mut self.open)?;
        let mut game = demo_catalog::open_game(document).map_err(say)?;
        if !options.image {
            quilha_engine::simulate(&mut game, inputs);
            return Reply::of(&game.report());
        }
        let size = CaptureOptions::default().size;
        let image = quilha_engine::capture_after(&mut game, inputs, size, Default::default())
            .map_err(say)?;
        Reply::of(&game.report())?.with_image(&image)
    }

    fn script(&self, options: &PlayOptions) -> Result<Option<InputScript>, String> {
        let too_large = || {
            format!(
                "the script has more than {} KiB. Use a shorter one: `count` repeats a step",
                MAX_SCRIPT >> 10
            )
        };
        let (text, name) = match (&options.script, &options.script_file) {
            (None, None) => return Ok(None),
            (Some(_), Some(_)) => {
                return Err("give either `script` or `script_file`, not both".to_owned());
            }
            (Some(text), None) if text.len() > MAX_SCRIPT => return Err(too_large()),
            (Some(text), None) => (text.clone(), "script"),
            (None, Some(name)) => {
                let path = self
                    .project
                    .existing(name)
                    .map_err(|error| error.to_string())?;
                let mut text = String::new();
                fs::File::open(path)
                    .and_then(|file| file.take(MAX_SCRIPT as u64 + 1).read_to_string(&mut text))
                    .map_err(|error| {
                        format!("could not read {name:?}: {error}. Give a script file, in UTF-8")
                    })?;
                if text.len() > MAX_SCRIPT {
                    return Err(too_large());
                }
                (text, name.as_str())
            }
        };
        InputScript::from_ron(&text, Path::new(name))
            .map(Some)
            .map_err(|error| error.to_string())
    }

    /// Before anything that reads the models or the light of the scene.
    fn prepare(&mut self) -> Result<(), String> {
        self.refresh()?;
        let Open { document, .. } = current(&mut self.open)?;
        self.project
            .check_references(document)
            .map_err(|errors| explain(&errors))
    }

    fn may_leave(&self, discard_changes: bool) -> Result<(), String> {
        match &self.open {
            Some(Open { name, document }) if document.is_modified() && !discard_changes => {
                Err(format!(
                    "{name:?} has changes that were not saved. Call save_scene first, or pass \
                     discard_changes: true to lose them"
                ))
            }
            _ => Ok(()),
        }
    }

    fn summary(&mut self) -> Result<Reply, String> {
        #[derive(Serialize)]
        struct Summary<'a> {
            path: &'a str,
            entities: usize,
            /// Whether there is a file yet.
            on_disk: bool,
        }
        let Open { name, document } = current(&mut self.open)?;
        Reply::of(&Summary {
            path: name,
            entities: document.entities().len(),
            on_disk: document.disk_state() == DiskState::Same,
        })
    }

    /// Follows the file of the scene, where someone else may be working too.
    /// Changes made here are never dropped.
    fn refresh(&mut self) -> Result<(), String> {
        let Open { name, document } = current(&mut self.open)?;
        match document.disk_state() {
            DiskState::NoFile | DiskState::Same => {}
            DiskState::Missing => self.notes.push(format!(
                "{name:?} is no longer on disk. save_scene writes it again."
            )),
            DiskState::Changed if document.is_modified() => self.notes.push(format!(
                "{name:?} changed on disk while you have unsaved changes: someone else is working \
                 on it. save_scene will refuse to replace it, and will tell what you can do."
            )),
            DiskState::Changed => match read(&self.project, name) {
                Ok(fresh) => {
                    self.notes.push(format!(
                        "{name:?} changed on disk, and you had no unsaved changes, so it was \
                         loaded again. What you knew of it may be old, and Undo starts over."
                    ));
                    self.open = Some(fresh);
                    self.note_comments();
                }
                Err(error) => self.notes.push(format!(
                    "{name:?} changed on disk and cannot be opened, so this is still the version \
                     from before. save_scene will refuse to replace it.\n{error}"
                )),
            },
        }
        Ok(())
    }

    /// Saving writes the scene from scratch.
    fn note_comments(&mut self) {
        let path = self.open.as_ref().and_then(|open| open.document.path());
        let text = path.and_then(|path| fs::read_to_string(path).ok());
        if text.is_some_and(|text| has_comments(&text)) {
            self.notes.push(
                "The file has comments, and save_scene will remove them. To keep them, save to \
                 another path."
                    .to_owned(),
            );
        }
    }
}

/// The size of a picture, as told along with it.
#[derive(Serialize)]
struct Picture {
    width: u32,
    height: u32,
}

impl Picture {
    fn of((width, height): (u32, u32)) -> Self {
        Self { width, height }
    }
}

fn current(open: &mut Option<Open>) -> Result<&mut Open, String> {
    open.as_mut().ok_or_else(|| NO_SCENE.to_owned())
}

fn read(project: &Project, name: &str) -> Result<Open, String> {
    let path: PathBuf = project.existing(name).map_err(|error| error.to_string())?;
    Ok(Open {
        name: name.to_owned(),
        document: Document::open(path).map_err(|errors| explain(&errors))?,
    })
}

/// Reports every command that is wrong, by its place in the list.
fn decode(commands: Vec<Value>) -> Result<Vec<(String, Command)>, String> {
    let mut good = Vec::with_capacity(commands.len());
    let mut errors = Vec::new();
    for (index, value) in commands.into_iter().enumerate() {
        let name = match &value {
            Value::String(name) => name.clone(),
            Value::Object(fields) if fields.len() == 1 => {
                fields.keys().next().cloned().unwrap_or_default()
            }
            _ => {
                errors.push(format!(
                    "commands[{index}]: not a command. Write an object with a single key, such as \
                     {{\"Delete\": {{\"entity\": \"lamp\"}}}}, or \"Undo\" or \"Redo\""
                ));
                continue;
            }
        };
        let instead = match name.as_str() {
            "Load" => "Call the open_scene tool instead",
            "Save" => "Call the save_scene tool instead",
            _ => match serde_json::from_value(value) {
                Ok(command) => {
                    good.push((name, command));
                    continue;
                }
                Err(error) => {
                    // The name may be anything, of any length.
                    let name: String = name.chars().take(40).collect();
                    errors.push(format!(
                        "commands[{index}] ({name}): {error}. `schema` shows the form of each \
                         command and component"
                    ));
                    continue;
                }
            },
        };
        errors.push(format!(
            "commands[{index}]: {name} is not allowed here. {instead}"
        ));
    }
    if errors.is_empty() {
        return Ok(good);
    }
    errors.push("Nothing was changed.".to_owned());
    Err(errors.join("\n"))
}

/// The scene with its camera taken to `view`. Its lens stays, and so does its
/// baked light, which does not depend on the camera.
fn seen_from(document: &Document, view: View) -> Result<Document, String> {
    let position = Vec3::from_array(view.position);
    let direction = Vec3::from_array(view.target) - position;
    let direction = direction.try_normalize().ok_or(
        "camera.position and camera.target are the same point, or too far apart. Look at a point \
         some meters away",
    )?;
    let level = direction.x.hypot(direction.z);
    let pitch = direction.y.atan2(level).to_degrees().clamp(-90.0, 90.0);
    let yaw = if level < 1e-6 {
        0.0
    } else {
        (-direction.x).atan2(-direction.z).to_degrees()
    };

    let mut seen = document.clone();
    let mut commands = Vec::new();
    let mut lens = ComponentData::Camera(Camera::default());
    for entity in document.entities() {
        if let Some(camera) = entity.component(ComponentKind::Camera) {
            lens = camera.clone();
            commands.push(Command::RemoveComponent {
                entity: entity.id.clone(),
                component: ComponentKind::Camera,
            });
        }
    }
    let place = Transform {
        position: view.position,
        rotation: [pitch, yaw, 0.0],
        ..Default::default()
    };
    commands.push(Command::Create {
        id: None,
        name: "View".to_owned(),
        parent: None,
        components: vec![ComponentData::Transform(place), lens],
    });
    seen.apply_all(commands)
        .map_err(|error| explain(&error.errors))?;
    Ok(seen)
}

fn size(width: Option<u32>, height: Option<u32>) -> Result<(u32, u32), String> {
    let default = CaptureOptions::default().size;
    let (width, height) = (width.unwrap_or(default.0), height.unwrap_or(default.1));
    let fits = |side, max| (MIN_SIDE..=max).contains(&side);
    if fits(width, MAX_SIZE.0) && fits(height, MAX_SIZE.1) {
        Ok((width, height))
    } else {
        Err(format!(
            "the size is {width}x{height}. Use a width from {MIN_SIDE} to {} and a height from \
             {MIN_SIDE} to {}",
            MAX_SIZE.0, MAX_SIZE.1
        ))
    }
}

fn components(document: &Document) -> impl Iterator<Item = &ComponentData> {
    document
        .entities()
        .iter()
        .flat_map(|entity| &entity.components)
}

fn light_note(status: LightStatus) -> Option<String> {
    let cause = match status {
        LightStatus::NotUsed | LightStatus::Current | LightStatus::Unknown => return None,
        LightStatus::Missing => {
            "The light of this scene is not baked, so its rooms are lit by the sky, through the \
             walls."
        }
        LightStatus::Outdated => {
            "The baked light is from before the last changes of the scene, so it may look wrong."
        }
    };
    Some(format!("{cause} Call save_scene and then bake."))
}

fn with_slashes(path: &str) -> String {
    path.replace('\\', "/")
}

fn folder_of(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn say(error: impl std::fmt::Display) -> String {
    for_tools(&error.to_string())
}

fn explain(errors: &SceneErrors) -> String {
    let lines: Vec<String> = errors.0.iter().map(explain_one).collect();
    lines.join("\n")
}

/// The engine explains how to fix things in a list of commands or in the
/// terminal. Here there are tools.
fn explain_one(error: &SceneError) -> String {
    let file = error.file.as_deref().and_then(Path::file_name);
    let file = file.unwrap_or_default().to_string_lossy();
    match error.problem {
        Problem::FileExists => format!(
            "{file} already exists, and it is not the file this scene came from. Save to another \
             path, or pass overwrite: true to replace it and lose what it has now"
        ),
        Problem::ChangedOnDisk => format!(
            "{file} changed on disk since it was opened or saved: someone else is working on it. \
             Nothing was written. Choose one:\n\
             - save_scene with another path keeps both versions;\n\
             - open_scene with discard_changes: true takes the one on disk and loses your changes;\n\
             - save_scene with overwrite: true keeps yours and loses the one on disk"
        ),
        _ => for_tools(&error.to_string()),
    }
}

fn for_tools(message: &str) -> String {
    message
        .replace("Run `quilha bake`", "Call the bake tool")
        .replace("`quilha bake`", "the bake tool")
        .replace("`quilha inspect`", "the inspect tool")
}

/// Whether a RON text has any comment outside of its strings.
fn has_comments(text: &str) -> bool {
    let mut rest = text;
    while let Some(at) = rest.find(['"', '/']) {
        rest = &rest[at..];
        if rest.starts_with("//") || rest.starts_with("/*") {
            return true;
        }
        let quoted = rest.starts_with('"');
        rest = &rest[1..];
        while quoted && let Some(end) = rest.find(['"', '\\']) {
            let escape = rest[end..].starts_with('\\');
            rest = &rest[end + 1..];
            if !escape {
                break;
            }
            // Whatever is escaped, a quote among them.
            let mut after = rest.chars();
            after.next();
            rest = after.as_str();
        }
    }
    false
}

#[cfg(test)]
mod tests;
