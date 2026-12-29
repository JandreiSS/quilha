//! WGSL sources: embedded in the program, or read from a folder and followed
//! while it runs.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Shortest time between two looks at the shader folder.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// The WGSL files that can be edited while the program runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShaderSources {
    common: Cow<'static, str>,
    sky: Cow<'static, str>,
    brdf: Cow<'static, str>,
    environment: Cow<'static, str>,
    baked: Cow<'static, str>,
    lights: Cow<'static, str>,
    material: Cow<'static, str>,
    shadows: Cow<'static, str>,
    shadow_map: Cow<'static, str>,
    prepass: Cow<'static, str>,
    scene: Cow<'static, str>,
    capture: Cow<'static, str>,
    probes: Cow<'static, str>,
    screen: Cow<'static, str>,
    view: Cow<'static, str>,
    occlusion: Cow<'static, str>,
    reflections: Cow<'static, str>,
    fog: Cow<'static, str>,
    temporal: Cow<'static, str>,
    upscale: Cow<'static, str>,
    bloom: Cow<'static, str>,
    tonemap: Cow<'static, str>,
    sprites: Cow<'static, str>,
    overlay: Cow<'static, str>,
    triangle: Cow<'static, str>,
    rays_enable: Cow<'static, str>,
    rays: Cow<'static, str>,
    bend: Cow<'static, str>,
    surface: Cow<'static, str>,
    indirect_baked: Cow<'static, str>,
    indirect_traced: Cow<'static, str>,
    ray_probes: Cow<'static, str>,
    ray_diffuse: Cow<'static, str>,
    ray_pixels: Cow<'static, str>,
    ray_mirror: Cow<'static, str>,
    path_sum: Cow<'static, str>,
    path_scene: Cow<'static, str>,
    paths: Cow<'static, str>,
}

impl ShaderSources {
    pub const EMBEDDED: Self = Self {
        common: Cow::Borrowed(include_str!("shaders/common.wgsl")),
        sky: Cow::Borrowed(include_str!("shaders/sky.wgsl")),
        brdf: Cow::Borrowed(include_str!("shaders/brdf.wgsl")),
        environment: Cow::Borrowed(include_str!("shaders/environment.wgsl")),
        baked: Cow::Borrowed(include_str!("shaders/baked.wgsl")),
        lights: Cow::Borrowed(include_str!("shaders/lights.wgsl")),
        material: Cow::Borrowed(include_str!("shaders/material.wgsl")),
        shadows: Cow::Borrowed(include_str!("shaders/shadows.wgsl")),
        shadow_map: Cow::Borrowed(include_str!("shaders/shadow_map.wgsl")),
        prepass: Cow::Borrowed(include_str!("shaders/prepass.wgsl")),
        scene: Cow::Borrowed(include_str!("shaders/scene.wgsl")),
        capture: Cow::Borrowed(include_str!("shaders/capture.wgsl")),
        probes: Cow::Borrowed(include_str!("shaders/probes.wgsl")),
        screen: Cow::Borrowed(include_str!("shaders/screen.wgsl")),
        view: Cow::Borrowed(include_str!("shaders/view.wgsl")),
        occlusion: Cow::Borrowed(include_str!("shaders/occlusion.wgsl")),
        reflections: Cow::Borrowed(include_str!("shaders/reflections.wgsl")),
        fog: Cow::Borrowed(include_str!("shaders/fog.wgsl")),
        temporal: Cow::Borrowed(include_str!("shaders/temporal.wgsl")),
        upscale: Cow::Borrowed(include_str!("shaders/upscale.wgsl")),
        bloom: Cow::Borrowed(include_str!("shaders/bloom.wgsl")),
        tonemap: Cow::Borrowed(include_str!("shaders/tonemap.wgsl")),
        sprites: Cow::Borrowed(include_str!("shaders/sprites.wgsl")),
        overlay: Cow::Borrowed(include_str!("shaders/overlay.wgsl")),
        triangle: Cow::Borrowed(include_str!("shaders/triangle.wgsl")),
        rays_enable: Cow::Borrowed(include_str!("shaders/rays_enable.wgsl")),
        rays: Cow::Borrowed(include_str!("shaders/rays.wgsl")),
        bend: Cow::Borrowed(include_str!("shaders/bend.wgsl")),
        surface: Cow::Borrowed(include_str!("shaders/surface.wgsl")),
        indirect_baked: Cow::Borrowed(include_str!("shaders/indirect_baked.wgsl")),
        indirect_traced: Cow::Borrowed(include_str!("shaders/indirect_traced.wgsl")),
        ray_probes: Cow::Borrowed(include_str!("shaders/ray_probes.wgsl")),
        ray_diffuse: Cow::Borrowed(include_str!("shaders/ray_diffuse.wgsl")),
        ray_pixels: Cow::Borrowed(include_str!("shaders/ray_pixels.wgsl")),
        ray_mirror: Cow::Borrowed(include_str!("shaders/ray_mirror.wgsl")),
        path_sum: Cow::Borrowed(include_str!("shaders/path_sum.wgsl")),
        path_scene: Cow::Borrowed(include_str!("shaders/path_scene.wgsl")),
        paths: Cow::Borrowed(include_str!("shaders/paths.wgsl")),
    };

