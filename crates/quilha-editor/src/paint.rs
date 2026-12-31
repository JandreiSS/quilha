//! The editor and its interface together, drawn on any target.
//!
//! A window and a test do the same: [`Workbench::update`] with what happened,
//! and then [`Workbench::paint`].

use std::mem;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::epaint::{ClippedShape, textures::TexturesDelta};
use egui::{Context, PlatformOutput, RawInput, TextureId, ViewportId};
use egui_wgpu::{RendererOptions, ScreenDescriptor};
use quilha_engine::render::{
    Gpu, Lighting, OffscreenTarget, RenderError, Renderer, Resolution, Upscaler, View,
};
use quilha_engine::{EngineError, ProjectError};

use crate::prefs::PanelSizes;
use crate::state::Editor;
use crate::texts::{self, Language, Message, say};
use crate::ui::{Interface, Marks, Picture, UiOutput};

/// Frames of the scene after the last change, for its edges and shadows to
/// settle.
const SETTLE: u32 = 32;
/// The same with traced light, which takes longer to gather.
const SETTLE_TRACED: u32 = 64;
/// Frames that a new size has to last before the picture is made again. Until
/// then the last picture is shown, as while the panels are being resized.
const PATIENCE: u32 = 8;

/// What stops the editor. Shown as it is, it is in English.
#[derive(Debug, thiserror::Error)]
pub enum EditorError {
    Engine(#[from] EngineError),
    Render(#[from] RenderError),
    Project(#[from] ProjectError),
    /// The editor had to end. Both are whole sentences.
    Stopped {
        cause: Message,
        kept: Message,
    },
    /// What is wrong with a scene.
    Scene(Message),
    /// Why the scene to play did not come.
    NoScene(Message),
    NoMark {
        name: String,
        close: String,
    },
    Hidden(String),
    Disabled(String),
    /// For as many seconds.
    Restless(u64),
}

impl EditorError {
    pub fn text(&self, language: Language) -> String {
        match self {
            Self::Engine(error) => texts::engine_error(language, error),
            Self::Render(error) => texts::render_error(language, error),
            Self::Project(error) => texts::project_error(language, error),
            Self::Stopped { cause, kept } => {
                format!("{}\n{}", cause.get(language), kept.get(language))
            }
            Self::Scene(problems) => problems.get(language).to_owned(),
            Self::NoScene(why) => {
                let why = why.get(language);
                say!(
                    language,
                    "the scene to play did not come: {why}. The option --play is for the editor, \
                     which sends the scene by the standard input. Open the scene in the editor \
                     and use Play",
                    "a cena a testar não chegou: {why}. A opção --play é usada pelo próprio \
                     editor, que manda a cena pela entrada padrão. Abra a cena no editor e use \
                     Testar",
                )
            }
            Self::NoMark { name, close } => say!(
                language,
                "there is no control {name:?} on the screen. Similar ones: {close}",
                "não há um controle {name:?} na tela. Parecidos: {close}",
            ),
            Self::Hidden(name) => say!(
                language,
                "{name:?} is out of the screen. Use a larger picture, or open its panel",
                "{name:?} está fora da tela. Use uma imagem maior, ou abra o painel dele",
            ),
            Self::Disabled(name) => say!(
                language,
                "{name:?} is disabled, for it would do nothing now",
                "{name:?} está desligado, pois agora não faria nada",
            ),
            Self::Restless(seconds) => say!(
                language,
                "the editor did not stop changing in {seconds} seconds. A model of the scene may \
                 be too large, or the disk stopped",
                "o editor não parou de mudar em {seconds} segundos. Um modelo da cena pode ser \
                 grande demais, ou a leitura do disco parou",
            ),
        }
    }
}

impl std::fmt::Display for EditorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text(Language::English))
    }
}

