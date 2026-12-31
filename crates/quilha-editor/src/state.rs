//! What is being edited, and everything that can be done to it.

mod materials;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read};
use std::mem;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use quilha_engine::glam::{Mat4, Vec2, Vec3};
use quilha_engine::render::{
    self, Camera, Gpu, Lighting, OffscreenTarget, RenderError, Renderer, Resolution, Upscaler,
};
use quilha_engine::scene::{
    Animation, Command, ComponentData, ComponentKind, DiskState, Document, EntityRecord,
    FieldValue, LightStatus, MaterialFile, Model, Preview, Problem, SceneError, SceneErrors, Shape,
    Sprite, Transform, light_path,
};
use quilha_engine::{EngineError, Input, Project, ProjectError};

pub use materials::{OpenMaterial, Use, UsedMaterial, Watched};
pub(crate) use materials::{material_name, with_material_extension};

use crate::flat;
use crate::gizmo::{Axes, Frame, Gizmo, Snap, Subject, Turns};
use crate::packs::{self, Pack};
use crate::texts::{self, Language, Message, Text, note};
use crate::update::{Number, Release};
use crate::view::View;

/// Older ones are dropped.
const MAX_NOTICES: usize = 30;
/// As much as a scene may have, and one more byte.
const MAX_BYTES: u64 = (16 << 20) + 1;
/// Farther than this, a point on the floor is not where one meant to click.
const FLOOR_REACH: f32 = 60.0;
/// Where a new thing goes when the floor is not in sight.
const IN_FRONT: f32 = 4.0;
/// Meters that the place of a new thing is rounded to without a [`Snap`], or its
/// numbers would be of the mouse and not of a person.
const NEAT: f64 = 0.01;

/// Something a person does.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Any but `Load` and `Save`, which are `Open` and `Save` here.
    Command(Command),
    /// Paths start at the folder of the project. `.ron` may be left out.
    New {
        path: String,
        discard: bool,
    },
    Open {
        path: String,
        discard: bool,
    },
    Save {
        /// Agrees to lose what the file has now, as shown by
        /// [`Editor::conflict`]. If it changed again, that is shown again.
        overwrite: bool,
    },
    SaveAs {
        path: String,
        /// Agrees to lose the file, as shown by [`Question::Replace`].
        overwrite: bool,
    },
    /// Takes what the file has now. What can be undone is forgotten.
    Reload {
        discard: bool,
    },
    /// As `New`, for a 2D scene: it starts with a `Camera2d`.
    NewFlat {
        path: String,
        discard: bool,
    },
    /// Settles [`Editor::conflict`]: the next `Save` replaces what the file had
    /// when it was shown.
    KeepMine,
    Close {
        discard: bool,
    },
    Select(Option<String>),
    /// Adds a model of the project, named after its file.
    PlaceModel {
        /// From the folder of the project.
        model: String,
        at: Vec3,
    },
    /// Adds a sprite of an image of the project, named after its file and as
    /// tall as the shape of the image asks.
    PlaceImage {
        /// From the folder of the project.
        image: String,
        at: Vec3,
    },
    /// Makes a character and its clips, in the project, from an FBX or a glTF of
    /// anywhere. One after the other, if there are many.
    Import {
        file: PathBuf,
    },
    /// Downloads a pack of animations to the project, by its [`Pack::id`].
    FetchPack(&'static str),
    /// Gives a clip to a character: to its `Locomotion` or its `Gestures`, in the
    /// field that the name of the clip tells, or else to its `Animation`.
    PlayClip {
        /// The one with the model, or one above or below it.
        entity: String,
        /// From the folder of the project.
        file: String,
        clip: String,
    },
    /// Opens a material of the project, by its path from there, to be edited.
    OpenMaterial(String),
    CloseMaterial,
    /// Writes a material that is not there yet, and opens it. The end of the name
    /// may be left out.
    NewMaterial {
        path: String,
        material: MaterialFile,
    },
    /// The open one, with another name beside it.
    DuplicateMaterial,
    /// The open one, shown but not in its file yet. Any other edit commits it first.
    DraftMaterial(MaterialFile),
    /// The open one, in its file.
    SetMaterial(MaterialFile),
    UndoMaterial,
    RedoMaterial,
    /// Covers an entity, or a part of its model by the name of its material. An
    /// empty `material` takes away what was there.
    ApplyMaterial {
        entity: String,
        part: Option<String>,
        /// From the folder of the project.
        material: String,
    },
    /// Puts a material of the project wherever another one is in the scene, as one
    /// step to undo.
    SwapMaterial {
        from: UsedMaterial,
        to: String,
    },
    /// Adds components to an entity, as one step to undo.
    Add {
        entity: String,
        components: Vec<ComponentData>,
    },
    /// Shown, but not in the document yet. Any other edit commits it first.
    Draft {
        entity: String,
        component: ComponentData,
    },
    /// A text in the middle of being typed. It is kept as a [`Typed`], and any
    /// other edit commits it first.
    Type {
        entity: String,
        place: TextPlace,
        text: String,
    },
    /// The draft and the text each become a command: one step to undo.
    Commit,
    /// Forgets the draft and the text, or answers no to the question.
    Cancel,
    Answer(Answer),
    /// Hides a notice, by [`Notice::id`].
    Dismiss(u64),
    /// Reads again the models that failed.
    RetryModels,
    /// Saves first if needed.
    Bake,
    Play,
    StopPlay,
    /// Looks for a new version of the editor, and tells what it finds.
    LookForUpdate,
    /// Installs the version that was found, which closes the editor.
    Update {
        discard: bool,
    },
    /// Is not told about the version that was found again.
    SkipUpdate,
    /// Does nothing about it now.
    LeaveUpdate,
}

/// The search for a new version, for as long as it is being shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Updating {
    Looking,
    /// This one is the last.
    Current,
    Found(Release),
    Fetching(Release),
    Failed(Message),
}

/// What must be decided before going on, because something would be lost.
#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    /// `then` drops the changes that are not in the file.
    Unsaved { then: Box<Edit> },
    /// There is already a file at `path`.
    Replace { path: PathBuf, seen: Version },
    /// The file has comments, which saving does not keep.
    Comments { seen: Version },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Goes on and loses what the question tells.
    Yes,
    /// Saves and then goes on. Only for [`Question::Unsaved`]; else, as `Yes`.
    Save,
    No,
}

/// What a file had when a person was told about it. Agreeing to lose it does not
/// count for what someone writes later.
#[derive(Clone, PartialEq)]
pub struct Version(Vec<u8>);

impl std::fmt::Debug for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Version({} bytes)", self.0.len())
    }
}

/// What only the window can do. It tells the end of the first two with
/// [`Editor::bake_ended`] and [`Editor::play_ended`].
#[derive(Clone)]
pub enum Request {
    /// The document as saved.
    Bake(Document),
    /// The document as it is now, saved or not.
    Play(Document),
    StopPlay,
    Close,
    /// To files in the folder `to`. It ends with [`Editor::import_ended`].
    Import {
        file: PathBuf,
        to: PathBuf,
    },
    /// To the file `to`. It ends with [`Editor::pack_fetched`].
    FetchPack {
        pack: &'static Pack,
        to: PathBuf,
    },
    /// It ends with [`Editor::looked_for_update`].
    LookForUpdate,
    /// It ends with [`Editor::update_fetched`].
    FetchUpdate(Number),
    /// Opens the version that was fetched, and closes this one.
    InstallUpdate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

/// Something to tell.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub id: u64,
    pub level: Level,
    pub text: Message,
    /// What it is about, if it is a part of the scene.
    pub entity: Option<String>,
    /// What is wrong with it.
    pub problem: Option<Problem>,
}

/// A component being changed, before it is in the document.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub entity: String,
    pub component: ComponentData,
    /// Why it would be refused. The picture keeps the last one without problems.
    pub problems: Option<SceneErrors>,
}

/// Where a text of an entity is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextPlace {
    Name,
    /// A field of a component.
    Field(ComponentKind, &'static str),
}

/// A text that is not the one of the document, and not in it yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Typed {
    pub entity: String,
    pub place: TextPlace,
    pub text: String,
    /// Why it was refused. It stays to be corrected, until [`Edit::Cancel`].
    pub problems: Option<SceneErrors>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Colliders {
    None,
    /// Of what is selected, and of what is below it.
    #[default]
    Selection,
    All,
}

/// How the interface works. It is not part of the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// Of the handles that move and turn.
    pub axes: Axes,
    pub snapping: bool,
    pub snap: Snap,
    pub colliders: Colliders,
    /// Lines on the floor, one meter apart.
    pub grid: bool,
    /// What lights the picture of the scene, and the game that is played. A GPU
    /// that cannot trace rays draws the baked light, whatever this says.
    pub lighting: Lighting,
    /// How many pixels the picture of the scene, and the game, draw.
    pub resolution: Resolution,
    /// Who finds the others. Without DLSS it is Quilha, whatever this says.
    pub upscaler: Upscaler,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            axes: Axes::Object,
            snapping: false,
            snap: Snap::default(),
            colliders: Colliders::Selection,
            grid: false,
            lighting: Lighting::Baked,
            resolution: Resolution::Native,
            upscaler: Upscaler::Own,
        }
    }
}

/// Lines in the world around the colliders of an entity.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub entity: String,
    pub lines: Vec<[Vec3; 2]>,
}

/// What can be created from the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    Empty,
    Cube,
    Sphere,
    Plane,
    PointLight,
    SpotLight,
    Camera,
    Sun,
    Sky,
    Box2d,
    Ball2d,
    Walker2d,
    Camera2d,
}

impl Template {
    /// What a 2D scene is made of. Sprites come from the images.
    pub const FLAT: [Self; 5] = [
        Self::Empty,
        Self::Box2d,
        Self::Ball2d,
        Self::Walker2d,
        Self::Camera2d,
    ];

    pub const ALL: [Self; 13] = [
        Self::Empty,
        Self::Cube,
        Self::Sphere,
        Self::Plane,
        Self::PointLight,
        Self::SpotLight,
        Self::Camera,
        Self::Sun,
        Self::Sky,
        Self::Box2d,
        Self::Ball2d,
        Self::Walker2d,
        Self::Camera2d,
    ];

    /// Stable, for the names of controls.
    pub fn name(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Cube => "cube",
            Self::Sphere => "sphere",
            Self::Plane => "plane",
            Self::PointLight => "point-light",
            Self::SpotLight => "spot-light",
            Self::Camera => "camera",
            Self::Sun => "sun",
            Self::Sky => "sky",
            Self::Box2d => "box-2d",
            Self::Ball2d => "ball-2d",
            Self::Walker2d => "walker-2d",
            Self::Camera2d => "camera-2d",
        }
    }

    /// For `Command::Create`, with `at` on the floor: shapes rest on it, and
    /// lamps and cameras are above. Those of 2D scenes are just at `at`.
    pub fn components(self, at: Vec3) -> Vec<ComponentData> {
        let (height, data) = match self {
            Self::Empty => (0.0, None),
            Self::Cube => (0.5, Some(ComponentData::Shape(Shape::Cube))),
            Self::Sphere => (0.5, Some(ComponentData::Shape(Shape::Sphere))),
            Self::Plane => (0.0, Some(ComponentData::Shape(Shape::Plane))),
            Self::PointLight => (2.0, Some(ComponentKind::PointLight.default_data())),
            Self::SpotLight => (2.0, Some(ComponentKind::SpotLight.default_data())),
            Self::Camera => (1.5, Some(ComponentKind::Camera.default_data())),
            // They have no place.
            Self::Sun => return vec![ComponentKind::Sun.default_data()],
            Self::Sky => return vec![ComponentKind::Sky.default_data()],
            Self::Box2d => (0.0, Some(ComponentKind::BoxCollider2d.default_data())),
            Self::Ball2d => (0.0, Some(ComponentKind::BallCollider2d.default_data())),
            Self::Walker2d => (0.0, Some(ComponentKind::Walker2d.default_data())),
            Self::Camera2d => (0.0, Some(ComponentKind::Camera2d.default_data())),
        };
        let mut components = vec![placed(at + Vec3::Y * height)];
        components.extend(data);
        components
    }
}

/// A scene being edited, and how it is seen.
pub struct Editor {
    project: Project,
    document: Document,
    preview: Preview,
    selection: Option<String>,
    draft: Option<Draft>,
    typed: Option<Typed>,
    notices: Vec<Notice>,
    next_notice: u64,
    question: Option<Question>,
    /// What goes on once the scene is saved.
    after_save: Option<Edit>,
    requests: Vec<Request>,
    baking: bool,
    playing: bool,
    updating: Option<Updating>,
    /// The first one is being imported.
    imports: VecDeque<PathBuf>,
    fetching: Option<&'static Pack>,
    /// Grows when there may be other files of animations.
    library: u64,

    /// What someone else wrote over our changes, not settled yet.
    conflict: Option<Version>,
    /// What our changes may replace.
    kept: Option<Version>,
    /// What someone else wrote and could not be read, and the notices of it.
    rejected: Option<(Version, Range<u64>)>,
    /// The comments of this version may be lost.
    dropped_comments: Option<Version>,
    /// The file was deleted.
    missing: bool,

    /// Grows when the picture of the scene may have changed.
    revision: u64,
    /// By entity, until something changes.
    outlines: HashMap<String, Vec<[Vec3; 2]>>,
    /// The renderer has things of another scene.
    fresh: bool,
    /// The renderer has something.
    used: bool,
    /// Why the GPU of the picture cannot trace rays, if it cannot.
    no_rays: Option<String>,
    no_dlss: Option<String>,
    loading: bool,
    /// The models that failed, and whether each has a file.
    failed_models: BTreeMap<String, bool>,
    light_stale: bool,
    light_stamp: Option<(u64, SystemTime)>,
    materials: materials::Materials,

    pub view: View,
    pub options: Options,
    /// Of the interface. What was already told follows it.
    pub language: Language,
    /// A version that is not to be told about by itself.
    pub skipped_update: Option<Number>,
}