    fn read(folder: &Path) -> Result<Self, String> {
        let file = |name| {
            let path = folder.join(name);
            match std::fs::read_to_string(&path) {
                Ok(text) if text.trim().is_empty() => Err(format!("{} is empty", path.display())),
                Ok(text) => Ok(Cow::Owned(text)),
                Err(error) => Err(format!("could not read {}: {error}", path.display())),
            }
        };
        Ok(Self {
            common: file("common.wgsl")?,
            sky: file("sky.wgsl")?,
            brdf: file("brdf.wgsl")?,
            environment: file("environment.wgsl")?,
            baked: file("baked.wgsl")?,
            lights: file("lights.wgsl")?,
            material: file("material.wgsl")?,
            shadows: file("shadows.wgsl")?,
            shadow_map: file("shadow_map.wgsl")?,
            prepass: file("prepass.wgsl")?,
            scene: file("scene.wgsl")?,
            capture: file("capture.wgsl")?,
            probes: file("probes.wgsl")?,
            screen: file("screen.wgsl")?,
            view: file("view.wgsl")?,
            occlusion: file("occlusion.wgsl")?,
            reflections: file("reflections.wgsl")?,
            fog: file("fog.wgsl")?,
            temporal: file("temporal.wgsl")?,
            upscale: file("upscale.wgsl")?,
            bloom: file("bloom.wgsl")?,
            tonemap: file("tonemap.wgsl")?,
            sprites: file("sprites.wgsl")?,
            overlay: file("overlay.wgsl")?,
            triangle: file("triangle.wgsl")?,
            rays_enable: file("rays_enable.wgsl")?,
            rays: file("rays.wgsl")?,
            bend: file("bend.wgsl")?,
            surface: file("surface.wgsl")?,
            indirect_baked: file("indirect_baked.wgsl")?,
            indirect_traced: file("indirect_traced.wgsl")?,
            ray_probes: file("ray_probes.wgsl")?,
            ray_diffuse: file("ray_diffuse.wgsl")?,
            ray_pixels: file("ray_pixels.wgsl")?,
            ray_mirror: file("ray_mirror.wgsl")?,
            path_sum: file("path_sum.wgsl")?,
            path_scene: file("path_scene.wgsl")?,
            paths: file("paths.wgsl")?,
        })
    }

