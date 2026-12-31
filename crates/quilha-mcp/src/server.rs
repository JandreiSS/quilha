//! The tools as the protocol sees them, and the thread that runs them.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use quilha_engine::{Project, ProjectError};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::service::{RequestContext, ServerInitializeError};
use rmcp::{RoleServer, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;
use tokio::sync::oneshot;

use crate::desk::MAX_COMMANDS;
use crate::guide::INSTRUCTIONS;
use crate::{Desk, PlayOptions, Reply, View};

#[derive(Debug, Error)]
pub enum ServeError {
    #[error("cannot enter the project folder {}: {source}. Give the path of an existing folder", path.display())]
    Folder { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error("could not start the server: {0}. Close other programs and try again")]
    Start(io::Error),
    #[error(
        "the MCP session did not start: {0}. This program is started by an MCP client, which talks \
         to it over stdin and stdout"
    )]
    Session(Box<ServerInitializeError>),
}

type Job = Box<dyn FnOnce(&mut Desk) + Send>;

/// Sends each call to the thread that owns the scene, where they run one at a
/// time and in order, while the protocol goes on.
#[derive(Clone)]
pub struct Server {
    jobs: mpsc::Sender<Job>,
    writing: Arc<Mutex<()>>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SchemaParams {
    /// Name of one component, such as "Material", to get only it. Without it,
    /// every command and component.
    component: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OpenParams {
    /// Scene file, from the project folder, with / and ending in .ron, such as
    /// "scenes/room.ron".
    path: String,
    /// Loses the unsaved changes of the scene that is open now. Without it, the
    /// call fails if there are any.
    #[serde(default)]
    discard_changes: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct InspectParams {
    /// Ids of the entities to show with every value of their components. Without
    /// it, all entities, each with only the names of its components.
    entities: Option<Vec<String>>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ApplyParams {
    /// From 1 to 1000 commands, run in order. Each is an object with one key,
    /// the name of the command, or just "Undo" or "Redo". `schema` has an
    /// example of each.
    #[schemars(schema_with = "command_list")]
    commands: Vec<Value>,
}

fn command_list(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "array",
        "minItems": 1,
        "maxItems": MAX_COMMANDS,
        "items": { "type": ["object", "string"] },
        "examples": [[
            {"Create": {"name": "Floor", "components": [
                {"Transform": {"position": [0, -0.1, 0], "scale": [6, 0.2, 6]}},
                {"Shape": "Cube"},
                {"Material": {"color": [0.3, 0.2, 0.1], "roughness": 0.7}},
                {"BoxCollider": {}},
            ]}},
            {"SetComponent": {"entity": "floor", "component": {"Material": {"roughness": 0.9}}}},
            "Undo",
        ]],
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveParams {
    /// Where to save, from the project folder, with / and ending in .ron.
    /// Without it, the file the scene was opened from or created for. Folders
    /// are created as needed.
    path: Option<String>,
    /// Replaces a file that has something else, which is lost: one this scene
    /// did not come from, or one that changed on disk meanwhile.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ScreenshotParams {
    /// Pixels, from 16 to 1920. 1280 by default.
    width: Option<u32>,
    /// Pixels, from 16 to 1080. 720 by default.
    height: Option<u32>,
    /// Looks from another place, without changing the scene. In a 3D scene,
    /// position and target; the field of view, the exposure and the bloom are
    /// still those of its Camera. In a 2D scene, position and optionally height.
    camera: Option<View>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProfileParams {
    /// Pixels, from 16 to 1920. 1280 by default.
    width: Option<u32>,
    /// Pixels, from 16 to 1080. 720 by default.
    height: Option<u32>,
    /// Frames to measure, from 1 to 600, after 30 of warm-up. 120 by default.
    frames: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReadMaterialParams {
    /// Material file, from the project folder, with / and ending in
    /// .material.ron, such as "materials/bark.material.ron".
    path: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WriteMaterialParams {
    /// Material file, from the project folder, with / and ending in
    /// .material.ron, such as "materials/bark.material.ron". Folders are created
    /// as needed.
    path: String,
    /// The whole material: a field you omit takes its default, it does not keep
    /// its value. `schema` has its fields in `material_file`.
    #[schemars(schema_with = "material")]
    material: Value,
}

fn material(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "object",
        "examples": [
            {"texture": {"Recipe": {"kind": "Stone", "seed": 7}}, "size": 2},
            {"color": [0.8, 0.1, 0.1], "roughness": 0.3},
        ],
    })
}

impl Server {
    /// Starts the thread, which ends along with the last clone.
    pub fn new(project: Project) -> io::Result<Self> {
        let mut desk = Desk::new(project);
        let writing = desk.writing();
        let (jobs, queue) = mpsc::channel::<Job>();
        thread::Builder::new()
            .name("desk".to_owned())
            .spawn(move || {
                for job in queue {
                    job(&mut desk);
                }
            })?;
        Ok(Self { jobs, writing })
    }

    async fn run(
        &self,
        context: RequestContext<RoleServer>,
        work: impl FnOnce(&mut Desk) -> Result<Reply, String> + Send + 'static,
    ) -> CallToolResult {
        let (answer, answered) = oneshot::channel();
        let cancelled = context.ct;
        let job: Job = Box::new(move |desk| {
            // The client gave up on it before its turn, or left.
            if cancelled.is_cancelled() {
                return;
            }
            let result = desk.guarded(work);
            // Fails if the client left, and then nobody is waiting.
            let _ = answer.send((result, desk.take_notes()));
        });
        let sent = self.jobs.send(job).is_ok();
        match answered.await {
            Ok((result, notes)) => reply(result, notes),
            Err(_) if sent => failure("the call was cancelled before it started"),
            Err(_) => failure("the server is closing. Start it again"),
        }
    }
}

fn failure(text: &str) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(text)])
}

/// The result first, then what else there is to know, then the picture.
fn reply(result: Result<Reply, String>, notes: Vec<String>) -> CallToolResult {
    let notes = notes
        .into_iter()
        .map(|note| ContentBlock::text(format!("Note: {note}")));
    match result {
        Ok(Reply { json, image }) => {
            let mut content = vec![ContentBlock::text(json)];
            content.extend(notes);
            content.extend(
                image.map(|png| ContentBlock::image(BASE64_STANDARD.encode(png), "image/png")),
            );
            CallToolResult::success(content)
        }
        Err(error) => {
            let mut content = vec![ContentBlock::text(error)];
            content.extend(notes);
            CallToolResult::error(content)
        }
    }
}

#[tool_router]
impl Server {
    #[tool(
        description = "Everything a scene can have: each component with its fields, units, limits, \
                       defaults and an example, and each command of `apply` with an example. Call it \
                       once before the first apply. Components are written as in the examples: \
                       {\"Material\": {\"roughness\": 0.9}}, or {\"Shape\": \"Cube\"} for the ones \
                       that are a choice.",
        annotations(
            title = "Describe components and commands",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn schema(
        &self,
        Parameters(params): Parameters<SchemaParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.run(context, move |desk| {
            desk.schema(params.component.as_deref())
        })
        .await
    }

    #[tool(
        description = "Lists the scenes (.ron), 3D models (.gltf and .glb), images (.png), animations \
                       (.clip), materials (.material.ron) and input scripts of the project. With a \
                       scene open, each model also has its model_path, each image its image_path, \
                       each animation its clips_path and each material its material_path: what to \
                       write in Model.path, Sprite.image, Animation.file or Surface.path of that \
                       scene.",
        annotations(title = "List files", read_only_hint = true, open_world_hint = false)
    )]
    async fn list_files(&self, context: RequestContext<RoleServer>) -> CallToolResult {
        self.run(context, Desk::list_files).await
    }

    #[tool(
        description = "Starts an empty scene that save_scene will write to `path`, which must not \
                       exist yet. Nothing is written now. It takes the place of the scene that is \
                       open.",
        annotations(
            title = "New scene",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn new_scene(
        &self,
        Parameters(params): Parameters<OpenParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.run(context, move |desk| {
            desk.new_scene(&params.path, params.discard_changes)
        })
        .await
    }

    #[tool(
        description = "Opens a scene file, for the other tools to work on. It takes the place of \
                       the scene that is open. If someone else changes the file later, the next \
                       tool that uses the scene loads it again, unless you have unsaved changes, and \
                       says so in a note.",
        annotations(
            title = "Open scene",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn open_scene(
        &self,
        Parameters(params): Parameters<OpenParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.run(context, move |desk| {
            desk.open_scene(&params.path, params.discard_changes)
        })
        .await
    }

    #[tool(
        description = "Shows the open scene. Without `entities`, every entity with its id, name, \
                       parent and the names of its components, parents before children. With ids, \
                       those entities with every value, in the form `apply` takes.",
        annotations(
            title = "Inspect scene",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn inspect(
        &self,
        Parameters(params): Parameters<InspectParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.run(context, move |desk| {
            desk.inspect(params.entities.as_deref())
        })
        .await
    }

    #[tool(
        description = "Changes the open scene, in memory, with a list of commands: Create, Delete, \
                       Rename, Duplicate, Reparent, SetComponent, RemoveComponent, Undo and Redo. \
                       The list is all or nothing: if a command fails, none counts. SetComponent \
                       replaces the WHOLE component: a field you omit goes back to its default, it \
                       does not keep its value. Lengths are in meters, angles in degrees, colors in \
                       linear RGB, and +Y is up. Returns the ids each command changed, among them \
                       the ids made by Create and Duplicate. To load or save, use open_scene and \
                       save_scene.",
        annotations(
            title = "Edit scene",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn apply(
        &self,
        Parameters(params): Parameters<ApplyParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.run(context, move |desk| desk.apply(params.commands))
            .await
    }

    #[tool(
        description = "Shows a material file with every value, in the form write_material takes.",
        annotations(
            title = "Read material",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn read_material(
        &self,
        Parameters(params): Parameters<ReadMaterialParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.run(context, move |desk| desk.read_material(&params.path))
            .await
    }

    #[tool(
        description = "Writes a material file, which any object of any scene can use through \
                       Surface: a plain color, a texture made from one of six recipes (Bark, Leaf, \
                       Soil, Stone, Wood, Metal), or PNG images of the project. It goes to the disk \
                       right away, and every scene that uses the file changes with it. To replace \
                       one, call read_material first. Returns the material_path to write in \
                       Surface of the open scene.",
        annotations(
            title = "Write material",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn write_material(
        &self,
        Parameters(params): Parameters<WriteMaterialParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.run(context, move |desk| {
            desk.write_material(&params.path, params.material)
        })
        .await
    }

    #[tool(
        description = "Writes the open scene to its file, or to `path`, which becomes its file. It \
                       never replaces something else unless told to: if the file changed on disk \
                       since it was opened, or is not the one this scene came from, it fails and \
                       says what you can do.",
        annotations(
            title = "Save scene",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn save_scene(
        &self,
        Parameters(params): Parameters<SaveParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.run(context, move |desk| {
            desk.save_scene(params.path.as_deref(), params.overwrite)
        })
        .await
    }

    #[tool(
        description = "Looks for problems in the open scene that `apply` does not see: model files \
                       that are missing or broken, animations that are missing, broken or do not fit the model, images that are \
                       missing or do not fit their grid, boxes of light that cannot be baked, and baked light that is out of date. Returns ok and the \
                       problems, each with how to fix it.",
        annotations(title = "Check scene", read_only_hint = true, open_world_hint = false)
    )]
    async fn check(&self, context: RequestContext<RoleServer>) -> CallToolResult {
        self.run(context, Desk::check).await
    }

    #[tool(
        description = "Draws the open scene as it is now, saved or not, and returns a PNG picture. \
                       It looks through the Camera or Camera2d of the scene, or from `camera`; \
                       sprites in a scene without any are framed from the front. Physics does not \
                       run: use play for that. Look at the scene from more than one place before \
                       you call it done.",
        annotations(
            title = "Take a picture",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn screenshot(
        &self,
        Parameters(params): Parameters<ScreenshotParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.run(context, move |desk| {
            desk.screenshot(params.width, params.height, params.camera)
        })
        .await
    }

    #[tool(
        description = "Works out the indirect light of the scene ahead of time and writes it next \
                       to its file, as room.light for room.ron. The scene needs a LightVolume or a \
                       ReflectionProbe that covers a room, and must be saved. 2D scenes have no light \
                       to bake. It can take from \
                       seconds to minutes. Do it again after changing shapes, models, materials, \
                       lights or the sky.",
        annotations(
            title = "Bake light",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn bake(&self, context: RequestContext<RoleServer>) -> CallToolResult {
        self.run(context, Desk::bake).await
    }

    #[tool(
        description = "Measures how long the open scene takes to draw, in milliseconds of CPU and \
                       GPU, for the whole frame and for each pass: median, 95th percentile and \
                       longest. 16.6 ms is 60 frames per second.",
        annotations(
            title = "Measure speed",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn profile(
        &self,
        Parameters(params): Parameters<ProfileParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.run(context, move |desk| {
            desk.profile(params.width, params.height, params.frames)
        })
        .await
    }

    #[tool(
        description = "Plays the open scene, saved or not, with physics and with what the player \
                       does in the script, without a window or sound, and returns where it ended: \
                       the walker or the 2D walker, whatever moves (world positions in meters, rotations in degrees), \
                       the texts on the screen and the sounds. It does not change the scene. The \
                       same script always gives the same result.",
        annotations(title = "Play scene", read_only_hint = true, open_world_hint = false)
    )]
    async fn play(
        &self,
        Parameters(options): Parameters<PlayOptions>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        self.run(context, move |desk| desk.play(options)).await
    }
}

#[tool_handler]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let capabilities = ServerCapabilities::builder().enable_tools().build();
        ServerConfig::new(capabilities)
            .with_server_info(Implementation::new("quilha-mcp", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

/// Serves `project` over stdin and stdout until the client closes stdin. Then
/// the process should end at once: a tool may still be running in its thread,
/// but it cannot write a scene anymore.
pub fn serve(project: Project) -> Result<(), ServeError> {
    let server = Server::new(project).map_err(ServeError::Start)?;
    let writing = server.writing.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(ServeError::Start)?;
    let ended = runtime.block_on(async {
        let session = match server.serve(rmcp::transport::stdio()).await {
            Ok(session) => session,
            // It left before saying anything.
            Err(ServerInitializeError::ConnectionClosed(_)) => return Ok(()),
            Err(error) => return Err(ServeError::Session(Box::new(error))),
        };
        if let Err(error) = session.waiting().await {
            tracing::error!("the MCP session ended badly: {error}");
        }
        Ok(())
    });
    // Waits for a scene that is being written, and lets no other start. Light
    // needs no lock: its file only takes the name when it is whole.
    let last = writing.lock().unwrap_or_else(PoisonError::into_inner);
    std::mem::forget(last);
    // Reading stdin cannot be interrupted, and would hold the process.
    runtime.shutdown_background();
    ended
}