/// What the window has to do after a frame.
pub struct Update {
    /// For `egui_winit::State::handle_platform_output`.
    pub platform: PlatformOutput,
    /// Hold the mouse and hide it: it is turning the camera. Its raw movement
    /// goes to egui as `MouseMoved`.
    pub look: bool,
    /// When to draw again, if nothing happens before.
    pub repaint_after: Duration,
}

/// A whole editor, without a window.
pub struct Workbench {
    pub editor: Editor,
    ctx: Context,
    interface: Interface,
    egui: egui_wgpu::Renderer,
    /// Of the scene.
    renderer: Renderer,
    canvas: Option<Canvas>,
    /// The size asked for, and for how many frames.
    wanted: Option<((u32, u32), u32)>,
    drawn: Option<Drawn>,
    /// Frames of the scene still to draw.
    left: u32,
    pictures: u64,
    interface_time: Duration,

    // Of the last update, to paint.
    shapes: Vec<ClippedShape>,
    pixels_per_point: f32,
    textures: TexturesDelta,
}

/// Where the scene is drawn, to be shown by egui.
struct Canvas {
    target: OffscreenTarget,
    size: (u32, u32),
    texture: TextureId,
}

/// All that the picture of the scene depends on.
#[derive(PartialEq)]
struct Drawn {
    revision: u64,
    camera: [u32; 6],
    shot: u64,
    size: (u32, u32),
    lighting: Lighting,
    resolution: Resolution,
    upscaler: Upscaler,
}