    /// Meshes and sky, lit and in the prepass.
    pub fn scene(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "scene",
            files: vec![
                ("common.wgsl", &self.common),
                ("sky.wgsl", &self.sky),
                ("brdf.wgsl", &self.brdf),
                ("baked.wgsl", &self.baked),
                ("lights.wgsl", &self.lights),
                ("shadows.wgsl", &self.shadows),
                ("material.wgsl", &self.material),
                ("surface.wgsl", &self.surface),
                ("indirect_baked.wgsl", &self.indirect_baked),
                ("scene.wgsl", &self.scene),
                ("prepass.wgsl", &self.prepass),
            ],
        }
    }

    /// Like [`ShaderSources::scene`], with the light that rays find.
    pub fn traced_scene(&self) -> ShaderModule<'_> {
        let mut module = self.scene();
        module.label = "traced scene";
        for file in &mut module.files {
            if file.0 == "indirect_baked.wgsl" {
                *file = ("indirect_traced.wgsl", &self.indirect_traced);
            }
        }
        module
    }

    /// Meshes and sky as the probes of baked light see them.
    pub fn capture(&self) -> ShaderModule<'_> {
        let mut module = self.scene();
        module.label = "capture";
        module.files.push(("capture.wgsl", &self.capture));
        module
    }

    /// What the probes keep of what they see.
    pub fn probes(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "probes",
            files: vec![
                ("common.wgsl", &self.common),
                ("brdf.wgsl", &self.brdf),
                ("screen.wgsl", &self.screen),
                ("probes.wgsl", &self.probes),
            ],
        }
    }

    /// Depth of what a light sees.
    pub fn shadow_map(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "shadow map",
            files: vec![
                ("common.wgsl", &self.common),
                ("material.wgsl", &self.material),
                ("shadow_map.wgsl", &self.shadow_map),
            ],
        }
    }

    /// The tables that light surfaces from the sky.
    pub fn environment(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "environment",
            files: vec![
                ("common.wgsl", &self.common),
                ("sky.wgsl", &self.sky),
                ("brdf.wgsl", &self.brdf),
                ("screen.wgsl", &self.screen),
                ("environment.wgsl", &self.environment),
            ],
        }
    }

    /// Light from around that reaches each pixel.
    pub fn occlusion(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "occlusion",
            files: vec![
                ("common.wgsl", &self.common),
                ("screen.wgsl", &self.screen),
                ("view.wgsl", &self.view),
                ("occlusion.wgsl", &self.occlusion),
            ],
        }
    }

    /// What smooth surfaces show of the rest of the picture.
    pub fn reflections(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "reflections",
            files: vec![
                ("common.wgsl", &self.common),
                ("screen.wgsl", &self.screen),
                ("view.wgsl", &self.view),
                ("reflections.wgsl", &self.reflections),
            ],
        }
    }

    /// Light that the air sends to the camera.
    pub fn fog(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "fog",
            files: vec![
                ("common.wgsl", &self.common),
                ("brdf.wgsl", &self.brdf),
                ("baked.wgsl", &self.baked),
                ("lights.wgsl", &self.lights),
                ("shadows.wgsl", &self.shadows),
                ("screen.wgsl", &self.screen),
                ("view.wgsl", &self.view),
                ("fog.wgsl", &self.fog),
            ],
        }
    }

    /// Joins each picture to the ones before it.
    pub fn temporal(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "temporal",
            files: vec![
                ("common.wgsl", &self.common),
                ("screen.wgsl", &self.screen),
                ("temporal.wgsl", &self.temporal),
                ("upscale.wgsl", &self.upscale),
            ],
        }
    }

    /// Light spread around bright things.
    pub fn bloom(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "bloom",
            files: vec![("screen.wgsl", &self.screen), ("bloom.wgsl", &self.bloom)],
        }
    }

    pub fn tonemap(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "tonemap",
            files: vec![
                ("common.wgsl", &self.common),
                ("screen.wgsl", &self.screen),
                ("tonemap.wgsl", &self.tonemap),
            ],
        }
    }

    /// Flat images over the finished picture.
    pub fn sprites(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "sprites",
            files: vec![("sprites.wgsl", &self.sprites)],
        }
    }

    /// Text and boxes over the finished picture.
    pub fn overlay(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "overlay",
            files: vec![
                ("common.wgsl", &self.common),
                ("overlay.wgsl", &self.overlay),
            ],
        }
    }

    pub fn triangle(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "triangle",
            files: vec![("triangle.wgsl", &self.triangle)],
        }
    }

    /// Poses of skinned meshes, for the rays.
    pub fn bend(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "bend",
            files: vec![("common.wgsl", &self.common), ("bend.wgsl", &self.bend)],
        }
    }

    /// What finds and lights things with rays, for the shaders that trace them.
    pub fn rays(&self) -> ShaderModule<'_> {
        ShaderModule {
            label: "rays",
            files: vec![
                ("rays_enable.wgsl", &self.rays_enable),
                ("common.wgsl", &self.common),
                ("sky.wgsl", &self.sky),
                ("brdf.wgsl", &self.brdf),
                ("baked.wgsl", &self.baked),
                ("lights.wgsl", &self.lights),
                ("shadows.wgsl", &self.shadows),
                ("surface.wgsl", &self.surface),
                ("rays.wgsl", &self.rays),
            ],
        }
    }

    /// The probes that rays keep up to date.
    pub fn ray_probes(&self) -> ShaderModule<'_> {
        let mut module = self.rays();
        module.label = "ray probes";
        module.files.push(("screen.wgsl", &self.screen));
        module.files.push(("ray_probes.wgsl", &self.ray_probes));
        module
    }

    /// Rays that leave the surfaces of the picture.
    fn ray_pixels(&self) -> ShaderModule<'_> {
        let mut module = self.rays();
        module.files.push(("screen.wgsl", &self.screen));
        module.files.push(("view.wgsl", &self.view));
        module.files.push(("ray_pixels.wgsl", &self.ray_pixels));
        module
    }

    /// Light from everywhere on surfaces.
    pub fn ray_diffuse(&self) -> ShaderModule<'_> {
        let mut module = self.ray_pixels();
        module.label = "ray diffuse";
        module.files.push(("ray_diffuse.wgsl", &self.ray_diffuse));
        module
    }

    /// What surfaces reflect.
    pub fn ray_mirror(&self) -> ShaderModule<'_> {
        let mut module = self.ray_pixels();
        module.label = "ray mirror";
        module.files.push(("ray_mirror.wgsl", &self.ray_mirror));
        module
    }

    /// Meshes lit by whole paths of light.
    pub fn path_scene(&self) -> ShaderModule<'_> {
        let mut module = self.rays();
        module.label = "path scene";
        for file in self.traced_scene().files {
            if !module.files.contains(&file) {
                module.files.push(file);
            }
        }
        module.files.push(("paths.wgsl", &self.paths));
        module.files.push(("path_scene.wgsl", &self.path_scene));
        module
    }

    /// The average of many pictures of [`ShaderSources::path_scene`].
    pub fn path_sum(&self) -> ShaderModule<'_> {
        let mut module = self.rays();
        module.label = "path sum";
        for file in self.fog().files {
            if !module.files.contains(&file) {
                module.files.push(file);
            }
        }
        module.files.push(("paths.wgsl", &self.paths));
        module.files.push(("path_sum.wgsl", &self.path_sum));
        module
    }

    /// Helps to find the line of an error, which counts from the start of the
    /// joined text.
    pub fn line_guide(&self) -> String {
        [
            self.scene(),
            self.shadow_map(),
            self.environment(),
            self.occlusion(),
            self.reflections(),
            self.fog(),
            self.temporal(),
            self.bloom(),
            self.tonemap(),
            self.sprites(),
            self.overlay(),
            self.triangle(),
            self.capture(),
            self.probes(),
            self.bend(),
            self.traced_scene(),
            self.ray_probes(),
            self.ray_diffuse(),
            self.ray_mirror(),
            self.path_scene(),
            self.path_sum(),
        ]
        .map(|module| module.line_guide())
        .join("\n")
    }
}