impl Editor {
    /// Starts with an empty scene that has no file.
    pub fn new(project: Project) -> Self {
        let document = Document::new();
        let mut preview = Preview::new(&document);
        let view = first_view(&document, &mut preview);
        Self {
            project,
            document,
            preview,
            selection: None,
            draft: None,
            typed: None,
            notices: Vec::new(),
            next_notice: 0,
            question: None,
            after_save: None,
            requests: Vec::new(),
            baking: false,
            playing: false,
            updating: None,
            imports: VecDeque::new(),
            fetching: None,
            library: 0,
            conflict: None,
            kept: None,
            rejected: None,
            dropped_comments: None,
            missing: false,
            revision: 0,
            outlines: HashMap::new(),
            fresh: false,
            used: false,
            no_rays: None,
            no_dlss: None,
            loading: false,
            failed_models: BTreeMap::new(),
            light_stale: true,
            light_stamp: None,
            materials: materials::Materials::default(),
            view,
            options: Options::default(),
            language: Language::Portuguese,
            skipped_update: None,
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn preview(&self) -> &Preview {
        &self.preview
    }

    /// Always the id of an entity of the document.
    pub fn selection(&self) -> Option<&str> {
        self.selection.as_deref()
    }

    pub fn draft(&self) -> Option<&Draft> {
        self.draft.as_ref()
    }

    pub fn typed(&self) -> Option<&Typed> {
        self.typed.as_ref()
    }

    /// From the oldest to the newest.
    pub fn notices(&self) -> &[Notice] {
        &self.notices
    }

    /// The texts of the notices, in the language of now.
    pub fn told(&self) -> Vec<&str> {
        let texts = self.notices.iter().map(|notice| &notice.text);
        texts.map(|text| text.get(self.language)).collect()
    }

    pub fn question(&self) -> Option<&Question> {
        self.question.as_ref()
    }

    /// Whether someone else changed the file and taking it would lose something
    /// from here: changes, or what can be redone. To settle it: `Reload`, `KeepMine` or `SaveAs`.
    pub fn conflict(&self) -> bool {
        self.conflict.is_some()
    }

    pub fn is_baking(&self) -> bool {
        self.baking
    }

    /// Why this computer cannot trace rays, or `None` if it can, or if no
    /// [`Workbench`](crate::Workbench) said yet.
    pub fn no_ray_tracing(&self) -> Option<&str> {
        self.no_rays.as_deref()
    }

    /// Of the GPU that draws the picture: a [`Workbench`](crate::Workbench) says
    /// it, and a test may say otherwise.
    pub fn set_no_ray_tracing(&mut self, reason: Option<&str>) {
        self.no_rays = reason.map(str::to_owned);
    }

    /// Why this computer has no DLSS, by the same rules.
    pub fn no_dlss(&self) -> Option<&str> {
        self.no_dlss.as_deref()
    }

    pub fn set_no_dlss(&mut self, reason: Option<&str>) {
        self.no_dlss = reason.map(str::to_owned);
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Whether models are still on their way.
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// Another number means that the scene has to be drawn again. It does not
    /// follow [`Self::view`].
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether leaving the scene now would lose something: what is not in the
    /// file, or what the file does not have anymore.
    pub fn has_unsaved(&self) -> bool {
        self.document.is_modified()
            || self.draft.is_some()
            || self.typed.is_some()
            || self.missing
            || self.kept.is_some()
            || self.rejected.is_some()
    }

    /// A component as shown: from the draft, or else from the document.
    pub fn component(&self, entity: &str, kind: ComponentKind) -> Option<&ComponentData> {
        let draft = self.draft.as_ref();
        draft
            .filter(|draft| draft.entity == entity && draft.component.kind() == kind)
            .map(|draft| &draft.component)
            .or_else(|| self.document.entity(entity)?.component(kind))
    }

    /// What the window has to do, once each.
    pub fn take_requests(&mut self) -> Vec<Request> {
        mem::take(&mut self.requests)
    }

    /// The end of a [`Request::Bake`]. The error is shown as it is.
    pub fn bake_ended(&mut self, result: Result<(), Message>) {
        self.baking = false;
        match result {
            Ok(()) => {
                self.light_stale = true;
                self.tell(Level::Info, note::BAKED);
            }
            Err(error) => self.tell(Level::Error, error),
        }
    }

    /// The end of a [`Request::Play`]. The error is shown as it is.
    pub fn play_ended(&mut self, result: Result<(), Message>) {
        self.playing = false;
        if let Err(error) = result {
            self.tell(Level::Error, error);
        }
    }

    /// The file that is being imported.
    pub fn importing(&self) -> Option<&Path> {
        self.imports.front().map(PathBuf::as_path)
    }

    /// The pack that is being downloaded, by its [`Pack::id`].
    pub fn fetching_pack(&self) -> Option<&'static str> {
        self.fetching.map(|pack| pack.id)
    }

    /// Another number each time that something was imported or downloaded.
    pub fn library_changes(&self) -> u64 {
        self.library
    }

    fn import(&mut self, file: PathBuf) {
        let end = file.extension().unwrap_or_default().to_ascii_lowercase();
        if !["fbx", "glb", "gltf"].iter().any(|known| end == *known) {
            return self.tell(Level::Error, note::NOT_IMPORTED);
        }
        if self.imports.contains(&file) {
            return;
        }
        self.imports.push_back(file);
        if self.imports.len() == 1 {
            self.next_import();
        }
    }

    fn next_import(&mut self) {
        let Some(file) = self.imports.front().cloned() else {
            return;
        };
        // Only the folder matters, and only a file can be asked for.
        let inside = format!("{}/x.clip", packs::FOLDER);
        match self.project.writable(&inside, "clip") {
            Ok(path) => {
                let to = path.parent().unwrap_or(Path::new("")).to_owned();
                self.requests.push(Request::Import { file, to });
            }
            Err(error) => {
                self.imports.clear();
                self.tell_project(&error);
            }
        }
    }

    /// The end of a [`Request::Import`].
    pub fn import_ended(&mut self, result: Result<(), Message>) {
        let Some(file) = self.imports.pop_front() else {
            return;
        };
        self.library += 1;
        match result {
            Ok(()) => {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                let told = Message::of(|language| texts::imported(language, &name));
                self.tell(Level::Info, told);
            }
            Err(error) => self.tell(Level::Error, error),
        }
        self.next_import();
    }

    fn fetch_pack(&mut self, id: &str) {
        let Some(pack) = Pack::by_id(id).filter(|_| self.fetching.is_none()) else {
            return;
        };
        match self.project.writable(&pack.place(), "clip") {
            // There already, whatever a list that is late may tell.
            Ok(to) if to.exists() => self.library += 1,
            Ok(to) => {
                self.fetching = Some(pack);
                self.requests.push(Request::FetchPack { pack, to });
            }
            Err(error) => self.tell_project(&error),
        }
    }

    /// The end of a [`Request::FetchPack`].
    pub fn pack_fetched(&mut self, result: Result<(), Message>) {
        self.fetching = None;
        self.library += 1;
        match result {
            Ok(()) => self.tell(Level::Info, note::PACK_FETCHED),
            Err(error) => self.tell(Level::Error, error),
        }
    }

    fn tell_project(&mut self, error: &ProjectError) {
        let told = Message::of(|language| texts::project_error(language, error));
        self.tell(Level::Error, told);
    }

    /// The entity with the model that `entity` is a part of: itself, the closest
    /// one above it or the first one below it.
    fn dressed(&self, entity: &str) -> Option<String> {
        let mut above = self.document.entity(entity);
        while let Some(record) = above {
            if record.component(ComponentKind::Model).is_some() {
                return Some(record.id.clone());
            }
            let parent = record.parent.as_deref();
            above = parent.and_then(|parent| self.document.entity(parent));
        }
        let has = |id: &String| {
            let record = self.document.entity(id);
            record.is_some_and(|it| it.component(ComponentKind::Model).is_some())
        };
        self.below(entity).into_iter().find(has)
    }

    /// The model of what is selected, from the folder of the project, if clips can
    /// move it.
    pub fn actor(&self) -> Option<String> {
        let entity = self.dressed(self.selection.as_deref()?)?;
        let record = self.document.entity(&entity)?;
        let Some(ComponentData::Model(model)) = record.component(ComponentKind::Model) else {
            return None;
        };
        let moves = self.preview.has_skeleton(&entity) == Some(true);
        let scene = self.document.path().filter(|_| moves)?;
        self.project.from_scene(scene, &model.path)
    }

    fn play_clip(&mut self, entity: &str, file: &str, clip: &str) {
        let Some(target) = self.dressed(entity) else {
            return self.tell(Level::Error, note::CLIP_NEEDS_MODEL);
        };
        // Unknown until it is loaded, and then its errors are told.
        if self.preview.has_skeleton(&target) == Some(false) {
            return self.tell(Level::Error, note::CLIP_NEEDS_MODEL);
        }
        let Some(scene) = self.document.path() else {
            return self.tell(Level::Error, note::CLIPS_NEED_FILE);
        };
        let path = match self.project.clips_path(scene, file) {
            Ok(path) => path,
            Err(error) => return self.tell_project(&error),
        };
        let now = |kind| self.document.entity(&target)?.component(kind).cloned();
        let component = if let Some(mut moves) = now(ComponentKind::Locomotion) {
            let field = match (packs::move_of(clip), packs::gesture_of(clip)) {
                (Some(field), _) => field,
                (None, Some(field)) => {
                    let gestures = now(ComponentKind::Gestures);
                    moves = gestures.unwrap_or_else(|| ComponentKind::Gestures.default_data());
                    field
                }
                (None, None) => return self.tell(Level::Error, note::CLIP_OF_NO_MOVE),
            };
            let text = FieldValue::Text(format!("{path}#{clip}"));
            // It has all of the fields that these tell.
            if moves.set_field(field, text).is_err() {
                return;
            }
            moves
        } else {
            let animation = match now(ComponentKind::Animation) {
                Some(ComponentData::Animation(animation)) => animation,
                _ => Animation::default(),
            };
            ComponentData::Animation(Animation {
                file: path,
                clip: clip.to_owned(),
                ..animation
            })
        };
        self.command(Command::SetComponent {
            entity: target.clone(),
            component,
        });
        self.selection = Some(target);
    }

    pub fn updating(&self) -> Option<&Updating> {
        self.updating.as_ref()
    }

    /// Looks for a new version, and only tells if there is one.
    pub fn look_quietly_for_update(&mut self) {
        self.requests.push(Request::LookForUpdate);
    }

    /// The end of a [`Request::LookForUpdate`].
    pub fn looked_for_update(&mut self, result: Result<Option<Release>, Message>) {
        let asked = self.updating == Some(Updating::Looking);
        match result {
            Ok(Some(release)) if asked || self.skipped_update != Some(release.number) => {
                // Not over one that is being fetched already.
                if asked || self.updating.is_none() {
                    self.updating = Some(Updating::Found(release));
                }
            }
            Ok(_) if asked => self.updating = Some(Updating::Current),
            Err(error) if asked => self.updating = Some(Updating::Failed(error)),
            Ok(_) | Err(_) => {}
        }
    }

    /// The end of a [`Request::FetchUpdate`], or why it could not be installed.
    pub fn update_fetched(&mut self, result: Result<(), Message>) {
        if !matches!(self.updating, Some(Updating::Fetching(_))) {
            return;
        }
        match result {
            Ok(()) => self.requests.push(Request::InstallUpdate),
            Err(error) => self.updating = Some(Updating::Failed(error)),
        }
    }

    fn update(&mut self, discard: bool) {
        let Some(Updating::Found(release)) = self.updating.clone() else {
            return;
        };
        if discard || !self.ask_unsaved(Edit::Update { discard: true }) {
            self.requests.push(Request::FetchUpdate(release.number));
            self.updating = Some(Updating::Fetching(release));
        }
    }

    /// Does one thing. What goes wrong becomes a notice, and changes nothing.
    pub fn perform(&mut self, edit: Edit) {
        // These may come along with what opened a question, as when a field loses
        // the focus, and leave it open.
        match edit {
            Edit::Draft { entity, component } => return self.show_draft(entity, component),
            Edit::Type {
                entity,
                place,
                text,
            } => return self.show_text(entity, place, text),
            Edit::Commit => {
                self.commit();
                return;
            }
            Edit::DraftMaterial(material) => {
                self.commit_text();
                self.commit_draft();
                return self.draft_material(material);
            }
            Edit::Cancel
                if self.draft.is_some()
                    || self.typed.is_some()
                    || self.material().is_some_and(OpenMaterial::is_draft) =>
            {
                return self.cancel();
            }
            Edit::Dismiss(id) => return self.notices.retain(|notice| notice.id != id),
            Edit::LookForUpdate => {
                self.updating = Some(Updating::Looking);
                return self.requests.push(Request::LookForUpdate);
            }
            Edit::SkipUpdate => {
                if let Some(Updating::Found(release)) = self.updating.take() {
                    self.skipped_update = Some(release.number);
                }
                return;
            }
            Edit::LeaveUpdate => {
                self.updating = None;
                return;
            }
            _ => {}
        }
        let question = self.question.take();
        if let Edit::Answer(answer) = edit {
            return self.answer(question, answer);
        }
        self.after_save = None;
        let discards = matches!(
            edit,
            Edit::New { discard: true, .. }
                | Edit::NewFlat { discard: true, .. }
                | Edit::Open { discard: true, .. }
                | Edit::Reload { discard: true }
                | Edit::Close { discard: true }
                | Edit::Update { discard: true }
        );
        if discards {
            self.cancel();
        } else if !self.commit() {
            // One has to see why what was typed was refused. A text is still there to
            // be lost, so leaving it behind asks.
            let goes_on = match edit {
                Edit::New { .. }
                | Edit::NewFlat { .. }
                | Edit::Open { .. }
                | Edit::Reload { .. }
                | Edit::Close { .. }
                | Edit::Update { .. } => self.typed.is_some(),
                Edit::Select(_) => self.typed.is_none(),
                _ => false,
            };
            if !goes_on {
                return;
            }
        }
        match edit {
            Edit::Command(command) => self.command(command),
            Edit::New { path, discard } => self.create(path, discard, false),
            Edit::NewFlat { path, discard } => self.create(path, discard, true),
            Edit::Open { path, discard } => self.open(path, discard),
            Edit::Save { overwrite } => {
                if overwrite {
                    self.keep_mine();
                }
                let done = self.save();
                self.go_on(done);
            }
            Edit::SaveAs { path, overwrite } => {
                let agreed = match question {
                    Some(Question::Replace { path, seen }) if overwrite => Some((path, seen)),
                    _ => None,
                };
                self.save_as(&path, agreed);
            }
            Edit::Reload { discard } => self.reload(discard),
            Edit::KeepMine => self.keep_mine(),
            Edit::Close { discard } => {
                if discard || !self.ask_unsaved(Edit::Close { discard: true }) {
                    self.requests.push(Request::Close);
                }
            }
            Edit::Select(entity) => {
                // The inspector is where one looks for what was just taken.
                if entity.is_some() && entity != self.selection {
                    self.close_material();
                }
                self.selection = entity.filter(|id| self.document.entity(id).is_some());
            }
            Edit::PlaceModel { model, at } => self.place_model(&model, at),
            Edit::PlaceImage { image, at } => self.place_image(&image, at),
            Edit::Import { file } => self.import(file),
            Edit::FetchPack(id) => self.fetch_pack(id),
            Edit::PlayClip { entity, file, clip } => self.play_clip(&entity, &file, &clip),
            Edit::OpenMaterial(path) => self.open_material(&path),
            Edit::CloseMaterial => self.close_material(),
            Edit::NewMaterial { path, material } => self.new_material(&path, &material),
            Edit::DuplicateMaterial => self.duplicate_material(),
            Edit::SetMaterial(material) => self.set_material(material),
            Edit::UndoMaterial => self.undo_material(),
            Edit::RedoMaterial => self.redo_material(),
            Edit::ApplyMaterial {
                entity,
                part,
                material,
            } => self.apply_material(&entity, part, &material),
            Edit::SwapMaterial { from, to } => self.swap_material(&from, &to),
            Edit::Add { entity, components } => self.add(entity, components),
            Edit::RetryModels => {
                self.preview.retry_models();
                self.loading = true;
            }
            Edit::Bake => self.bake(),
            Edit::Play => self.play(),
            Edit::StopPlay => {
                if self.playing {
                    self.requests.push(Request::StopPlay);
                }
            }
            Edit::Update { discard } => self.update(discard),
            // Done above.
            Edit::Draft { .. }
            | Edit::DraftMaterial(_)
            | Edit::Type { .. }
            | Edit::Commit
            | Edit::Cancel
            | Edit::Answer(_)
            | Edit::Dismiss(_)
            | Edit::LookForUpdate
            | Edit::SkipUpdate
            | Edit::LeaveUpdate => {}
        }
    }

    fn answer(&mut self, question: Option<Question>, answer: Answer) {
        let Some(question) = question.filter(|_| answer != Answer::No) else {
            self.after_save = None;
            return;
        };
        let done = match question {
            Question::Unsaved { then } if answer == Answer::Save => {
                if !self.commit() {
                    return;
                }
                self.after_save = Some(*then);
                self.save()
            }
            Question::Unsaved { then } => return self.perform(*then),
            Question::Replace { path, seen } => {
                let agreed = Some((path.clone(), seen));
                self.write_to(path, agreed)
            }
            Question::Comments { seen } => {
                self.dropped_comments = Some(seen);
                self.save()
            }
        };
        self.go_on(done);
    }

    /// After trying to save: does what waited for it, unless there is another
    /// question.
    fn go_on(&mut self, saved: bool) {
        if self.question.is_some() {
            return;
        }
        if let Some(edit) = self.after_save.take()
            && saved
        {
            self.perform(edit);
        }
    }

    // The draft and the text.

    fn show_draft(&mut self, entity: String, component: ComponentData) {
        self.commit_material();
        // One that was refused was already told.
        if self
            .typed
            .as_ref()
            .is_some_and(|typed| typed.problems.is_none())
        {
            self.commit_text();
        }
        let another = self.draft.as_ref().is_some_and(|draft| {
            draft.entity != entity || draft.component.kind() != component.kind()
        });
        if another {
            self.commit_draft();
        }
        if self.document.entity(&entity).is_none() {
            let error = Problem::UnknownEntity {
                id: entity,
                suggestion: None,
            };
            return self.refuse(&error.into());
        }
        let problems = self.document.check_component(&entity, &component).err();
        if problems.is_none() {
            self.preview.show(&entity, component.clone());
            self.redraw(&entity);
        }
        self.draft = Some(Draft {
            entity,
            component,
            problems,
        });
    }

    fn show_text(&mut self, entity: String, place: TextPlace, text: String) {
        self.commit_material();
        let another = self
            .typed
            .as_ref()
            .is_some_and(|typed| typed.entity != entity || typed.place != place);
        if another && !self.commit_text() {
            return;
        }
        // The same as before is not a change. As long as this is one, nothing is
        // taken from the disk, so what it is compared with is what one started from.
        let now = self.text(&entity, place);
        self.typed = now.is_some_and(|now| now != text).then_some(Typed {
            entity,
            place,
            text,
            problems: None,
        });
    }

    /// A text of the document.
    fn text(&self, entity: &str, place: TextPlace) -> Option<String> {
        let record = self.document.entity(entity)?;
        match place {
            TextPlace::Name => Some(record.name.clone()),
            TextPlace::Field(kind, field) => match record.component(kind)?.field(field)? {
                FieldValue::Text(text) => Some(text),
                _ => None,
            },
        }
    }

    /// Whether nothing was refused.
    fn commit(&mut self) -> bool {
        // One that is refused is told about, and is not of the scene.
        self.commit_material();
        let text = self.commit_text();
        self.commit_draft() && text
    }

    /// If it is refused, the text stays where it is.
    fn commit_text(&mut self) -> bool {
        let Some(typed) = self.typed.take() else {
            return true;
        };
        let entity = typed.entity.clone();
        let text = typed.text.clone();
        let command = match typed.place {
            TextPlace::Name => Command::Rename { entity, name: text },
            TextPlace::Field(kind, field) => {
                let record = self.document.entity(&entity);
                let component = record.and_then(|record| record.component(kind));
                let Some(mut component) = component.cloned() else {
                    return true;
                };
                if let Err(problem) = component.set_field(field, FieldValue::Text(text)) {
                    self.refuse(&problem.into());
                    return false;
                }
                Command::SetComponent { entity, component }
            }
        };
        match self.try_apply(command) {
            Ok(_) => true,
            Err(errors) => {
                self.refuse(&errors);
                self.typed = Some(Typed {
                    problems: Some(errors),
                    ..typed
                });
                false
            }
        }
    }

    /// Whether it was not refused.
    fn commit_draft(&mut self) -> bool {
        let Some(Draft {
            entity, component, ..
        }) = self.draft.take()
        else {
            return true;
        };
        // Back to what it was, or a handle that was taken and not pulled.
        let nothing = self.document.entity(&entity).is_some_and(|record| {
            let kind = component.kind();
            match record.component(kind) {
                Some(now) => *now == component,
                None => kind == ComponentKind::Transform && component == kind.default_data(),
            }
        });
        let done = nothing
            || self
                .apply(Command::SetComponent {
                    entity: entity.clone(),
                    component,
                })
                .is_some();
        self.preview.restore(&entity);
        self.redraw(&entity);
        done
    }

    fn cancel(&mut self) {
        self.typed = None;
        self.drop_material_draft();
        if let Some(draft) = self.draft.take() {
            self.preview.restore(&draft.entity);
            self.redraw(&draft.entity);
        }
    }

    /// An entity, and so what is below it, is somewhere else in the picture.
    fn redraw(&mut self, entity: &str) {
        for id in self.below(entity) {
            self.outlines.remove(&id);
        }
        self.revision += 1;
    }

    /// The ids of an entity and of everything below it.
    pub(crate) fn below(&self, entity: &str) -> Vec<String> {
        // The document has parents before their children.
        let mut found = HashSet::from([entity]);
        let mut ids = vec![entity.to_owned()];
        for record in self.document.entities() {
            if let Some(parent) = &record.parent
                && found.contains(parent.as_str())
            {
                found.insert(&record.id);
                ids.push(record.id.clone());
            }
        }
        ids
    }

    // The document.

    fn command(&mut self, command: Command) {
        if matches!(command, Command::Load { .. } | Command::Save { .. }) {
            return self.tell(Level::Error, note::NOT_A_COMMAND);
        }
        if let Some(commands) = self.moved_with_bones(&command) {
            return match commands {
                Ok((entity, commands)) => self.apply_together(commands, &entity),
                Err(errors) => self.refuse(&errors),
            };
        }
        let makes = matches!(command, Command::Create { .. } | Command::Duplicate { .. });
        let deletes = matches!(command, Command::Delete { .. });
        // From the selection up.
        let mut above = Vec::new();
        let mut next = self.selection.as_deref();
        while let Some(id) = next {
            above.push(id.to_owned());
            next = self
                .document
                .entity(id)
                .and_then(|record| record.parent.as_deref());
        }
        let Some(changed) = self.apply(command) else {
            return;
        };
        if makes {
            // What was asked for comes before what is below it.
            self.selection = changed.into_iter().next();
        } else if deletes {
            let mut above = above.into_iter();
            self.selection = above.find(|id| self.document.entity(id).is_some());
        }
    }

    /// The ids that changed, or `None` if it was refused.
    fn apply(&mut self, command: Command) -> Option<Vec<String>> {
        let result = self.try_apply(command);
        result.inspect_err(|errors| self.refuse(errors)).ok()
    }

    /// As [`Self::apply`], without telling the errors.
    fn try_apply(&mut self, command: Command) -> Result<Vec<String>, SceneErrors> {
        let changed = self.document.apply(command)?.changed;
        // What was wrong with them may not be so anymore.
        self.notices.retain(|notice| {
            let entity = notice.entity.as_ref();
            entity.is_none_or(|entity| !changed.contains(entity))
        });
        self.scene_was_last();
        self.follow_document();
        Ok(changed)
    }

    fn follow_document(&mut self) {
        self.preview.sync(&self.document);
        // It became 2D or 3D.
        if self.is_flat() != self.view.is_flat() {
            self.view = first_view(&self.document, &mut self.preview);
        }
        self.outlines.clear();
        self.revision += 1;
        let document = &self.document;
        self.selection.take_if(|id| document.entity(id).is_none());
        self.typed
            .take_if(|typed| document.entity(&typed.entity).is_none());
    }

    fn place_model(&mut self, model: &str, at: Vec3) {
        let Some(scene) = self.document.path() else {
            return self.tell(Level::Error, note::MODEL_NEEDS_FILE);
        };
        let path = match self.project.model_path(scene, model) {
            Ok(path) => path,
            Err(error) => {
                return self.tell(
                    Level::Error,
                    Message::of(|language| texts::project_error(language, &error)),
                );
            }
        };
        let name = Path::new(model).file_stem().unwrap_or_default();
        self.command(Command::Create {
            id: None,
            name: name.to_string_lossy().into_owned(),
            parent: None,
            components: vec![placed(at), ComponentData::Model(Model { path })],
        });
    }

    /// Whether the scene is 2D: it has a `Camera2d`.
    pub fn is_flat(&self) -> bool {
        is_flat(&self.document)
    }

    /// What can be created now: what would not be refused for being of the
    /// other kind of scene. Sprites are not here, as they need an image.
    pub fn templates(&self) -> Vec<Template> {
        if self.is_flat() {
            return Template::FLAT.to_vec();
        }
        let mut templates: Vec<Template> = Template::ALL
            .into_iter()
            .filter(|template| !Template::FLAT.contains(template) || *template == Template::Empty)
            .collect();
        // With nothing of 3D in it, the scene can still become 2D.
        let camera = Template::Camera2d;
        let becomes = self.document.clone().apply(Command::Create {
            id: None,
            name: camera.name().to_owned(),
            parent: None,
            components: camera.components(Vec3::ZERO),
        });
        if becomes.is_ok() {
            templates.push(camera);
        }
        templates
    }

    /// The `Sprite` for an image of the project, as tall as its shape asks.
    /// `None` if there is a notice about why it cannot be.
    pub(crate) fn sprite_of(&mut self, image: &str) -> Option<Sprite> {
        let Some(scene) = self.document.path() else {
            self.tell(Level::Error, note::IMAGE_NEEDS_FILE);
            return None;
        };
        match self.project.image_path(scene, image) {
            Ok(path) => Some(self.shaped(Sprite {
                image: path,
                ..Sprite::default()
            })),
            Err(error) => {
                self.tell(
                    Level::Error,
                    Message::of(|language| texts::project_error(language, &error)),
                );
                None
            }
        }
    }

    /// The same sprite, as tall as the shape of one frame of its image asks.
    pub(crate) fn shaped(&self, mut sprite: Sprite) -> Sprite {
        let folder = self.document.path().and_then(Path::parent);
        let file = folder.unwrap_or(Path::new("")).join(&sprite.image);
        // One that cannot be read is told about when it is drawn.
        if let Some(size) = flat::png_size(&file) {
            sprite.height = flat::height_of(&sprite, size);
        }
        sprite
    }

    fn place_image(&mut self, image: &str, at: Vec3) {
        let Some(sprite) = self.sprite_of(image) else {
            return;
        };
        let name = Path::new(image).file_stem().unwrap_or_default();
        // In a 3D scene it stands on the floor, as shapes do.
        let above = if self.is_flat() {
            0.0
        } else {
            sprite.height * 0.5
        };
        self.command(Command::Create {
            id: None,
            name: name.to_string_lossy().into_owned(),
            parent: None,
            components: vec![placed(at + Vec3::Y * above), ComponentData::Sprite(sprite)],
        });
    }

    fn add(&mut self, entity: String, components: Vec<ComponentData>) {
        let commands = adding(&entity, components);
        self.apply_together(commands, &entity);
    }

    /// What gives an entity another parent and leaves it where it is seen, if there
    /// is a bone in the way: the document does not know where the bones are.
    fn moved_with_bones(
        &self,
        command: &Command,
    ) -> Option<Result<(String, Vec<Command>), SceneErrors>> {
        let Command::Reparent {
            entity,
            parent,
            keep_place: true,
        } = command
        else {
            return None;
        };
        let has = |id: &str, kind| {
            let record = self.document.entity(id);
            record.is_some_and(|record| record.component(kind).is_some())
        };
        let is_held = |id: Option<&str>| {
            let mut next = id;
            while let Some(id) = next {
                if has(id, ComponentKind::Attach) {
                    return true;
                }
                let record = self.document.entity(id);
                next = record.and_then(|record| record.parent.as_deref());
            }
            false
        };
        let held = has(entity, ComponentKind::Attach);
        let takes = parent.as_deref();
        // From hand to hand, it stays as it is in the hand.
        let hand =
            |id| has(id, ComponentKind::Model) && self.preview.has_skeleton(id) != Some(false);
        if held && takes.is_some_and(hand) {
            return None;
        }
        if !is_held(Some(entity)) && !is_held(takes) {
            return None;
        }
        let world = self.preview.matrix(entity)?;
        let above = match takes {
            Some(parent) => self.preview.matrix(parent)?,
            None => Mat4::IDENTITY,
        };
        let place = match Transform::below(above, world) {
            Ok(place) => place,
            Err(problem) => {
                return Some(Err(SceneErrors(vec![SceneError {
                    entity: Some(entity.clone()),
                    ..problem.into()
                }])));
            }
        };
        // It is let go of: nothing else can hold it.
        let release = held.then(|| Command::RemoveComponent {
            entity: entity.clone(),
            component: ComponentKind::Attach,
        });
        let mut commands: Vec<Command> = release.into_iter().collect();
        commands.extend([
            Command::Reparent {
                entity: entity.clone(),
                parent: parent.clone(),
                keep_place: false,
            },
            Command::SetComponent {
                entity: entity.clone(),
                component: ComponentData::Transform(place),
            },
        ]);
        Some(Ok((entity.clone(), commands)))
    }

    /// Edits of an entity, as one step to undo.
    fn apply_together(&mut self, commands: Vec<Command>, entity: &str) {
        if let Err(error) = self.document.apply_as_one(commands) {
            return self.refuse(&error.errors);
        }
        self.notices
            .retain(|notice| notice.entity.as_deref() != Some(entity));
        self.scene_was_last();
        self.follow_document();
    }

    // Files.

    /// Whether it has to be asked first, because something would be lost.
    fn ask_unsaved(&mut self, then: Edit) -> bool {
        let unsaved = self.has_unsaved();
        if unsaved {
            let then = Box::new(then);
            self.question = Some(Question::Unsaved { then });
        }
        unsaved
    }

    fn create(&mut self, path: String, discard: bool, flat: bool) {
        let path = with_extension(path);
        let file = match self.project.writable(&path, "ron") {
            Ok(file) => file,
            Err(error) => {
                return self.tell(
                    Level::Error,
                    Message::of(|language| texts::project_error(language, &error)),
                );
            }
        };
        if file.exists() {
            return self.tell(
                Level::Error,
                Message::of(|language| texts::already_there(language, &path)),
            );
        }
        let then = if flat {
            Edit::NewFlat {
                path,
                discard: true,
            }
        } else {
            Edit::New {
                path,
                discard: true,
            }
        };
        if discard || !self.ask_unsaved(then) {
            if !flat {
                return self.replace_document(Document::new_at(file));
            }
            // Not a change to undo: it is how the scene starts.
            let name = texts::template(Template::Camera2d).get(self.language);
            let start = format!(
                "(version: 1, entities: [(id: \"camera\", name: {name:?}, \
                 components: [Transform(), Camera2d()])])"
            );
            match Document::from_text(&start, &file) {
                Ok(document) => self.replace_document(document),
                Err(errors) => self.refuse(&errors),
            }
        }
    }

    fn open(&mut self, path: String, discard: bool) {
        let file = match self.project.existing(&path) {
            Ok(file) => file,
            Err(error) => {
                return self.tell(
                    Level::Error,
                    Message::of(|language| texts::project_error(language, &error)),
                );
            }
        };
        let then = Edit::Open {
            path,
            discard: true,
        };
        if !discard && self.ask_unsaved(then) {
            return;
        }
        match Document::open(file) {
            Ok(document) => {
                let outside = self.project.check_references(&document);
                self.replace_document(document);
                if let Err(errors) = outside {
                    self.tell_errors(Level::Warning, &errors);
                }
            }
            Err(errors) => self.refuse(&errors),
        }
    }

    fn replace_document(&mut self, document: Document) {
        self.document = document;
        let old = std::mem::replace(&mut self.preview, Preview::new(&self.document));
        self.preview.replace(old);
        let fly = self.view.fly;
        self.view = first_view(&self.document, &mut self.preview);
        self.view.fly = fly;
        self.selection = None;
        self.draft = None;
        self.typed = None;
        self.notices.clear();
        self.settle();
        self.outlines.clear();
        self.revision += 1;
        self.fresh = self.used;
        self.light_stale = true;
    }

    /// The file and the document agree again.
    fn settle(&mut self) {
        if let Some((_, told)) = self.rejected.take() {
            self.notices.retain(|notice| !told.contains(&notice.id));
        }
        self.conflict = None;
        self.kept = None;
        self.dropped_comments = None;
        self.missing = false;
        self.forget(&[note::CONFLICT, note::MISSING]);
    }

    fn keep_mine(&mut self) {
        if self.conflict.is_some() {
            self.kept = self.conflict.take();
            self.forget(&[note::CONFLICT]);
        }
    }

    /// Takes away the notices of what is not so anymore.
    fn forget(&mut self, texts: &[Text]) {
        let gone: Vec<Message> = texts.iter().map(|&text| text.into()).collect();
        self.notices.retain(|notice| !gone.contains(&notice.text));
    }

    fn reload(&mut self, discard: bool) {
        if self.document.disk_state() == DiskState::NoFile {
            return self.tell(Level::Error, note::NOTHING_TO_RELOAD);
        }
        if discard || !self.ask_unsaved(Edit::Reload { discard: true }) {
            self.take_from_disk();
        }
    }

    /// Whether the file could be read. If not, the scene stays as it is.
    fn take_from_disk(&mut self) -> bool {
        let Some(path) = self.document.path().map(Path::to_owned) else {
            return false;
        };
        let load = Command::Load {
            path,
            discard_changes: true,
        };
        if self.apply(load).is_none() {
            return false;
        }
        self.settle();
        self.tell(Level::Info, note::RELOADED);
        true
    }

    /// Whether the scene is in its file. If not, there is a notice, a question or
    /// a conflict about it.
    fn save(&mut self) -> bool {
        let Some(path) = self.document.path().map(Path::to_owned) else {
            self.tell(Level::Error, note::NO_PATH);
            return false;
        };
        let state = self.document.disk_state();
        match state {
            DiskState::NoFile => return self.write_to(path, None),
            DiskState::Missing => return self.write(None, false),
            DiskState::Same if !self.document.is_modified() => {
                self.settle();
                self.tell(Level::Info, note::NOTHING_TO_SAVE);
                return true;
            }
            DiskState::Same | DiskState::Changed => {}
        }
        let found = match Version::read(&path) {
            Ok(found) => found,
            Err(error) => {
                self.tell(
                    Level::Error,
                    Message::of(|language| texts::unreadable(language, &path, &error)),
                );
                return false;
            }
        };
        let changed = state == DiskState::Changed;
        if changed && self.kept.as_ref() != Some(&found) {
            self.kept = None;
            self.conflict = Some(found);
            self.tell(Level::Warning, note::CONFLICT);
            return false;
        }
        if found.has_comments() && self.dropped_comments.as_ref() != Some(&found) {
            self.question = Some(Question::Comments { seen: found });
            return false;
        }
        self.write(None, changed)
    }

    fn save_as(&mut self, path: &str, agreed: Option<(PathBuf, Version)>) {
        let path = with_extension(path.to_owned());
        let file = match self.project.writable(&path, "ron") {
            Ok(file) => file,
            Err(error) => {
                return self.tell(
                    Level::Error,
                    Message::of(|language| texts::project_error(language, &error)),
                );
            }
        };
        let own = self.document.path().is_some_and(|own| {
            // Two names may lead to one file.
            let real = |path| fs::canonicalize(path).ok();
            own == file || real(own).is_some_and(|own| real(&file) == Some(own))
        });
        if own && self.document.disk_state() != DiskState::NoFile {
            self.save();
        } else {
            self.write_to(file, agreed);
        }
    }

    /// Saves to a file that the document did not come from.
    fn write_to(&mut self, path: PathBuf, agreed: Option<(PathBuf, Version)>) -> bool {
        match Version::read(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => self.write(Some(path), false),
            Err(error) => {
                self.tell(
                    Level::Error,
                    Message::of(|language| texts::unreadable(language, &path, &error)),
                );
                false
            }
            Ok(seen) => {
                let shown = (path, seen);
                if agreed.as_ref() == Some(&shown) {
                    return self.write(Some(shown.0), true);
                }
                let (path, seen) = shown;
                self.question = Some(Question::Replace { path, seen });
                false
            }
        }
    }

    fn write(&mut self, path: Option<PathBuf>, overwrite: bool) -> bool {
        let before = self.document.path().map(Path::to_owned);
        let target = path.as_ref().or(before.as_ref());
        if let Some(folder) = target.and_then(|path| path.parent())
            && let Err(error) = fs::create_dir_all(folder)
        {
            self.tell(
                Level::Error,
                Message::of(|language| texts::cannot_create_folder(language, folder, &error)),
            );
            return false;
        }
        if self.apply(Command::Save { path, overwrite }).is_none() {
            return false;
        }
        self.settle();
        let after = self.document.path().map(Path::to_owned);
        if let Some(path) = &after {
            self.tell(
                Level::Info,
                Message::of(|language| texts::saved(language, path)),
            );
        }
        if after != before {
            self.light_stale = true;
            self.warn_about_models();
        }
        true
    }

    /// In another folder, the paths of models and materials mean something else.
    fn warn_about_models(&mut self) {
        let folder = self.document.path().and_then(Path::parent);
        let folder = folder.unwrap_or(Path::new("")).to_owned();
        let mut users: BTreeMap<String, usize> = BTreeMap::new();
        for record in self.document.entities() {
            if let Some(ComponentData::Model(model)) = record.component(ComponentKind::Model)
                && !folder.join(&model.path).is_file()
            {
                *users.entry(model.path.clone()).or_default() += 1;
            }
        }
        for (path, users) in users {
            self.tell(
                Level::Warning,
                Message::of(|language| texts::model_left_behind(language, &path, users)),
            );
        }
        let mut users: BTreeMap<String, usize> = BTreeMap::new();
        for record in self.document.entities() {
            if let Some(ComponentData::Surface(surface)) = record.component(ComponentKind::Surface)
            {
                let lost = surface.paths().filter(|path| !folder.join(path).is_file());
                for path in lost.collect::<std::collections::BTreeSet<_>>() {
                    *users.entry(path.to_owned()).or_default() += 1;
                }
            }
        }
        for (path, users) in users {
            self.tell(
                Level::Warning,
                Message::of(|language| texts::material_left_behind(language, &path, users)),
            );
        }
    }

    /// Looks at the disk, for about once per second: takes what someone else
    /// wrote, or reports a conflict if that would lose something from here. Waits
    /// while a value is being changed or something is asked. Returns whether there is something new
    /// to show.
    pub fn poll_disk(&mut self) -> bool {
        let shown = |editor: &Self| {
            (
                editor.revision,
                editor.next_notice,
                editor.notices.len(),
                editor.conflict.is_some(),
                editor.has_unsaved(),
                editor.light_stale,
            )
        };
        let before = shown(self);
        self.look_at_disk();
        self.look_at_materials();
        shown(self) != before
    }

    fn look_at_disk(&mut self) {
        if self.draft.is_some() || self.question.is_some() {
            return;
        }
        if light_stamp(&self.document) != self.light_stamp {
            self.light_stale = true;
        }
        match self.document.disk_state() {
            DiskState::NoFile => return,
            DiskState::Same => return self.settle(),
            DiskState::Missing => {
                if !self.missing {
                    self.settle();
                    self.missing = true;
                    self.tell(Level::Warning, note::MISSING);
                }
                return;
            }
            DiskState::Changed => {}
        }
        // Someone may be writing it right now: then the next time will do.
        let Some(Ok(found)) = self.document.path().map(Version::read) else {
            return;
        };
        if self.kept.as_ref() == Some(&found) {
            return;
        }
        let loses = self.document.is_modified() || self.document.can_redo() || self.typed.is_some();
        if loses {
            if self.missing {
                self.settle();
            }
            self.kept = None;
            self.conflict = Some(found);
            return;
        }
        if self
            .rejected
            .as_ref()
            .is_some_and(|(seen, _)| *seen == found)
        {
            return;
        }
        let first = self.next_notice;
        if !self.take_from_disk() {
            self.settle();
            self.rejected = Some((found, first..self.next_notice));
        }
    }

    // Light and play.

    fn bake(&mut self) {
        if self.baking {
            return self.tell(Level::Info, note::ALREADY_BAKING);
        }
        if self.is_flat() {
            return self.tell(Level::Error, note::NOTHING_TO_BAKE_FLAT);
        }
        if self.light_status() == LightStatus::NotUsed {
            return self.tell(Level::Error, note::NOTHING_TO_BAKE);
        }
        if self.has_unsaved() || self.document.disk_state() == DiskState::NoFile {
            self.after_save = Some(Edit::Bake);
            let done = self.save();
            return self.go_on(done);
        }
        self.baking = true;
        self.requests.push(Request::Bake(self.document.clone()));
    }

    fn play(&mut self) {
        if self.playing {
            return;
        }
        // The free camera that it tells about is of 3D scenes.
        if !has_walker(&self.document) && !self.is_flat() {
            self.tell(Level::Info, note::NO_WALKER);
        }
        self.playing = true;
        self.requests.push(Request::Play(self.document.clone()));
    }

    /// Whether the baked light is of the scene as it is in the document.
    pub fn light_status(&self) -> LightStatus {
        self.preview.light_status(&self.document)
    }

    // The picture.

    /// Brings to the renderer what the scene needs: call it before every picture.
    /// Returns whether there is still something on its way. After another scene
    /// is opened, `renderer` is replaced, since it never lets go of what it has.
    ///
    /// It has to draw in [`OffscreenTarget::FORMAT`]. Only what stops the editor
    /// is an error.
    pub fn load(&mut self, gpu: &Gpu, renderer: &mut Renderer) -> Result<bool, EngineError> {
        if mem::take(&mut self.fresh) {
            *renderer = Renderer::new(gpu, OffscreenTarget::FORMAT);
        }
        self.used = true;
        if mem::take(&mut self.light_stale) {
            self.light_stamp = light_stamp(&self.document);
            self.revision += 1;
            match self.preview.reload_light(gpu, renderer) {
                Err(
                    error @ (EngineError::Light(_)
                    | EngineError::Render(RenderError::InvalidLight(_))),
                ) => self.tell(
                    Level::Warning,
                    Message::of(|language| texts::bad_light(language, &error)),
                ),
                result => result?,
            }
        }
        self.show_open_material(gpu, renderer)?;
        let loading = self.preview.load(gpu, renderer)?;
        if loading || self.loading {
            // A `MeshCollider` has no lines until its model comes.
            self.outlines.clear();
            self.revision += 1;
        }
        self.loading = loading;
        self.look_at_failed_models();
        Ok(loading)
    }

    /// Only once for each: the disk is not for every frame.
    fn look_at_failed_models(&mut self) {
        let errors = self.preview.model_errors();
        self.failed_models
            .retain(|path, _| errors.contains_key(path));
        let folder = self.document.path().and_then(Path::parent);
        for path in errors.keys() {
            if !self.failed_models.contains_key(path) {
                let file = folder.unwrap_or(Path::new("")).join(path);
                self.failed_models.insert(path.clone(), file.exists());
            }
        }
    }

    /// Why each model, animation, image and material that failed is not in the picture, in the language of now.
    pub fn model_problems(&self) -> Vec<String> {
        let errors = self.preview.model_errors().iter();
        let models = errors.map(|(path, error)| match self.failed_models.get(path) {
            Some(false) => texts::model_missing(self.language, path),
            _ => texts::model_error(self.language, path, error),
        });
        let images = self.preview.image_errors().into_iter();
        let images = images.map(|(path, error)| texts::image_error(self.language, path, error));
        let clips = self.preview.clip_errors().iter();
        let clips = clips.map(|((_, file), error)| texts::clips_error(self.language, file, error));
        let materials = self.preview.material_errors().iter();
        let materials = materials.map(|(path, error)| {
            texts::material_error(self.language, path, &self.project.hide_root(error))
        });
        models.chain(clips).chain(images).chain(materials).collect()
    }

    /// What to draw, through the camera of the editor.
    pub fn scene(&mut self) -> render::Scene {
        self.preview.scene(Some(self.view.camera))
    }

    /// Moves the camera of the editor.
    pub fn fly(&mut self, input: &Input, dt: f32) {
        self.view.fly(input, dt);
    }

    /// Shows the selection, or the whole scene without one.
    pub fn frame(&mut self, aspect: f32) {
        let ids = match &self.selection {
            Some(entity) => self.below(entity),
            None => all_ids(&self.document),
        };
        if let Some((low, high)) = around(&self.document, &self.preview, &ids) {
            self.view.frame(low, high, aspect);
        }
    }

    /// The entity under a point of the picture.
    pub fn pick(&self, at: Vec2, viewport: Vec2) -> Option<String> {
        let ray = self.view.ray(at, viewport);
        let found = self.preview.pick(ray).map(|(entity, _)| entity);
        if found.is_some() || !self.view.is_flat() {
            return found;
        }
        // What has no picture: the last one is over the others.
        let point = ray.origin.truncate();
        let mut records = self.document.entities().iter().rev();
        let hit = records.find(|record| {
            let Some(matrix) = self.preview.matrix(&record.id) else {
                return false;
            };
            record.component(ComponentKind::Sprite).is_none()
                && record
                    .components
                    .iter()
                    .any(|data| flat::contains(data, matrix, point))
        });
        hit.map(|record| record.id.clone())
    }

    /// Where to label what has a place and nothing to see there: lamps, cameras,
    /// boxes of light and characters.
    pub fn markers(&self) -> Vec<(&str, Vec3)> {
        let unseen = [
            ComponentKind::Camera,
            ComponentKind::PointLight,
            ComponentKind::SpotLight,
            ComponentKind::LightVolume,
            ComponentKind::ReflectionProbe,
            ComponentKind::Walker,
            ComponentKind::Camera2d,
            ComponentKind::Walker2d,
        ];
        let seen = [
            ComponentKind::Shape,
            ComponentKind::Model,
            ComponentKind::Sprite,
        ];
        let records = self.document.entities().iter();
        records
            .filter(|record| {
                let has = |kinds: &[ComponentKind]| {
                    kinds.iter().any(|&kind| record.component(kind).is_some())
                };
                has(&unseen) && !has(&seen)
            })
            .filter_map(|record| {
                let matrix = self.preview.matrix(&record.id)?;
                // Of a 2D camera, at the corner of its frame: its middle is
                // over what it looks at.
                let place = match record.component(ComponentKind::Camera2d) {
                    Some(ComponentData::Camera2d(lens)) => flat::frame(matrix, lens.height)[3],
                    _ => matrix.w_axis.truncate(),
                };
                Some((record.id.as_str(), place))
            })
            .collect()
    }

    /// Where a new thing goes: on the floor, at `y` 0, under a point of the
    /// picture or under its middle; if the floor is not there, in front of the
    /// camera.
    pub fn place_at(&self, at: Option<Vec2>, viewport: Vec2, snap: Option<Snap>) -> Vec3 {
        let ray = self.view.ray(at.unwrap_or(viewport * 0.5), viewport);
        let neat = Snap {
            meters: NEAT,
            ..Snap::default()
        };
        if self.view.is_flat() {
            return snap.unwrap_or(neat).place(ray.origin.with_z(0.0));
        }
        let distance = -ray.origin.y / ray.direction.y;
        let point = if distance > 0.0 && distance < FLOOR_REACH {
            let point = ray.origin + ray.direction * distance;
            Vec3::new(point.x, 0.0, point.z)
        } else {
            ray.origin + ray.direction * IN_FRONT
        };
        snap.unwrap_or(neat).place(point)
    }

    /// The steps in use now. `inverted` while Ctrl is held.
    pub fn snap(&self, inverted: bool) -> Option<Snap> {
        (self.options.snapping != inverted).then_some(self.options.snap)
    }

    /// The handles of the selection. What they give goes in an [`Edit::Draft`]
    /// of its `Transform`, which it gets if it has none.
    pub fn gizmo(&self, viewport: Vec2) -> Option<Gizmo> {
        Gizmo::new(self.subject()?, &self.view, viewport)
    }

    /// The same as the handles do, for the keyboard.
    pub fn frame_of_selection(&self) -> Option<Frame> {
        Frame::new(self.subject()?)
    }

    fn subject(&self) -> Option<Subject> {
        let record = self.document.entity(self.selection.as_deref()?)?;
        let transform = match self.component(&record.id, ComponentKind::Transform) {
            Some(ComponentData::Transform(transform)) => transform.clone(),
            _ => Transform::default(),
        };
        Some(Subject {
            transform,
            parent: self.above(&record.id),
            turns: if self.is_flat() {
                Turns::of(record).flat()
            } else {
                Turns::of(record)
            },
            bounds: self.sized_bounds(record),
            axes: self.options.axes,
        })
    }

    /// From the parent of an entity to the world, as shown.
    pub(crate) fn above(&self, entity: &str) -> Mat4 {
        self.preview.above(entity).unwrap_or(Mat4::IDENTITY)
    }

    /// The corners that `scale` moves, before the `Transform` of the entity: of
    /// what is seen, of a box of light or of a solid box, or of all that is below
    /// it. A lamp, a camera or a character has no size to change.
    fn sized_bounds(&self, record: &EntityRecord) -> Option<(Vec3, Vec3)> {
        let has = |kind| record.component(kind).is_some();
        if let Some(bounds) = self.preview.bounds(&record.id) {
            return Some(bounds);
        }
        if has(ComponentKind::LightVolume) || has(ComponentKind::ReflectionProbe) {
            return Some((Vec3::splat(-0.5), Vec3::splat(0.5)));
        }
        let unsized_kinds = [
            ComponentKind::PointLight,
            ComponentKind::SpotLight,
            ComponentKind::Camera,
            ComponentKind::Walker,
        ];
        if unsized_kinds.into_iter().any(has) {
            return None;
        }
        if has(ComponentKind::Camera2d) || has(ComponentKind::Walker2d) {
            return None;
        }
        if let Some(bounds) = record.components.iter().find_map(flat::own_bounds) {
            return Some(bounds);
        }
        if let Some(ComponentData::BoxCollider(solid)) =
            record.component(ComponentKind::BoxCollider)
        {
            let half = Vec3::from_array(solid.size) * 0.5;
            let center = Vec3::from_array(solid.offset);
            return Some((center - half, center + half));
        }
        let inverse = self.preview.matrix(&record.id)?.inverse();
        let below = self.below(&record.id);
        let boxes = below.iter().filter_map(|id| {
            let bounds = self.preview.bounds(id)?;
            Some(corners_around(inverse * self.preview.matrix(id)?, bounds))
        });
        boxes
            .reduce(join)
            .filter(|(low, high)| low.is_finite() && high.is_finite())
    }

    /// The colliders that [`Options::colliders`] asks for. They take long to work
    /// out, so they are kept until something changes.
    pub fn outlines(&mut self) -> Vec<Outline> {
        let mut ids = match (self.options.colliders, &self.selection) {
            (Colliders::All, _) => all_ids(&self.document),
            (Colliders::Selection, Some(entity)) => self.below(entity),
            (Colliders::Selection, None) => Vec::new(),
            (Colliders::None, _) => return Vec::new(),
        };
        // In a 2D scene, what has no picture would not be there at all.
        if self.options.colliders == Colliders::Selection && self.is_flat() {
            let unseen = self.document.entities().iter().filter(|record| {
                record.component(ComponentKind::Sprite).is_none() && !ids.contains(&record.id)
            });
            let unseen: Vec<String> = unseen.map(|record| record.id.clone()).collect();
            ids.extend(unseen);
        }
        ids.into_iter()
            .filter_map(|entity| {
                let known = self.outlines.entry(entity.clone());
                let lines = known.or_insert_with(|| {
                    let mut lines = self.preview.collider_lines(&entity);
                    let record = self.document.entity(&entity);
                    let draft = self.draft.as_ref().filter(|draft| draft.entity == entity);
                    if let (Some(record), Some(matrix)) = (record, self.preview.matrix(&entity)) {
                        for data in &record.components {
                            let drawn = draft
                                .map(|draft| &draft.component)
                                .filter(|drawn| drawn.kind() == data.kind());
                            flat::outline(drawn.unwrap_or(data), matrix, &mut lines);
                        }
                    }
                    lines
                });
                (!lines.is_empty()).then(|| Outline {
                    entity,
                    lines: lines.clone(),
                })
            })
            .collect()
    }

    // Notices.

    fn tell(&mut self, level: Level, text: impl Into<Message>) {
        self.add_notice(Notice {
            id: 0,
            level,
            text: text.into(),
            entity: None,
            problem: None,
        });
    }

    fn refuse(&mut self, errors: &SceneErrors) {
        self.tell_errors(Level::Error, errors);
    }

    fn tell_errors(&mut self, level: Level, errors: &SceneErrors) {
        for error in &errors.0 {
            self.add_notice(Notice {
                id: 0,
                level,
                text: Message::of(|language| texts::error(language, error)),
                entity: error.entity.clone(),
                problem: Some(error.problem.clone()),
            });
        }
    }

    /// It gets another id.
    fn add_notice(&mut self, notice: Notice) {
        // Told again, it is only moved to the end.
        self.notices.retain(|old| old.text != notice.text);
        self.notices.push(Notice {
            id: self.next_notice,
            ..notice
        });
        self.next_notice += 1;
        if self.notices.len() > MAX_NOTICES {
            self.notices.remove(0);
        }
    }
}

impl Version {
    fn read(path: &Path) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?.take(MAX_BYTES).read_to_end(&mut bytes)?;
        Ok(Self(bytes))
    }

    /// Whether there is a RON comment, which is not one inside of a text.
    fn has_comments(&self) -> bool {
        let mut rest = self.0.as_slice();
        while let Some(&byte) = rest.first() {
            if rest.starts_with(b"//") || rest.starts_with(b"/*") {
                return true;
            }
            let hashes = rest[1..].iter().take_while(|&&b| b == b'#').count();
            let skip = if byte == b'r' && rest.get(1 + hashes) == Some(&b'"') {
                // r#"..."#, which ends with as many of them.
                let mut end = vec![b'"'];
                end.resize(1 + hashes, b'#');
                let text = &rest[2 + hashes..];
                let length = text.windows(end.len()).position(|part| part == end);
                length.map_or(rest.len(), |length| 2 + hashes + length + end.len())
            } else if byte == b'"' {
                let mut at = 1;
                while at < rest.len() && rest[at] != b'"' {
                    at += if rest[at] == b'\\' { 2 } else { 1 };
                }
                at + 1
            } else {
                1
            };
            rest = &rest[skip.min(rest.len())..];
        }
        false
    }
}

/// Size and time of the light file, which tell when someone bakes it again.
fn light_stamp(document: &Document) -> Option<(u64, SystemTime)> {
    let found = fs::metadata(light_path(document.path()?)).ok()?;
    Some((found.len(), found.modified().ok()?))
}

/// The commands that give an entity some components, in the order given.
pub(crate) fn adding(entity: &str, components: Vec<ComponentData>) -> Vec<Command> {
    let entity = entity.to_owned();
    let commands = components
        .into_iter()
        .map(|component| Command::SetComponent {
            entity: entity.clone(),
            component,
        });
    commands.collect()
}

/// Whether a scene is 2D.
fn is_flat(document: &Document) -> bool {
    let mut records = document.entities().iter();
    records.any(|record| record.component(ComponentKind::Camera2d).is_some())
}

/// Whether there is someone to walk with when the scene is played.
pub(crate) fn has_walker(document: &Document) -> bool {
    let mut records = document.entities().iter();
    records.any(|record| {
        record.component(ComponentKind::Walker).is_some()
            || record.component(ComponentKind::Walker2d).is_some()
    })
}

pub(crate) fn with_extension(path: String) -> String {
    if Path::new(&path).extension().is_none() && !path.is_empty() {
        path + ".ron"
    } else {
        path
    }
}

/// To 1e-4, as a person would write it.
fn placed(at: Vec3) -> ComponentData {
    let round = |v: f32| ((f64::from(v) * 1e4).round() / 1e4) as f32 + 0.0;
    ComponentData::Transform(Transform {
        position: at.to_array().map(round),
        ..Transform::default()
    })
}

fn all_ids(document: &Document) -> Vec<String> {
    let records = document.entities().iter();
    records.map(|record| record.id.clone()).collect()
}

/// Through the camera of the scene or, without one, from where all of it can be
/// seen.
fn first_view(document: &Document, preview: &mut Preview) -> View {
    let flat_camera = document.entities().iter().find_map(|record| {
        match record.component(ComponentKind::Camera2d) {
            Some(ComponentData::Camera2d(lens)) => Some((&record.id, lens.height)),
            _ => None,
        }
    });
    if let Some((id, height)) = flat_camera {
        let center = preview.matrix(id).unwrap_or(Mat4::IDENTITY).w_axis;
        // With some air, to see the frame of the camera.
        return View::flat(Vec2::new(center.x, center.y), height * 1.3);
    }
    let mut records = document.entities().iter();
    let mut view = View::default();
    if records.any(|record| record.component(ComponentKind::Camera).is_some()) {
        view.camera = preview.scene(None).camera;
        return view;
    }
    view.camera = Camera {
        position: Vec3::new(4.0, 3.0, 6.0),
        ..Camera::default()
    }
    .look_at(Vec3::ZERO);
    if let Some((low, high)) = around(document, preview, &all_ids(document)) {
        view.frame(low, high, 1.0);
    }
    view
}

/// The box around entities, in the world. What cannot be seen, or was not loaded
/// yet, only counts if there is nothing else.
fn around(document: &Document, preview: &Preview, ids: &[String]) -> Option<(Vec3, Vec3)> {
    let seen = ids
        .iter()
        .filter_map(|id| Some(corners_around(preview.matrix(id)?, preview.bounds(id)?)));
    // Of 2D scenes: the colliders and the frames of cameras.
    let drawn = ids.iter().flat_map(|id| {
        let matrix = preview.matrix(id);
        let record = document.entity(id);
        let data = record.into_iter().flat_map(|record| &record.components);
        data.filter_map(move |data| {
            let matrix = matrix?;
            let mut lines = Vec::new();
            match data {
                ComponentData::Camera2d(lens) => {
                    let corners = flat::frame(matrix, lens.height);
                    lines.push([corners[0], corners[2]]);
                }
                _ => flat::outline(data, matrix, &mut lines),
            }
            let points = lines.into_iter().flatten();
            points.map(|point| (point, point)).reduce(join)
        })
    });
    let places = ids.iter().filter_map(|id| {
        let place = preview.matrix(id)?.w_axis.truncate();
        Some((place - 0.5, place + 0.5))
    });
    seen.chain(drawn)
        .reduce(join)
        .or_else(|| places.reduce(join))
}

fn join((low, high): (Vec3, Vec3), (l, h): (Vec3, Vec3)) -> (Vec3, Vec3) {
    (low.min(l), high.max(h))
}

/// The box around another one, after `matrix`.
fn corners_around(matrix: Mat4, (low, high): (Vec3, Vec3)) -> (Vec3, Vec3) {
    let nothing = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    (0..8).fold(nothing, |around, corner| {
        let pick = |axis: usize| [low, high][corner >> axis & 1][axis];
        let point = matrix.transform_point3(Vec3::new(pick(0), pick(1), pick(2)));
        join(around, (point, point))
    })
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use quilha_engine::scene::Material;

    use super::*;
    use crate::gizmo::{Handle, Manner};

    const VIEW: Vec2 = Vec2::new(1280.0, 720.0);

    /// A project in a folder that is removed at the end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("quilha-editor-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn editor(&self) -> Editor {
            Editor::new(Project::open(&self.0).unwrap())
        }