impl Workbench {
    /// To paint on targets of `format`.
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat, mut editor: Editor) -> Self {
        editor.set_no_ray_tracing(gpu.no_ray_tracing());
        editor.set_no_dlss(gpu.no_dlss());
        let ctx = Context::default();
        let options = RendererOptions {
            // It would change the pixels of the scene.
            dithering: false,
            ..RendererOptions::default()
        };
        Self {
            editor,
            interface: Interface::new(&ctx),
            ctx,
            egui: egui_wgpu::Renderer::new(gpu.device(), format, options),
            renderer: Renderer::new(gpu, OffscreenTarget::FORMAT),
            canvas: None,
            wanted: None,
            drawn: None,
            left: 0,
            pictures: 0,
            interface_time: Duration::ZERO,
            shapes: Vec::new(),
            pixels_per_point: 1.0,
            textures: TexturesDelta::default(),
        }
    }

    /// For `egui_winit::State`.
    pub fn context(&self) -> &Context {
        &self.ctx
    }

    pub fn marks(&self) -> &Marks {
        self.interface.marks()
    }

    pub fn panel_sizes(&self) -> PanelSizes {
        self.interface.panel_sizes()
    }

    /// Only before the first update.
    pub fn set_panel_sizes(&mut self, sizes: PanelSizes) {
        self.interface.set_panel_sizes(sizes);
    }

    /// The scenes that were open before, by their whole paths.
    pub fn set_recent(&mut self, paths: &[String]) {
        self.interface.set_recent(&self.editor, paths);
    }

    /// Shows how the files look, keeping the pictures in `cache`, which nobody
    /// else touches.
    pub fn draw_thumbnails(&mut self, cache: Option<PathBuf>) {
        self.interface.draw_thumbnails(cache);
    }

    /// Whether there are pictures of files on their way.
    pub fn is_drawing_thumbnails(&self) -> bool {
        self.interface.is_drawing_thumbnails()
    }

    /// Letters as in the rest of the system. Without this, they are the same
    /// everywhere.
    pub fn use_system_fonts(&self) {
        Interface::use_system_fonts(&self.ctx);
    }

    /// Scrolls to a control in the next update.
    pub fn reveal(&mut self, name: &str) {
        self.interface.reveal(name);
    }

    /// Whether a file of animations is being read.
    pub fn is_reading(&self) -> bool {
        self.interface.is_reading()
    }

    /// Whether the picture or the list of files is still changing by itself.
    pub fn is_busy(&self) -> bool {
        let size = self.canvas.as_ref().map(|canvas| canvas.size);
        let resizing = self.wanted.is_some_and(|(wanted, _)| Some(wanted) != size);
        let drawing = self.left > 0 && self.wanted.is_some() && !self.editor.is_playing();
        self.editor.is_loading() || resizing || drawing || self.interface.is_busy()
    }

    /// How many times the scene was drawn.
    pub fn pictures(&self) -> u64 {
        self.pictures
    }

    /// What the interface took from the CPU in the last [`Self::update`] and in the
    /// [`Self::paint`] after it: the panels and their triangles.
    pub fn interface_time(&self) -> Duration {
        self.interface_time
    }

    /// The last picture of the scene, without the interface.
    pub fn scene_target(&self) -> Option<&OffscreenTarget> {
        self.canvas.as_ref().map(|canvas| &canvas.target)
    }

    /// One frame: what happened, the interface, the edits and the picture of the
    /// scene, which is only drawn if something changed. Only what stops the
    /// editor is an error.
    pub fn update(&mut self, gpu: &Gpu, input: RawInput) -> Result<Update, EditorError> {
        self.fit(gpu)?;
        let picture = self.canvas.as_ref().map(|canvas| Picture {
            texture: canvas.texture,
            size: canvas.size,
        });
        let mut output = UiOutput::default();
        let start = Instant::now();
        let full = self.ctx.run_ui(input, |ui| {
            output = self.interface.show(ui, &mut self.editor, picture);
        });
        self.interface_time = start.elapsed();
        self.shapes = full.shapes;
        self.pixels_per_point = full.pixels_per_point;
        self.textures.append(full.textures_delta);

        let edited = !output.edits.is_empty();
        for edit in output.edits {
            self.editor.perform(edit);
        }
        self.wanted = match (output.viewport, self.wanted) {
            (Some(size), Some((last, frames))) if size == last => Some((size, frames + 1)),
            (size, _) => size.map(|size| (size, 0)),
        };
        // The first screen has no picture of the scene to wait for.
        let first = self.canvas.is_none() && self.wanted.is_some();
        if first {
            self.fit(gpu)?;
        }
        self.editor.load(gpu, &mut self.renderer)?;
        if output.viewport.is_some() && !self.editor.is_playing() {
            self.draw_scene(gpu)?;
        }

        let root = full.viewport_output.get(&ViewportId::ROOT);
        let repaint_after = if edited || first || output.look || self.is_busy() {
            Duration::ZERO
        } else {
            root.map_or(Duration::MAX, |root| root.repaint_delay)
        };
        Ok(Update {
            platform: full.platform_output,
            look: output.look,
            repaint_after,
        })
    }

    /// Gives the picture of the scene the size it has on the screen. The same
    /// texture of egui goes on, so none is left behind.
    fn fit(&mut self, gpu: &Gpu) -> Result<(), EditorError> {
        let Some((size, frames)) = self.wanted else {
            return Ok(());
        };
        let known = self
            .canvas
            .as_ref()
            .map(|canvas| (canvas.size, canvas.texture));
        if known.is_some_and(|(now, _)| now == size || frames < PATIENCE) {
            return Ok(());
        }
        let target = OffscreenTarget::sampled(gpu, size.0, size.1)?;
        let view = target.stored_view();
        // Smooth while it is shown at another size. At its own, it is the same.
        let filter = wgpu::FilterMode::Linear;
        let device = gpu.device();
        let texture = match known {
            Some((_, texture)) => {
                self.egui
                    .update_egui_texture_from_wgpu_texture(device, &view, filter, texture);
                texture
            }
            None => self.egui.register_native_texture(device, &view, filter),
        };
        self.canvas = Some(Canvas {
            target,
            size,
            texture,
        });
        Ok(())
    }

    fn draw_scene(&mut self, gpu: &Gpu) -> Result<(), EditorError> {
        let Some(canvas) = &self.canvas else {
            return Ok(());
        };
        let lighting = self.editor.options.lighting;
        let resolution = self.editor.options.resolution;
        self.renderer.set_resolution(resolution);
        let upscaler = match self.editor.no_dlss() {
            None => self.editor.options.upscaler,
            Some(_) => Upscaler::Own,
        };
        self.renderer.set_upscaler(upscaler);
        // Each scene has a new renderer, so it is told every time.
        self.renderer
            .set_lighting(match self.editor.no_ray_tracing() {
                None => lighting,
                Some(_) => Lighting::Baked,
            });
        let camera = &self.editor.view.camera;
        let [x, y, z] = camera.position.to_array();
        let drawn = Drawn {
            revision: self.editor.revision(),
            camera: [
                x,
                y,
                z,
                camera.yaw,
                camera.pitch,
                // Of a flat view, which comes closer without moving.
                self.editor.view.height().unwrap_or(0.0),
            ]
            .map(f32::to_bits),
            shot: camera.shot,
            size: canvas.size,
            lighting,
            resolution,
            upscaler,
        };
        if self.drawn.as_ref() != Some(&drawn) {
            self.drawn = Some(drawn);
            self.left = match self.renderer.lighting_in_use(gpu) {
                Lighting::Traced => SETTLE_TRACED,
                Lighting::Baked => SETTLE,
            };
        }
        if self.left == 0 {
            return Ok(());
        }
        let scene = self.editor.scene();
        let renderer = &mut self.renderer;
        let result = canvas.target.draw_with(gpu, |target, size| {
            renderer.render(gpu, target, size, View::Scene(&scene))
        });
        if let Err(error) = result {
            self.renderer.discard_frame();
            return Err(error.into());
        }
        self.left -= 1;
        self.pictures += 1;
        Ok(())
    }

    /// Draws the scene again as a picture of its own, which is the same whatever was
    /// drawn before it: how many frames there were depends on how long the models
    /// took to load.
    pub fn draw_still(&mut self, gpu: &Gpu) -> Result<(), RenderError> {
        let Some(canvas) = &self.canvas else {
            return Ok(());
        };
        let scene = self.editor.scene();
        let renderer = &mut self.renderer;
        renderer.set_lighting(self.editor.options.lighting);
        renderer.set_resolution(self.editor.options.resolution);
        let result = canvas.target.draw_with(gpu, |target, size| {
            renderer.render_still(gpu, target, size, View::Scene(&scene))
        });
        result.inspect_err(|_| self.renderer.discard_frame())
    }

    /// Paints what the last [`Self::update`] left, on all of `target`.
    ///
    /// Call it inside `WindowSurface::draw_with` or
    /// [`OffscreenTarget::draw_with`], which report what the GPU refuses.
    pub fn paint(
        &mut self,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        size: (u32, u32),
    ) -> Result<(), RenderError> {
        let (device, queue) = (gpu.device(), gpu.queue());
        let mut textures = mem::take(&mut self.textures);
        for (id, deltas) in &textures.set {
            for delta in deltas {
                self.egui.update_texture(device, queue, *id, delta);
            }
        }
        let start = Instant::now();
        let shapes = self.shapes.clone();
        let meshes = self.ctx.tessellate(shapes, self.pixels_per_point);
        self.interface_time += start.elapsed();
        let screen = ScreenDescriptor {
            size_in_pixels: [size.0, size.1],
            pixels_per_point: self.pixels_per_point,
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut commands = self
            .egui
            .update_buffers(device, queue, &mut encoder, &meshes, &screen);
        {
            let attachment = wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            };
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("editor"),
                color_attachments: &[Some(attachment)],
                ..Default::default()
            });
            self.egui
                .render(&mut pass.forget_lifetime(), &meshes, &screen);
        }
        commands.push(encoder.finish());
        queue.submit(commands);
        for id in &textures.free {
            self.egui.free_texture(id);
        }
        textures.clear();
        Ok(())
    }
}

impl Drop for Workbench {
    fn drop(&mut self) {
        // egui panics over textures that nobody took, even when nothing is left to
        // draw them.
        self.textures.clear();
    }
}