/// Files that are compiled together. WGSL accepts declarations in any order, so
/// joining them is enough.
pub(crate) struct ShaderModule<'a> {
    label: &'static str,
    files: Vec<(&'static str, &'a str)>,
}

impl ShaderModule<'_> {
    pub fn compile(&self, device: &wgpu::Device) -> wgpu::ShaderModule {
        device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(self.label),
            source: wgpu::ShaderSource::Wgsl(self.text().into()),
        })
    }

    pub fn text(&self) -> String {
        let files: Vec<_> = self.files.iter().map(|(_, text)| *text).collect();
        files.join("\n")
    }

    fn line_guide(&self) -> String {
        let mut line = 1;
        let starts: Vec<_> = self
            .files
            .iter()
            .map(|(name, text)| {
                let start = line;
                line += text.matches('\n').count() + 1;
                format!("{name} at line {start}")
            })
            .collect();
        format!(
            "Shader \"{}\" joins these files: {}",
            self.label,
            starts.join(", ")
        )
    }
}

/// Notices edits in a folder of shaders. It compares contents, because file
/// times are too coarse and some editors keep them.
pub(crate) struct ShaderWatch {
    folder: PathBuf,
    next_look: Instant,
    /// Result of the last look, valid or not, so each one is tried only once.
    last: Result<ShaderSources, String>,
}

impl ShaderWatch {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            next_look: Instant::now(),
            last: Ok(ShaderSources::EMBEDDED),
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// What the folder has now, if it is different from the last look.
    pub fn changed(&mut self) -> Option<Result<ShaderSources, String>> {
        let now = Instant::now();
        if now < self.next_look {
            return None;
        }
        self.next_look = now + POLL_INTERVAL;
        let current = ShaderSources::read(&self.folder);
        if current == self.last {
            return None;
        }
        self.last = current.clone();
        Some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_guide_points_to_the_start_of_each_file() {
        let sources = ShaderSources::EMBEDDED;
        let module = sources.scene();
        let (text, guide) = (module.text(), module.line_guide());
        for (name, contents) in &module.files {
            let (_, line) = guide.split_once(&format!("{name} at line ")).unwrap();
            let line: usize = line.split(',').next().unwrap().parse().unwrap();
            assert_eq!(text.lines().nth(line - 1), contents.lines().next());
        }
    }

    #[test]
    fn the_line_guide_has_every_file() {
        let guide = ShaderSources::EMBEDDED.line_guide();
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/shaders");
        let mut files = 0;
        for file in std::fs::read_dir(folder).unwrap() {
            let name = file.unwrap().file_name().into_string().unwrap();
            // Always the embedded one: it only prepares textures.
            if name == "mipmap.wgsl" {
                continue;
            }
            assert!(guide.contains(&format!("{name} at line ")), "{name}");
            files += 1;
        }
        assert!(files > 36, "{files}");
    }
}