        /// An editor with a scene of these entities, in canonical form.
        fn with(&self, entities: &str) -> Editor {
            self.write("a.ron", entities);
            let text = Document::open(self.0.join("a.ron")).unwrap().to_ron();
            fs::write(self.0.join("a.ron"), text.unwrap()).unwrap();
            let mut editor = self.editor();
            editor.perform(open("a.ron"));
            assert_eq!(told(&editor), "");
            editor
        }

        fn write(&self, file: &str, entities: &str) {
            let text = format!("(version: 1, entities: [{entities}])");
            fs::write(self.0.join(file), text).unwrap();
        }

        fn read(&self, file: &str) -> String {
            fs::read_to_string(self.0.join(file)).unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const BOX: &str = r#"(id: "box", name: "Box", components: [Transform(), Shape(Cube)]),"#;
    const TWO: &str = r#"(id: "box", name: "Box", components: [Transform(), Shape(Cube)]),
        (id: "other", name: "Other", components: [Transform(), Shape(Sphere)]),"#;

    fn open(path: &str) -> Edit {
        Edit::Open {
            path: path.to_owned(),
            discard: false,
        }
    }

    fn save_as(path: &str) -> Edit {
        Edit::SaveAs {
            path: path.to_owned(),
            overwrite: false,
        }
    }

    const SAVE: Edit = Edit::Save { overwrite: false };

    fn select(entity: &str) -> Edit {
        Edit::Select(Some(entity.to_owned()))
    }

    fn at(x: f32) -> ComponentData {
        placed(Vec3::new(x, 0.0, 0.0))
    }

    fn draft(entity: &str, component: ComponentData) -> Edit {
        Edit::Draft {
            entity: entity.to_owned(),
            component,
        }
    }

    fn set(entity: &str, component: ComponentData) -> Edit {
        Edit::Command(Command::SetComponent {
            entity: entity.to_owned(),
            component,
        })
    }

    fn told(editor: &Editor) -> String {
        editor.told().join("\n")
    }

    /// Where the document has an entity.
    fn x(editor: &Editor, entity: &str) -> f32 {
        match editor.document.entity(entity).unwrap().components[0] {
            ComponentData::Transform(ref transform) => transform.position[0],
            _ => panic!("no transform"),
        }
    }

    fn shown_x(editor: &Editor, entity: &str) -> f32 {
        editor.preview.matrix(entity).unwrap().w_axis.x
    }

    #[test]
    fn a_drag_is_one_step_to_undo() {
        let folder = Folder::new("drag");
        let mut editor = folder.with(BOX);
        for step in 1..=20 {
            editor.perform(draft("box", at(step as f32)));
            assert_eq!(shown_x(&editor, "box"), step as f32);
            assert_eq!(x(&editor, "box"), 0.0);
            assert!(!editor.document.can_undo());
        }
        assert!(editor.has_unsaved(), "closing now would lose it");
        editor.perform(Edit::Commit);
        assert_eq!((x(&editor, "box"), shown_x(&editor, "box")), (20.0, 20.0));
        editor.perform(Edit::Command(Command::Undo));
        assert_eq!((x(&editor, "box"), shown_x(&editor, "box")), (0.0, 0.0));
        assert!(!editor.document.can_undo());
    }

    #[test]
    fn a_cancelled_drag_leaves_no_trace() {
        let folder = Folder::new("cancel");
        let mut editor = folder.with(BOX);
        let before = editor.document.to_ron().unwrap();
        editor.perform(draft("box", at(3.0)));
        // One that the entity does not have.
        editor.perform(Edit::Cancel);
        editor.perform(draft("box", ComponentKind::Material.default_data()));
        editor.perform(Edit::Cancel);
        assert_eq!(shown_x(&editor, "box"), 0.0);
        assert_eq!(editor.document.to_ron().unwrap(), before);
        assert!(!editor.document.can_undo() && !editor.has_unsaved());
        assert_eq!(told(&editor), "");
    }

    #[test]
    fn a_refused_value_goes_back_and_tells_why_next_to_the_field() {
        let folder = Folder::new("refused");
        let mut editor = folder.with(BOX);
        let rough = |roughness| {
            ComponentData::Material(Material {
                roughness,
                ..Material::default()
            })
        };
        editor.perform(draft("box", rough(7.0)));
        assert!(editor.draft().unwrap().problems.is_some());
        // Neither saving nor closing goes past it.
        editor.perform(SAVE);
        assert!(editor.draft().is_none());
        let notice = editor.notices().last().unwrap().clone();
        assert_eq!(notice.level, Level::Error);
        assert_eq!(notice.entity.as_deref(), Some("box"));
        let place = (ComponentKind::Material, Some("roughness"));
        let field = notice.problem.as_ref().and_then(texts::field_of);
        assert_eq!(field, Some(place));
        assert!(!editor.has_unsaved());
        // It goes away once the entity is right.
        editor.perform(set("box", rough(0.5)));
        assert_eq!(told(&editor), "");
    }

    #[test]
    fn other_edits_take_the_draft_along() {
        let folder = Folder::new("along");
        let mut editor = folder.with(TWO);
        editor.perform(draft("box", at(1.0)));
        editor.perform(draft("other", at(2.0)));
        assert_eq!(x(&editor, "box"), 1.0);
        editor.perform(SAVE);
        assert_eq!(x(&editor, "other"), 2.0);
        assert!(!editor.has_unsaved());
        assert!(folder.read("a.ron").contains("position: (2.0, 0.0, 0.0)"));
        editor.perform(draft("other", at(3.0)));
        editor.perform(Edit::Command(Command::Undo));
        assert_eq!(x(&editor, "other"), 2.0);
    }

    #[test]
    fn nothing_unsaved_is_lost_without_asking() {
        let folder = Folder::new("ask");
        folder.write("b.ron", TWO);
        let new = Edit::New {
            path: "c.ron".to_owned(),
            discard: false,
        };
        let close = Edit::Close { discard: false };
        for edit in [
            open("b.ron"),
            new,
            Edit::Reload { discard: false },
            close.clone(),
        ] {
            for as_draft in [false, true] {
                let mut editor = folder.with(BOX);
                let change = if as_draft { draft } else { set };
                editor.perform(change("box", at(5.0)));
                editor.perform(edit.clone());
                let question = editor.question().cloned();
                assert!(
                    matches!(question, Some(Question::Unsaved { .. })),
                    "{edit:?}"
                );
                // A field that loses the focus because of it.
                editor.perform(Edit::Commit);
                assert_eq!(editor.question(), question.as_ref());
                assert_eq!(x(&editor, "box"), 5.0);
                assert!(editor.take_requests().is_empty());

                editor.perform(Edit::Answer(Answer::No));
                assert!(editor.question().is_none());
                assert_eq!(x(&editor, "box"), 5.0);

                editor.perform(edit.clone());
                editor.perform(Edit::Answer(Answer::Yes));
                assert!(editor.question().is_none());
                assert!(folder.read("a.ron").contains("position: (0.0, 0.0, 0.0)"));
                let closed = matches!(editor.take_requests()[..], [Request::Close]);
                assert_eq!(closed, edit == close);
                assert!(closed || !editor.has_unsaved());
            }
        }

        // Saving first.
        let mut editor = folder.with(BOX);
        editor.perform(set("box", at(5.0)));
        editor.perform(open("b.ron"));
        editor.perform(Edit::Answer(Answer::Save));
        assert!(folder.read("a.ron").contains("position: (5.0, 0.0, 0.0)"));
        assert!(editor.document.path().unwrap().ends_with("b.ron"));
        // Without changes there is nothing to ask.
        editor.perform(close);
        assert!(matches!(editor.take_requests()[..], [Request::Close]));
    }

    #[test]
    fn a_scene_that_does_not_open_leaves_the_current_one() {
        let folder = Folder::new("broken");
        fs::write(folder.0.join("b.ron"), "(version: 1, entities: [").unwrap();
        let mut editor = folder.with(BOX);
        for path in ["b.ron", "none.ron", "../a.ron"] {
            editor.perform(open(path));
            assert_eq!(editor.notices().last().unwrap().level, Level::Error);
            assert!(editor.document.entity("box").is_some());
        }
        editor.perform(Edit::New {
            path: "a".to_owned(),
            discard: false,
        });
        assert!(told(&editor).contains("já existe"));
        assert!(editor.document.entity("box").is_some());
    }

    #[test]
    fn a_new_scene_only_gets_a_file_when_saved() {
        let folder = Folder::new("new");
        let mut editor = folder.editor();
        editor.perform(SAVE);
        assert!(told(&editor).contains("Salvar como"));
        editor.perform(Edit::New {
            path: "rooms/new".to_owned(),
            discard: false,
        });
        assert!(!folder.0.join("rooms").exists());
        editor.perform(SAVE);
        assert!(folder.read("rooms/new.ron").contains("version: 1"));

        // Someone took the name before it was saved.
        editor.perform(Edit::New {
            path: "taken.ron".to_owned(),
            discard: false,
        });
        folder.write("taken.ron", BOX);
        let theirs = folder.read("taken.ron");
        editor.perform(SAVE);
        assert!(matches!(editor.question(), Some(Question::Replace { .. })));
        assert_eq!(folder.read("taken.ron"), theirs);
    }

    #[test]
    fn saving_over_another_file_asks_about_what_it_has_now() {
        let folder = Folder::new("replace");
        folder.write("b.ron", TWO);
        let mut editor = folder.with(BOX);
        editor.perform(save_as("b.ron"));
        assert!(matches!(editor.question(), Some(Question::Replace { .. })));
        editor.perform(Edit::Cancel);
        assert!(editor.question().is_none());

        editor.perform(save_as("b"));
        folder.write("b.ron", "");
        let theirs = folder.read("b.ron");
        editor.perform(Edit::Answer(Answer::Yes));
        assert!(
            matches!(editor.question(), Some(Question::Replace { .. })),
            "it is not what was shown"
        );
        assert_eq!(folder.read("b.ron"), theirs);
        editor.perform(Edit::Answer(Answer::Yes));
        assert!(editor.question().is_none());
        assert_eq!(folder.read("b.ron"), editor.document.to_ron().unwrap());
        assert!(editor.document.path().unwrap().ends_with("b.ron"));

        // Its own file is just a save, and `overwrite` alone agrees to nothing.
        editor.perform(set("box", at(1.0)));
        editor.perform(save_as("b.ron"));
        assert!(editor.question().is_none() && !editor.has_unsaved());
        editor.perform(Edit::SaveAs {
            path: "a.ron".to_owned(),
            overwrite: true,
        });
        assert!(matches!(editor.question(), Some(Question::Replace { .. })));
    }

    /// Here and on the disk, each with its change.
    fn conflict(folder: &Folder) -> Editor {
        let mut editor = folder.with(BOX);
        editor.perform(set("box", at(5.0)));
        folder.write("a.ron", TWO);
        editor
    }

    #[test]
    fn a_conflict_can_be_settled_in_three_ways() {
        let folder = Folder::new("conflict");
        let theirs = format!("(version: 1, entities: [{TWO}])");

        // Found by looking or by saving, and nothing is written meanwhile.
        for by_saving in [false, true] {
            let mut editor = conflict(&folder);
            if by_saving {
                editor.perform(SAVE);
            } else {
                editor.poll_disk();
            }
            assert!(editor.conflict());
            editor.perform(SAVE);
            assert_eq!(folder.read("a.ron"), theirs);
            assert_eq!(x(&editor, "box"), 5.0);
        }

        // Theirs.
        let mut editor = conflict(&folder);
        editor.poll_disk();
        editor.perform(Edit::Reload { discard: true });
        assert!(!editor.conflict() && !editor.has_unsaved());
        assert!(editor.document.entity("other").is_some());

        // Ours.
        let mut editor = conflict(&folder);
        editor.poll_disk();
        editor.perform(Edit::KeepMine);
        editor.poll_disk();
        assert!(!editor.conflict(), "asked again about the same");
        // Even as it was before, it is not what the file has.
        editor.perform(Edit::Command(Command::Undo));
        editor.poll_disk();
        assert!(editor.has_unsaved() && editor.document.entity("other").is_none());
        assert_eq!(folder.read("a.ron"), theirs);
        editor.perform(SAVE);
        assert_eq!(folder.read("a.ron"), editor.document.to_ron().unwrap());
        assert!(!editor.has_unsaved());

        // Both.
        let mut editor = conflict(&folder);
        editor.poll_disk();
        editor.perform(save_as("mine.ron"));
        assert!(!editor.conflict());
        assert_eq!(folder.read("a.ron"), theirs);
        assert!(folder.read("mine.ron").contains("(5.0, 0.0, 0.0)"));
    }

    #[test]
    fn keeping_mine_only_counts_for_what_was_shown() {
        let folder = Folder::new("kept");
        for looks in [true, false] {
            let mut editor = conflict(&folder);
            editor.poll_disk();
            editor.perform(Edit::KeepMine);
            folder.write("a.ron", "");
            let newest = folder.read("a.ron");
            if looks {
                editor.poll_disk();
                assert!(editor.conflict());
            }
            editor.perform(SAVE);
            assert!(editor.conflict());
            assert_eq!(folder.read("a.ron"), newest);
            // The same with the flag: the conflict that is shown is the new one.
            editor.perform(Edit::Save { overwrite: true });
            assert!(!editor.has_unsaved());
        }
        // The flag does not replace what nobody was told about.
        let mut editor = conflict(&folder);
        let theirs = folder.read("a.ron");
        editor.perform(Edit::Save { overwrite: true });
        assert!(editor.conflict());
        assert_eq!(folder.read("a.ron"), theirs);
    }

    #[test]
    fn a_change_on_disk_is_taken_and_the_selection_stays() {
        let folder = Folder::new("reload");
        let mut editor = folder.with(TWO);
        editor.perform(select("box"));
        let camera = editor.view.camera.position;
        folder.write("a.ron", BOX);
        editor.poll_disk();
        assert!(editor.document.entity("other").is_none());
        assert_eq!(editor.selection(), Some("box"));
        assert_eq!(editor.view.camera.position, camera);
        editor.poll_disk();
        assert_eq!(editor.notices().len(), 1);

        folder.write("a.ron", "");
        editor.poll_disk();
        assert_eq!(editor.selection(), None);
    }

    #[test]
    fn nothing_is_reloaded_in_the_middle_of_a_change() {
        let folder = Folder::new("middle");
        let mut editor = folder.with(BOX);
        editor.perform(draft("box", at(4.0)));
        folder.write("a.ron", TWO);
        editor.poll_disk();
        assert!(editor.document.entity("other").is_none());
        assert_eq!(shown_x(&editor, "box"), 4.0);
        // Once it is a change, it is a conflict.
        editor.perform(Edit::Commit);
        editor.poll_disk();
        assert!(editor.conflict());
        assert_eq!(x(&editor, "box"), 4.0);
        editor.perform(Edit::Reload { discard: true });
        editor.poll_disk();
        assert!(!editor.conflict());
        assert!(editor.document.entity("other").is_some());

        // Without it, theirs is taken.
        let mut editor = folder.with(BOX);
        editor.perform(draft("box", at(4.0)));
        folder.write("a.ron", TWO);
        editor.perform(Edit::Cancel);
        editor.poll_disk();
        assert!(!editor.conflict());
        assert!(editor.document.entity("other").is_some());
    }

    #[test]
    fn what_can_be_redone_is_not_lost_to_the_disk() {
        let folder = Folder::new("redo");
        let mut editor = folder.with(BOX);
        editor.perform(set("box", at(4.0)));
        editor.perform(Edit::Command(Command::Undo));
        assert!(!editor.has_unsaved());
        folder.write("a.ron", TWO);
        editor.poll_disk();
        assert!(editor.conflict());
        assert!(editor.document.entity("other").is_none());
        editor.perform(Edit::Command(Command::Redo));
        assert_eq!(x(&editor, "box"), 4.0);
        editor.perform(Edit::Reload { discard: true });
        assert!(!editor.conflict() && !editor.document.can_redo());
        assert!(editor.document.entity("other").is_some());
    }

    /// The notices of the file are gone once there is nothing to do about them.
    #[test]
    fn a_settled_file_is_not_told_about_anymore() {
        let folder = Folder::new("settled");
        let file = folder.0.join("a.ron");
        let about_file = |editor: &Editor| {
            let told = told(editor);
            [note::CONFLICT, note::MISSING]
                .iter()
                .any(|text| told.contains(text.get(editor.language)))
        };
        for settle in [
            Edit::Reload { discard: true },
            Edit::KeepMine,
            Edit::Save { overwrite: true },
            save_as("b.ron"),
        ] {
            let _ = fs::remove_file(folder.0.join("b.ron"));
            let mut editor = conflict(&folder);
            editor.perform(SAVE);
            editor.poll_disk();
            assert!(about_file(&editor), "it is not settled yet");
            editor.perform(settle.clone());
            assert!(!about_file(&editor), "{settle:?}");
        }

        for back in [BOX, TWO] {
            let mut editor = folder.with(BOX);
            let same = folder.read("a.ron");
            fs::remove_file(&file).unwrap();
            editor.poll_disk();
            assert!(about_file(&editor));
            if back == BOX {
                fs::write(&file, same).unwrap();
            } else {
                folder.write("a.ron", back);
            }
            editor.poll_disk();
            assert!(!about_file(&editor));
        }
        // Back with something else, and there are changes here.
        let mut editor = folder.with(BOX);
        editor.perform(set("box", at(4.0)));
        fs::remove_file(&file).unwrap();
        editor.poll_disk();
        folder.write("a.ron", TWO);
        editor.poll_disk();
        assert!(editor.conflict() && !about_file(&editor));
    }

    #[test]
    fn a_broken_file_is_told_once_and_the_scene_stays() {
        let folder = Folder::new("half");
        let mut editor = folder.with(BOX);
        fs::write(folder.0.join("a.ron"), "(version: 1,").unwrap();
        editor.poll_disk();
        assert_eq!(editor.notices().len(), 1);
        let id = editor.notices()[0].id;
        editor.perform(Edit::Dismiss(id));
        editor.poll_disk();
        assert!(editor.notices().is_empty());
        assert!(editor.document.entity("box").is_some());
        // This is the only good copy now.
        editor.perform(Edit::Close { discard: false });
        assert!(editor.question().is_some());
        editor.perform(Edit::Answer(Answer::No));
        folder.write("a.ron", TWO);
        editor.poll_disk();
        assert!(editor.document.entity("other").is_some());
        assert!(!editor.has_unsaved());
    }

    #[test]
    fn a_deleted_file_can_be_saved_again() {
        let folder = Folder::new("deleted");
        let mut editor = folder.with(BOX);
        fs::remove_file(folder.0.join("a.ron")).unwrap();
        editor.poll_disk();
        editor.poll_disk();
        assert_eq!(told(&editor), note::MISSING.get(editor.language));
        assert!(editor.has_unsaved());
        editor.perform(SAVE);
        assert!(!editor.has_unsaved());
        assert!(folder.read("a.ron").contains("box"));
    }

    #[test]
    fn comments_are_not_lost_without_asking() {
        let folder = Folder::new("comments");
        let text = format!("// By hand.\n(version: 1, entities: [{BOX}])");
        fs::write(folder.0.join("a.ron"), &text).unwrap();
        let mut editor = folder.editor();
        editor.perform(open("a.ron"));
        editor.perform(SAVE);
        assert_eq!(folder.read("a.ron"), text, "there was nothing to save");
        editor.perform(set("box", at(1.0)));
        editor.perform(SAVE);
        assert!(matches!(editor.question(), Some(Question::Comments { .. })));
        assert_eq!(folder.read("a.ron"), text);
        editor.perform(Edit::Answer(Answer::No));
        editor.perform(Edit::Close { discard: false });
        editor.perform(Edit::Answer(Answer::Save));
        assert!(matches!(editor.question(), Some(Question::Comments { .. })));
        editor.perform(Edit::Answer(Answer::Yes));
        assert!(matches!(editor.take_requests()[..], [Request::Close]));
        // Only the first time.
        editor.perform(set("box", at(2.0)));
        editor.perform(SAVE);
        assert!(editor.question().is_none() && !editor.has_unsaved());
    }

    #[test]
    fn comments_are_told_from_texts() {
        for (text, expected) in [
            ("(a: 1)", false),
            ("(a: 1) // b", true),
            ("(/* b */ a: 1)", true),
            (r#"(a: "http://b")"#, false),
            (r#"(a: "b\"//c")"#, false),
            (r#"(a: "b\\") // c"#, true),
            (r##"(a: r#"b"//c"#)"##, false),
            (r##"(a: r#"b"#) // c"##, true),
            (r#"(a: r"b\") // c"#, true),
            (r#"(a: "never ends //"#, false),
            ("", false),
            ("r", false),
        ] {
            let version = Version(text.as_bytes().to_vec());
            assert_eq!(version.has_comments(), expected, "{text}");
        }
    }

    #[test]
    fn the_selection_follows_what_is_done() {
        let folder = Folder::new("selection");
        let mut editor = folder.with(
            r#"(id: "table", components: [Transform()]),
            (id: "cup", name: "Cup", parent: "table", components: [Shape(Cube)]),
            (id: "spoon", name: "Spoon", parent: "cup"),"#,
        );
        let command = |editor: &mut Editor, command| editor.perform(Edit::Command(command));
        editor.perform(select("nobody"));
        assert_eq!(editor.selection(), None);
        editor.perform(select("cup"));
        let duplicate = Command::Duplicate {
            entity: "cup".to_owned(),
            id: None,
            name: None,
        };
        command(&mut editor, duplicate);
        assert_eq!(editor.selection(), Some("cup-2"));
        command(&mut editor, Command::Undo);
        assert_eq!(editor.selection(), None);

        let create = Command::Create {
            id: None,
            name: "Lâmpada".to_owned(),
            parent: Some("table".to_owned()),
            components: Template::PointLight.components(Vec3::ZERO),
        };
        command(&mut editor, create);
        assert_eq!(editor.selection(), Some("lampada"));
        assert_eq!(editor.markers(), [("lampada", Vec3::new(0.0, 2.0, 0.0))]);
        editor.perform(select("spoon"));
        command(&mut editor, Command::Undo);
        assert_eq!(editor.selection(), Some("spoon"), "it is still there");

        let delete = |entity: &str| Command::Delete {
            entity: entity.to_owned(),
        };
        command(&mut editor, delete("cup"));
        assert_eq!(editor.selection(), Some("table"), "what was above");
        command(&mut editor, delete("table"));
        assert_eq!(editor.selection(), None);
    }

    #[test]
    fn templates_make_valid_entities() {
        let folder = Folder::new("templates");
        let make = |editor: &mut Editor, template: Template| {
            editor.perform(Edit::Command(Command::Create {
                id: None,
                name: texts::template(template).get(editor.language).to_owned(),
                parent: None,
                components: template.components(Vec3::ZERO),
            }));
        };
        let mut flat = folder.editor();
        for template in Template::FLAT.into_iter().rev() {
            make(&mut flat, template);
        }
        assert_eq!(told(&flat), "");
        assert_eq!(flat.templates(), Template::FLAT);
        assert!(flat.is_flat() && flat.view.is_flat());

        let mut editor = folder.editor();
        assert!(editor.templates().contains(&Template::Camera2d));
        let solid: Vec<Template> = editor.templates();
        let solid: Vec<Template> = solid
            .into_iter()
            .filter(|template| *template != Template::Camera2d)
            .collect();
        for &template in &solid {
            make(&mut editor, template);
        }
        assert_eq!(told(&editor), "");
        assert_eq!(editor.document.entities().len(), solid.len());
        assert_eq!(editor.templates(), solid, "3D things keep it 3D");
        editor.perform(Edit::Command(Command::Save {
            path: Some(folder.0.join("a.ron")),
            overwrite: true,
        }));
        assert!(!folder.0.join("a.ron").exists(), "past the questions");
    }

    #[test]
    fn a_model_is_placed_by_the_path_from_the_scene() {
        let folder = Folder::new("place");
        fs::create_dir_all(folder.0.join("assets")).unwrap();
        fs::write(folder.0.join("assets/Barco Azul.glb"), "").unwrap();
        let place = |at| Edit::PlaceModel {
            model: "assets/Barco Azul.glb".to_owned(),
            at,
        };
        let mut editor = folder.editor();
        editor.perform(place(Vec3::ZERO));
        assert!(told(&editor).contains("Salvar como"));
        assert!(editor.document.entities().is_empty());

        // A new scene already knows where it will be.
        editor.perform(Edit::New {
            path: "scenes/a.ron".to_owned(),
            discard: false,
        });
        editor.perform(place(Vec3::new(1.25, 0.0, -0.123_456)));
        assert_eq!(told(&editor), "");
        assert_eq!(editor.selection(), Some("barco-azul"));
        let record = editor.document.entity("barco-azul").unwrap();
        assert_eq!(record.name, "Barco Azul");
        let path = "../assets/Barco Azul.glb".to_owned();
        assert_eq!(
            record.components,
            [
                placed(Vec3::new(1.25, 0.0, -0.1235)),
                ComponentData::Model(Model { path })
            ]
        );

        // In another folder the path means another file.
        editor.perform(SAVE);
        editor.perform(save_as("a.ron"));
        assert_eq!(editor.notices().last().unwrap().level, Level::Warning);
        assert!(told(&editor).contains("1 entidade"));
    }

    #[test]
    fn new_things_go_on_the_floor_or_in_front() {
        let folder = Folder::new("floor");
        let mut editor = folder.editor();
        editor.view.camera = Camera {
            position: Vec3::new(1.1, 3.0, 4.0),
            ..Camera::default()
        }
        .look_at(Vec3::new(1.1, 0.0, 1.1));
        let place = |editor: &Editor, at, snap| editor.place_at(at, VIEW, snap);
        let middle = place(&editor, None, None);
        assert!(middle.abs_diff_eq(Vec3::new(1.1, 0.0, 1.1), 1e-4));
        assert_eq!(place(&editor, Some(VIEW * 0.5), None), middle);
        // By itself, in centimeters.
        assert_eq!(middle, Vec3::new(1.1, 0.0, 1.1));
        assert_eq!(editor.snap(false), None);
        editor.options.snap.meters = 0.25;
        let snapped = place(&editor, None, editor.snap(true));
        assert_eq!(snapped, Vec3::new(1.0, 0.0, 1.0));
        // Up there is no floor.
        editor.view.camera.pitch = 0.5;
        let front = place(&editor, None, None) - editor.view.camera.position;
        assert!(front.abs_diff_eq(editor.view.camera.forward() * 4.0, 0.006));
    }

    #[test]
    fn the_handles_work_below_a_turned_parent_and_give_a_transform() {
        let folder = Folder::new("handles");
        let mut editor = folder.with(
            r#"(id: "table", components: [Transform(
                position: (1.0, 0.0, 0.0), rotation: (0.0, 90.0, 0.0), scale: (2.0, 2.0, 2.0),
            )]),
            (id: "cup", parent: "table"),"#,
        );
        editor.view.camera = Camera {
            position: Vec3::new(3.0, 3.0, 6.0),
            ..Camera::default()
        }
        .look_at(Vec3::X);
        assert!(editor.gizmo(VIEW).is_none());
        editor.perform(select("cup"));
        let gizmo = editor.gizmo(VIEW).unwrap();
        let ray = |point: Vec3| {
            let at = editor.view.project(point, VIEW).unwrap();
            editor.view.ray(at, VIEW)
        };
        // Z of the parent is X of the world.
        let mut drag = gizmo.grab(Handle::Move(2), ray(Vec3::X)).unwrap();
        let mut pulled = |point| drag.update(ray(point), Manner::default());
        let still = pulled(Vec3::X).unwrap().transform;
        let moved = pulled(Vec3::X * 2.0).unwrap().transform;
        assert_eq!(moved.position, [0.0, 0.0, 0.5]);

        editor.perform(draft("cup", ComponentData::Transform(still)));
        editor.perform(Edit::Commit);
        assert!(!editor.document.can_undo(), "it was not moved");
        editor.perform(draft("cup", ComponentData::Transform(moved)));
        assert!((shown_x(&editor, "cup") - 2.0).abs() < 1e-5);
        // The handles go along with what is shown.
        let center = editor.view.project(Vec3::X * 2.0, VIEW).unwrap();
        let shown = editor.gizmo(VIEW).unwrap().center().unwrap();
        assert!(shown.distance(center) < 0.01, "{shown} {center}");
        editor.perform(Edit::Commit);
        let record = editor.document.entity("cup").unwrap();
        assert!(record.component(ComponentKind::Transform).is_some());
    }

    #[test]
    fn collider_lines_are_kept_until_something_changes() {
        let folder = Folder::new("outlines");
        let mut editor = folder.with(
            r#"(id: "table", components: [Transform(), BoxCollider()]),
            (id: "cup", parent: "table", components: [Transform(), BallCollider()]),
            (id: "wall", components: [Transform(), BoxCollider()]),"#,
        );
        assert!(editor.outlines().is_empty());
        editor.perform(select("table"));
        let ids = |outlines: Vec<Outline>| -> Vec<String> {
            outlines.into_iter().map(|outline| outline.entity).collect()
        };
        assert_eq!(ids(editor.outlines()), ["table", "cup"]);
        editor.options.colliders = Colliders::All;
        let before = editor.outlines();
        assert_eq!(before.len(), 3);

        // Marked, to tell what is worked out again.
        let mark = [[Vec3::ZERO; 2]];
        for lines in editor.outlines.values_mut() {
            *lines = mark.to_vec();
        }
        assert!(
            editor
                .outlines()
                .iter()
                .all(|outline| outline.lines == mark)
        );
        editor.perform(draft("table", at(1.0)));
        let during = editor.outlines();
        assert_eq!(during[2].lines, mark);
        for (new, old) in during.iter().zip(&before).take(2) {
            let moved = new.lines[0][0] - old.lines[0][0];
            assert!(moved.abs_diff_eq(Vec3::X, 1e-5), "{}", new.entity);
        }
        editor.perform(Edit::Cancel);
        assert_eq!(editor.outlines()[..2], before[..2]);
        editor.perform(set("table", at(2.0)));
        assert_eq!(editor.outlines()[2], before[2]);
        editor.options.colliders = Colliders::None;
        assert!(editor.outlines().is_empty());
    }

    #[test]
    fn the_camera_starts_where_there_is_something_to_see() {
        let folder = Folder::new("camera");
        let editor = folder.with(
            r#"(id: "camera", components: [
                Transform(position: (1.0, 2.0, 3.0), rotation: (0.0, 90.0, 0.0)), Camera(fov_y: 40.0),
            ]),"#,
        );
        let camera = editor.view.camera;
        assert!(camera.position.abs_diff_eq(Vec3::new(1.0, 2.0, 3.0), 1e-5));
        assert!(camera.forward().abs_diff_eq(Vec3::NEG_X, 1e-5));
        assert!((camera.fov_y.to_degrees() - 40.0).abs() < 1e-3);

        let far = r#"(id: "far", components: [
            Transform(position: (100.0, 0.0, 50.0)), Shape(Cube)]),
            (id: "lamp", components: [Transform(position: (100.0, 9.0, 50.0)), PointLight()]),"#;
        let mut editor = folder.with(far);
        let inside = |editor: &Editor, point: Vec3| {
            let at = editor.view.project(point, VIEW).unwrap() / VIEW;
            at.min_element() > 0.0 && at.max_element() < 1.0
        };
        assert!(inside(&editor, Vec3::new(100.0, 0.0, 50.0)));
        assert_eq!(editor.pick(VIEW * 0.5, VIEW).as_deref(), Some("far"));
        editor.perform(select("lamp"));
        editor.frame(VIEW.x / VIEW.y);
        assert!(inside(&editor, Vec3::new(100.0, 9.0, 50.0)));
        assert!(
            editor
                .view
                .camera
                .position
                .distance(Vec3::new(100.0, 9.0, 50.0))
                < 5.0
        );
    }

    #[test]
    fn baking_saves_first_and_happens_once() {
        let folder = Folder::new("bake");
        let mut editor = folder.with(BOX);
        editor.perform(Edit::Bake);
        assert!(told(&editor).contains("Volume de luz"));
        assert!(editor.take_requests().is_empty());

        let mut editor = folder.with(r#"(id: "room", components: [Transform(), LightVolume()]),"#);
        editor.perform(set("room", at(1.0)));
        editor.perform(Edit::Bake);
        assert!(editor.is_baking() && !editor.has_unsaved());
        let requests = editor.take_requests();
        assert!(matches!(&requests[..], [Request::Bake(document)] if !document.is_modified()));
        editor.perform(Edit::Bake);
        assert!(editor.take_requests().is_empty());
        editor.light_stale = false;
        editor.bake_ended(Ok(()));
        assert!(!editor.is_baking() && editor.light_stale);

        // It does not go past a conflict.
        editor.perform(set("room", at(2.0)));
        folder.write("a.ron", BOX);
        editor.perform(Edit::Bake);
        assert!(editor.conflict() && !editor.is_baking());
        assert!(editor.take_requests().is_empty());
        editor.perform(Edit::KeepMine);
        editor.perform(SAVE);
        assert!(!editor.is_baking(), "it was given up");
    }

    #[test]
    fn playing_takes_what_is_not_saved() {
        let folder = Folder::new("play");
        let mut editor = folder.with(BOX);
        editor.perform(Edit::StopPlay);
        editor.perform(draft("box", at(7.0)));
        editor.perform(Edit::Play);
        editor.perform(Edit::Play);
        let requests = editor.take_requests();
        let [Request::Play(document)] = &requests[..] else {
            panic!("{}", requests.len());
        };
        assert!(document.is_modified() && editor.is_playing());
        assert!(told(&editor).contains("Personagem"));
        editor.perform(Edit::StopPlay);
        assert!(matches!(editor.take_requests()[..], [Request::StopPlay]));
        editor.play_ended(Err(Message::of(|_| "caiu".to_owned())));
        assert!(!editor.is_playing());
        assert!(told(&editor).ends_with("caiu"));
    }

    fn gpu() -> Option<Gpu> {
        match Gpu::headless() {
            Ok(gpu) => Some(gpu),
            Err(RenderError::NoAdapter { .. }) if std::env::var("QUILHA_REQUIRE_GPU").is_err() => {
                eprintln!("SKIPPED: no GPU available");
                None
            }
            Err(error) => panic!("{error}"),
        }
    }

    fn finish(editor: &mut Editor, gpu: &Gpu, renderer: &mut Renderer) {
        let start = Instant::now();
        while editor.load(gpu, renderer).unwrap() {
            assert!(start.elapsed() < Duration::from_secs(120), "never ends");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn models_and_light_come_with_the_editor_open() {
        let Some(gpu) = gpu() else {
            return;
        };
        let folder = Folder::new("load");
        let boat = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/model/assets/boat.glb");
        fs::copy(boat, folder.0.join("boat.glb")).unwrap();
        fs::write(folder.0.join("a.light"), "not a light").unwrap();
        let mut editor = folder.with(BOX);
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        finish(&mut editor, &gpu, &mut renderer);
        assert!(told(&editor).contains("Refazer luz"), "{}", told(&editor));
        let still = editor.revision();
        finish(&mut editor, &gpu, &mut renderer);
        assert_eq!(editor.revision(), still, "nothing changed");

        let place = Edit::PlaceModel {
            model: "boat.glb".to_owned(),
            at: Vec3::new(50.0, 0.0, 0.0),
        };
        editor.perform(place);
        finish(&mut editor, &gpu, &mut renderer);
        assert!(editor.revision() > still);
        assert!(editor.preview().model_errors().is_empty());
        editor.frame(VIEW.x / VIEW.y);
        assert_eq!(editor.pick(VIEW * 0.5, VIEW).as_deref(), Some("boat"));

        // Someone else bakes, or removes the light.
        editor.poll_disk();
        assert!(!editor.light_stale);
        fs::remove_file(folder.0.join("a.light")).unwrap();
        editor.poll_disk();
        assert!(editor.light_stale);

        // Another scene, with the same model, in a new renderer.
        editor.perform(save_as("b.ron"));
        editor.perform(open("b.ron"));
        assert!(editor.fresh);
        finish(&mut editor, &gpu, &mut renderer);
        assert!(!editor.fresh);
        let target = OffscreenTarget::new(&gpu, 64, 36).unwrap();
        editor.perform(select("boat"));
        editor.frame(64.0 / 36.0);
        let scene = editor.scene();
        let view = render::View::Scene(&scene);
        let picture = target.capture(&gpu, &mut renderer, view).unwrap();
        let first = picture.get_pixel(0, 0);
        assert!(picture.pixels().any(|pixel| pixel != first));
    }
}
