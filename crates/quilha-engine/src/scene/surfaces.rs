//! The materials that `Surface` components refer to: read, made and sent to the
//! GPU.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy_ecs::world::World;
use glam::Vec3;
use quilha_assets::recipe::{RECIPE_VERSION, bumps};
use quilha_assets::{Fingerprint, RgbaImage, image_size, load_image};
use quilha_render::{
    self as render, ColorSpace, Gpu, MaterialData, MaterialHandle, MeshHandle, RenderError,
    Renderer, Sampling, TextureData, TextureHandle,
};

use super::models::{Fingerprints, GpuModel, wrong_case};
use super::{
    ComponentData, Document, Images, MaterialError, MaterialFile, Model, Problem, SceneError,
    Shape, Surface, Texture,
};
use crate::EngineError;

/// The most that the images of the materials of one scene may take on the GPU.
pub(crate) const MATERIAL_BUDGET: u64 = 1 << 30;
/// The side of what a recipe makes while it is being changed.
const DRAFT_PIXELS: f32 = 256.0;

impl Surface {
    /// The material files it refers to. None of them is empty.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        let parts = self.parts.values();
        let paths = std::iter::once(&self.path).chain(parts);
        paths.map(String::as_str).filter(|path| !path.is_empty())
    }

    /// The material file of a part of a model, or `None` for the one that the
    /// model has.
    pub fn of_part(&self, part: &str) -> Option<&str> {
        let path = self.parts.get(part).unwrap_or(&self.path);
        (!path.is_empty()).then_some(path)
    }
}

/// How high white is in an image of height, as a part of the side of the image. The
/// file of the material has `bumps` for more or less.
const IMAGE_RELIEF: f32 = 0.02;

/// Images of a material on the CPU.
#[derive(Default)]
struct Maps {
    color: Option<RgbaImage>,
    /// Occlusion in red, roughness in green, metal in blue and height in alpha.
    surface: Option<RgbaImage>,
    normal: Option<RgbaImage>,
    emissive: Option<RgbaImage>,
}

impl Maps {
    /// In the order of [`GpuMaterial::textures`].
    fn all(&self) -> [(Option<&RgbaImage>, ColorSpace); 4] {
        [
            (self.color.as_ref(), ColorSpace::Srgb),
            (self.surface.as_ref(), ColorSpace::Linear),
            (self.normal.as_ref(), ColorSpace::Linear),
            (self.emissive.as_ref(), ColorSpace::Srgb),
        ]
    }

    fn bytes(&self) -> u64 {
        let images = self.all().into_iter().filter_map(|(image, _)| image);
        images.map(|i| gpu_bytes(i.dimensions())).sum()
    }
}

/// With the mipmaps.
fn gpu_bytes((width, height): (u32, u32)) -> u64 {
    u64::from(width) * u64::from(height) * 4 * 4 / 3
}

/// A material ready to be sent to the GPU.
pub(super) struct ReadMaterial {
    file: MaterialFile,
    maps: Maps,
    /// Of the texture alone.
    texture: u64,
    pub draft: bool,
}

/// Reads a material file and what it refers to, and makes what is not in a file.
pub(super) fn read_material(path: &Path) -> Result<ReadMaterial, MaterialError> {
    let (file, _) = MaterialFile::open(path)?;
    make_material(file, path, false)
}

/// The images of `file`, a valid one, which is or will be at `path`. A `draft` is
/// smaller and faster to make.
pub(super) fn make_material(
    file: MaterialFile,
    path: &Path,
    draft: bool,
) -> Result<ReadMaterial, MaterialError> {
    let (texture, maps) = match &file.texture {
        Texture::None => (texture_number(&file.texture, None), Maps::default()),
        Texture::Images(images) => {
            let read = ReadImages::open(images, path)?;
            (
                texture_number(&file.texture, Some(&read)),
                read.into_maps(path)?,
            )
        }
        Texture::Recipe(recipe) => {
            let mut recipe = recipe.clone();
            if draft {
                recipe.pixels = recipe.pixels.min(DRAFT_PIXELS);
            }
            let painted = recipe.to_paint().paint();
            let painted = painted.map_err(|error| MaterialError::Value {
                path: path.to_owned(),
                problem: format!("texture.{error}"),
            })?;
            let maps = Maps {
                color: Some(painted.color),
                surface: Some(painted.surface),
                normal: Some(painted.normal),
                emissive: None,
            };
            (texture_number(&file.texture, None), maps)
        }
    };
    Ok(ReadMaterial {
        file,
        maps,
        texture,
        draft,
    })
}

impl ReadMaterial {
    /// A number for what the material looks like, the same on any system.
    pub fn fingerprint(&self) -> u64 {
        fingerprint(&self.file, self.texture)
    }
}

/// As the files have them.
struct ReadImages {
    color: Option<RgbaImage>,
    normal: Option<RgbaImage>,
    roughness: Option<RgbaImage>,
    metallic: Option<RgbaImage>,
    height: Option<RgbaImage>,
    occlusion: Option<RgbaImage>,
    emissive: Option<RgbaImage>,
}

impl ReadImages {
    fn open(images: &Images, material: &Path) -> Result<Self, MaterialError> {
        let folder = material.parent().unwrap_or(Path::new(""));
        let read = |path: &str| match path {
            "" => Ok(None),
            path => load_image(&folder.join(path)).map(Some),
        };
        // Before any of them takes its place in memory.
        let named = images.paths().into_iter().filter(|(_, it)| !it.is_empty());
        let sizes = named.filter_map(|(_, path)| image_size(&folder.join(path)));
        let bytes: u64 = sizes.map(|(w, h)| 4 * u64::from(w) * u64::from(h)).sum();
        if bytes > MATERIAL_BUDGET {
            return Err(MaterialError::Value {
                path: material.to_owned(),
                problem: format!(
                    "its images take {} MiB, more than the {} MiB for all the materials. Use \
                     smaller images",
                    bytes >> 20,
                    MATERIAL_BUDGET >> 20
                ),
            });
        }
        let mut normal = read(&images.normal)?;
        if images.flip_normal {
            for texel in normal.iter_mut().flat_map(|image| image.pixels_mut()) {
                // Around 128, which is flat.
                texel.0[1] = 255 - texel.0[1].saturating_sub(1);
            }
        }
        Ok(Self {
            color: read(&images.color)?,
            normal,
            roughness: read(&images.roughness)?,
            metallic: read(&images.metallic)?,
            height: read(&images.height)?,
            occlusion: read(&images.occlusion)?,
            emissive: read(&images.emissive)?,
        })
    }

    fn all(&self) -> [&Option<RgbaImage>; 7] {
        let Self {
            color,
            normal,
            roughness,
            metallic,
            height,
            occlusion,
            emissive,
        } = self;
        [
            color, normal, roughness, metallic, height, occlusion, emissive,
        ]
    }

    fn into_maps(self, material: &Path) -> Result<Maps, MaterialError> {
        let normal = self
            .normal
            .or_else(|| self.height.as_ref().map(|it| bumps(it, IMAGE_RELIEF)));
        let surface = join([
            ("occlusion", self.occlusion),
            ("roughness", self.roughness),
            ("metallic", self.metallic),
            ("height", self.height),
        ]);
        Ok(Maps {
            color: self.color,
            surface: surface.map_err(|problem| MaterialError::Value {
                path: material.to_owned(),
                problem,
            })?,
            normal,
            emissive: self.emissive,
        })
    }
}

/// Images of gray, each with its field, in the order of the channels that the GPU
/// reads them from. What is not there is white.
fn join(images: [(&str, Option<RgbaImage>); 4]) -> Result<Option<RgbaImage>, String> {
    let given = images.iter().enumerate();
    let mut given = given.filter_map(|(at, (field, image))| Some((at, field, image.as_ref()?)));
    let Some((channel, first, image)) = given.next() else {
        return Ok(None);
    };
    let (width, height) = image.dimensions();
    let mut joined = RgbaImage::new(width, height);
    joined.fill(255);
    for (channel, field, image) in std::iter::once((channel, first, image)).chain(given) {
        if image.dimensions() != (width, height) {
            return Err(format!(
                "texture.{first} is {width}x{height} pixels and texture.{field} is {}x{}. Give \
                 both the same size",
                image.width(),
                image.height()
            ));
        }
        for (to, from) in joined.pixels_mut().zip(image.pixels()) {
            to.0[channel] = from.0[0];
        }
    }
    Ok(Some(joined))
}

/// See [`ReadMaterial::fingerprint`]. `number` is the one of its texture.
fn fingerprint(file: &MaterialFile, number: u64) -> u64 {
    // In full: a new field does not compile until someone decides how it counts.
    let MaterialFile {
        color,
        roughness,
        metallic,
        emissive,
        size,
        bumps,
        cutoff,
        double_sided,
        texture: _,
    } = file;
    let mut print = Fingerprint::default();
    print.floats(color.iter().copied());
    print.floats(emissive.iter().copied());
    print.floats([*roughness, *metallic, *size, *bumps, *cutoff]);
    print.word((*double_sided).into());
    print.word(number);
    print.number()
}

fn texture_number(texture: &Texture, images: Option<&ReadImages>) -> u64 {
    let mut print = Fingerprint::default();
    match texture {
        Texture::None => print.word(0),
        Texture::Images(_) => {
            print.word(1);
            for image in images.iter().flat_map(|images| images.all()) {
                match image {
                    Some(image) => print.image(image),
                    None => print.word(0),
                }
            }
        }
        Texture::Recipe(super::Recipe {
            kind,
            seed,
            pixels,
            scale,
            stretch,
            relief,
            dark,
            light,
            roughness,
            accent,
            accent_amount,
        }) => {
            print.word(2);
            print.word(RECIPE_VERSION.into());
            print.word(*kind as u64);
            print.floats([*seed, *pixels, *scale, *stretch, *relief, *roughness]);
            print.floats([*dark, *light, *accent].into_iter().flatten());
            print.floats([*accent_amount]);
        }
    }
    print.number()
}

/// The number of the material in `path`, without making its textures.
pub(super) fn read_fingerprint(path: &Path) -> Result<u64, MaterialError> {
    let (file, _) = MaterialFile::open(path)?;
    let images = match &file.texture {
        Texture::Images(images) => Some(ReadImages::open(images, path)?),
        _ => None,
    };
    Ok(fingerprint(
        &file,
        texture_number(&file.texture, images.as_ref()),
    ))
}

/// One on the GPU, and what it was made from.
#[derive(Debug, Clone)]
struct GpuMaterial {
    handle: MaterialHandle,
    /// Color, roughness with metal, normal and emission.
    textures: [Option<TextureHandle>; 4],
    bytes: u64,
    file: MaterialFile,
    /// The number of its texture.
    texture: u64,
    /// Its textures are smaller than what the file asks for.
    draft: bool,
}

/// Materials on the GPU by the path in a [`Surface`].
#[derive(Debug, Clone, Default)]
pub struct Materials {
    ready: HashMap<String, GpuMaterial>,
    /// Of the cube, the sphere and the plane.
    shapes: Option<[MeshHandle; 3]>,
}

impl Materials {
    pub(super) fn get(&self, path: &str) -> Option<MaterialHandle> {
        self.ready.get(path).map(|material| material.handle)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.ready.is_empty()
    }

    pub(super) fn paths(&self) -> impl Iterator<Item = &str> {
        self.ready.keys().map(String::as_str)
    }

    /// What draws `shape` with one of these.
    pub(super) fn shape(&self, shape: Shape) -> Option<MeshHandle> {
        let [cube, sphere, plane] = self.shapes?;
        Some(match shape {
            Shape::Cube => cube,
            Shape::Sphere => sphere,
            Shape::Plane => plane,
        })
    }

    /// The material that `surface` gives to a shape.
    pub(super) fn of_shape(&self, surface: Option<&Surface>) -> Option<MaterialHandle> {
        self.get(&surface?.path)
    }

    /// The one that it gives to a part of a model.
    pub(super) fn of_part(&self, surface: Option<&Surface>, part: &str) -> Option<MaterialHandle> {
        self.get(surface?.of_part(part)?)
    }

    /// Sends a material to the GPU, in place of the one that `path` had. The error
    /// tells what is wrong, and then the one from before stays.
    pub(super) fn send(
        &mut self,
        path: &str,
        read: &ReadMaterial,
        budget: u64,
        gpu: &Gpu,
        renderer: &mut Renderer,
    ) -> Result<(), SendError> {
        let others = self.ready.iter().filter(|(other, _)| *other != path);
        let others: u64 = others.map(|(_, material)| material.bytes).sum();
        let bytes = read.maps.bytes();
        if let Some(problem) = budget_problem(others + bytes, budget) {
            return Err(SendError::Budget(problem));
        }
        let mut textures = [None; 4];
        let mut sent = Ok(());
        for (texture, (image, color_space)) in textures.iter_mut().zip(read.maps.all()) {
            let Some(image) = image else { continue };
            let data = TextureData {
                image,
                color_space,
                sampling: Sampling::default(),
            };
            match renderer.add_texture(gpu, data) {
                Ok(handle) => *texture = Some(handle),
                Err(error) => {
                    sent = Err(error);
                    break;
                }
            }
        }
        let old = self.ready.get(path);
        let handle = sent.and_then(|()| {
            let data = data(&read.file, textures);
            match old {
                Some(old) => renderer
                    .replace_material(gpu, old.handle, data)
                    .map(|()| old.handle),
                None => renderer.add_material(gpu, data),
            }
        });
        let handle = match handle {
            Ok(handle) => handle,
            Err(error) => {
                free(textures, renderer);
                return Err(error.into());
            }
        };
        if let Some(old) = old {
            free(old.textures, renderer);
        }
        let material = GpuMaterial {
            handle,
            textures,
            bytes,
            file: read.file.clone(),
            texture: read.texture,
            draft: read.draft,
        };
        self.ready.insert(path.to_owned(), material);
        self.shapes.get_or_insert_with(|| {
            use render::Shape;
            [Shape::Cube, Shape::Sphere, Shape::Plane].map(|shape| renderer.shape_mesh(shape))
        });
        Ok(())
    }

    /// Changes the values of the material of `path`, if its textures are those
    /// that `file` asks for, and returns its fingerprint.
    pub(super) fn retouch(
        &mut self,
        path: &str,
        file: &MaterialFile,
        draft: bool,
        gpu: &Gpu,
        renderer: &mut Renderer,
    ) -> Result<Option<u64>, RenderError> {
        let Some(material) = self.ready.get_mut(path) else {
            return Ok(None);
        };
        // A draft is good enough for another, but not to stay.
        if material.file.texture != file.texture || (material.draft && !draft) {
            return Ok(None);
        }
        if material.file != *file {
            let data = data(file, material.textures);
            renderer.replace_material(gpu, material.handle, data)?;
            material.file = file.clone();
        }
        Ok(Some(fingerprint(file, material.texture)))
    }

    /// Frees the material of `path`.
    pub(super) fn remove(&mut self, path: &str, renderer: &mut Renderer) {
        if let Some(material) = self.ready.remove(path) {
            renderer.remove_material(material.handle);
            free(material.textures, renderer);
        }
    }
}

fn free(textures: [Option<TextureHandle>; 4], renderer: &mut Renderer) {
    for texture in textures.into_iter().flatten() {
        renderer.remove_texture(texture);
    }
}

/// Why a material is not on the GPU.
#[derive(Debug, thiserror::Error)]
pub(super) enum SendError {
    #[error("{0}")]
    Budget(String),
    #[error(transparent)]
    Render(#[from] RenderError),
}

/// Why materials that take `total` bytes on the GPU do not fit in `budget`.
fn budget_problem(total: u64, budget: u64) -> Option<String> {
    let mib = |bytes: u64| bytes.div_ceil(1 << 20);
    (total > budget).then(|| {
        format!(
            "with it, the images of the materials take {} MiB on the GPU, more than {}. Use \
             smaller images, or fewer pixels in the recipes",
            mib(total),
            mib(budget)
        )
    })
}

/// What the renderer makes of a file whose textures are `textures`.
fn data(file: &MaterialFile, textures: [Option<TextureHandle>; 4]) -> MaterialData {
    let [color, surface, normal, emissive] = textures;
    let (roughness, metallic, occlusion) = match &file.texture {
        Texture::None => (false, false, false),
        Texture::Images(images) => (
            !images.roughness.is_empty(),
            !images.metallic.is_empty(),
            !images.occlusion.is_empty(),
        ),
        Texture::Recipe(_) => (true, true, false),
    };
    let or_whole = |has: bool, value: f32| if has { 1.0 } else { value };
    let glow = Vec3::from_array(file.emissive);
    MaterialData {
        base_color: Vec3::from_array(file.color).extend(1.0),
        base_color_texture: color,
        metallic: or_whole(metallic, file.metallic),
        roughness: or_whole(roughness, file.roughness),
        metallic_roughness_texture: surface,
        occlusion: if occlusion { 1.0 } else { 0.0 },
        normal_texture: normal,
        normal_scale: file.bumps,
        emissive: if emissive.is_some() && glow == Vec3::ZERO {
            Vec3::ONE
        } else {
            glow
        },
        emissive_texture: emissive,
        alpha_cutoff: (file.cutoff > 0.0).then_some(file.cutoff),
        double_sided: file.double_sided,
        size: (file.size > 0.0).then_some(file.size),
    }
}

/// The material files that the entities of `world` use.
pub(crate) fn wanted_materials(world: &mut World) -> BTreeSet<String> {
    let mut query = world.query::<&Surface>();
    let surfaces = query.iter(world);
    surfaces
        .flat_map(Surface::paths)
        .map(str::to_owned)
        .collect()
}

/// Reads or makes each material of `world` once and sends it to the GPU before
/// the next one, so that only one is in memory. Paths are relative to `folder`.
/// What does not load is told in the log, and its objects are drawn without it;
/// only a lost GPU is an error. The fingerprints are of those that loaded.
pub(crate) fn load_materials(
    world: &mut World,
    folder: &Path,
    budget: u64,
    gpu: &Gpu,
    renderer: &mut Renderer,
) -> Result<(Materials, Fingerprints), EngineError> {
    let (mut materials, mut fingerprints) = (Materials::default(), Fingerprints::new());
    for path in wanted_materials(world) {
        let file = folder.join(&path);
        let read = match read_material(&file) {
            Ok(read) => read,
            Err(error) => {
                tracing::warn!("a material is not used: {error}");
                continue;
            }
        };
        match materials.send(&path, &read, budget, gpu, renderer) {
            Ok(()) => {
                fingerprints.insert(path, read.fingerprint());
            }
            Err(SendError::Render(error @ RenderError::DeviceLost(_))) => return Err(error.into()),
            Err(error) => tracing::warn!("{} is not used: {error}", file.display()),
        }
    }
    Ok((materials, fingerprints))
}

/// The parts that a `Surface` names and the model of the same entity does not
/// have, once for each pair in `told`.
pub(super) fn warn_about_missing_parts(
    world: &mut World,
    models: &HashMap<String, GpuModel>,
    told: &mut HashSet<(String, String)>,
) {
    let mut query = world.query::<(&Model, &Surface)>();
    for (Model { path }, surface) in query.iter(world) {
        let Some(model) = models.get(path).filter(|model| !model.parts.is_empty()) else {
            continue;
        };
        for part in surface.parts.keys() {
            if model.materials.contains(part) || told.contains(&(path.clone(), part.clone())) {
                continue;
            }
            if let Some(problem) = missing_part(part, path, &model.materials) {
                tracing::warn!("{problem}");
            }
            told.insert((path.clone(), part.clone()));
        }
    }
}

/// `None` if the model in `path`, whose materials are `known`, has the part.
pub(super) fn missing_part(part: &str, path: &str, known: &[String]) -> Option<Problem> {
    let is_known = known.iter().any(|name| name == part);
    (!is_known).then(|| Problem::MissingPart {
        part: part.to_owned(),
        path: path.to_owned(),
        known: known.to_vec(),
    })
}

/// The images that the material in `path` refers to, as its loader joins them.
/// Opens none of them.
pub fn material_images(path: &Path) -> Result<Vec<PathBuf>, MaterialError> {
    let (file, _) = MaterialFile::open(path)?;
    let Texture::Images(images) = file.texture else {
        return Ok(Vec::new());
    };
    let folder = path.parent().unwrap_or(Path::new(""));
    let paths = images.paths().into_iter();
    Ok(paths
        .filter(|(_, path)| !path.is_empty())
        .map(|(_, path)| folder.join(path))
        .collect())
}

/// What a material takes on the GPU, if nothing is wrong with it.
fn examine(path: &Path) -> Result<u64, String> {
    if let (true, Some(problem)) = (path.exists(), wrong_case(path)) {
        return Err(problem);
    }
    let said = |error: MaterialError| error.to_string();
    let (file, _) = MaterialFile::open(path).map_err(said)?;
    match &file.texture {
        Texture::None => Ok(0),
        // Color, normal and the rest.
        Texture::Recipe(recipe) => Ok(3 * gpu_bytes((recipe.pixels as u32, recipe.pixels as u32))),
        Texture::Images(images) => {
            let read = ReadImages::open(images, path).map_err(said)?;
            for image in material_images(path).map_err(said)? {
                wrong_case(&image).map_or(Ok(()), Err)?;
            }
            read.into_maps(path).map(|maps| maps.bytes()).map_err(said)
        }
    }
}

/// Why the material in `path` cannot be used, if it cannot. Needs no GPU.
pub fn check_material(path: &Path) -> Result<(), String> {
    examine(path).map(|_| ())
}

/// Every material file of the scene that is missing or broken, or that does not
/// fit on the GPU with the others. Needs no GPU.
pub fn check_materials(document: &Document) -> Vec<SceneError> {
    let folder = document.path().and_then(Path::parent);
    let folder = folder.unwrap_or(Path::new(""));
    let mut examined: BTreeMap<&str, Result<(), String>> = BTreeMap::new();
    let mut errors = Vec::new();
    let mut used = 0;
    for entity in document.entities() {
        for data in &entity.components {
            let ComponentData::Surface(surface) = data else {
                continue;
            };
            let paths: BTreeSet<&str> = surface.paths().collect();
            for path in paths {
                let result = examined.entry(path).or_insert_with(|| {
                    let file = folder.join(path);
                    let bytes = examine(&file)?;
                    if let Some(problem) = budget_problem(used + bytes, MATERIAL_BUDGET) {
                        return Err(format!("{}: {problem}", file.display()));
                    }
                    used += bytes;
                    Ok(())
                });
                if let Err(message) = result {
                    errors.push(SceneError {
                        file: document.path().map(Path::to_owned),
                        entity: Some(entity.id.clone()),
                        ..Problem::BadMaterial(message.clone()).into()
                    });
                }
            }
        }
    }
    errors
}

#[cfg(test)]
pub(super) mod tests {
    use quilha_render::OffscreenTarget;

    use super::*;
    use crate::animation::tests::{Folder, gpu};
    use crate::scene::{
        Document, LightFile, LightStatus, Recipe, RecipeKind, check_light, check_models, light_key,
        light_path, spawn,
    };
    use crate::{App, scene::SceneApp};

    /// An image of 2 by `height` of this gray.
    pub(crate) fn gray(folder: &Folder, name: &str, height: u32, value: u8) {
        let mut image = RgbaImage::new(2, height);
        image.fill(value);
        image.save(folder.0.join(name)).unwrap();
    }

    pub(crate) fn write(folder: &Folder, name: &str, material: &MaterialFile) {
        let path = folder.0.join(name);
        let _ = std::fs::remove_file(&path);
        material.save(&path, None).unwrap();
    }

    /// The boat of the demo, whose parts have materials of their own.
    pub(crate) fn boat(folder: &Folder) -> Vec<String> {
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/model/assets/boat.glb");
        std::fs::copy(&demo, folder.0.join("boat.glb")).unwrap();
        let names = quilha_assets::load_gltf(&demo).unwrap().material_names();
        assert!(names.len() > 1, "{names:?}");
        names
    }

    fn painted() -> MaterialFile {
        MaterialFile {
            texture: Texture::Images(Images {
                color: "color.png".to_owned(),
                roughness: "rough.png".to_owned(),
                ..Images::default()
            }),
            metallic: 0.25,
            ..MaterialFile::default()
        }
    }

    #[test]
    fn images_go_to_the_channels_that_are_read() {
        let folder = Folder::new("material-images");
        gray(&folder, "color.png", 2, 200);
        gray(&folder, "rough.png", 2, 90);
        gray(&folder, "metal.png", 2, 30);
        gray(&folder, "tall.png", 4, 30);
        let path = folder.0.join("a.material.ron");
        let read = make_material(painted(), &path, false).unwrap();
        let surface = read.maps.surface.as_ref().unwrap();
        assert_eq!(surface.get_pixel(0, 0).0, [255, 90, 255, 255]);
        let made = data(&read.file, [None; 4]);
        // Where there is an image, it says everything.
        assert_eq!((made.roughness, made.metallic), (1.0, 0.25));

        let with_metal = |name: &str| {
            let mut file = painted();
            if let Texture::Images(images) = &mut file.texture {
                images.metallic = name.to_owned();
            }
            make_material(file, &path, false).map_err(|error| error.to_string())
        };
        let both = with_metal("metal.png").unwrap().maps.surface.unwrap();
        assert_eq!(both.get_pixel(1, 1).0, [255, 90, 30, 255]);
        let error = with_metal("tall.png").err().unwrap();
        assert!(error.contains("2x2") && error.contains("2x4"), "{error}");
        assert!(
            error.contains("texture.roughness") && error.contains("texture.metallic"),
            "{error}"
        );
        let error = with_metal("none.png").err().unwrap();
        assert!(error.contains("none.png"), "{error}");
    }

    #[test]
    fn a_whole_set_of_images_is_taken() {
        let folder = Folder::new("material-set");
        for (name, value) in [("rough", 90), ("metal", 30), ("height", 70), ("ao", 10)] {
            gray(&folder, &format!("{name}.png"), 2, value);
        }
        let mut normal = RgbaImage::new(2, 2);
        for (x, green) in [(0, 0), (1, 200)] {
            normal.get_pixel_mut(x, 0).0 = [128, green, 255, 255];
            normal.get_pixel_mut(x, 1).0 = [128, 128, 255, 255];
        }
        normal.save(folder.0.join("normal.png")).unwrap();
        let path = folder.0.join("a.material.ron");
        let make = |change: &dyn Fn(&mut Images)| {
            let mut images = Images {
                normal: "normal.png".to_owned(),
                roughness: "rough.png".to_owned(),
                metallic: "metal.png".to_owned(),
                height: "height.png".to_owned(),
                occlusion: "ao.png".to_owned(),
                ..Images::default()
            };
            change(&mut images);
            let texture = Texture::Images(images);
            let file = MaterialFile {
                texture,
                ..MaterialFile::default()
            };
            make_material(file, &path, false).unwrap()
        };
        let green = |read: &ReadMaterial| {
            let normal = read.maps.normal.as_ref().unwrap();
            [(0, 0), (1, 0), (0, 1)].map(|(x, y)| normal.get_pixel(x, y).0[1])
        };
        let up = make(&|_| ());
        let surface = up.maps.surface.as_ref().unwrap();
        assert_eq!(surface.get_pixel(1, 0).0, [10, 90, 30, 70]);
        assert_eq!(data(&up.file, [None; 4]).occlusion, 1.0);
        assert_eq!(green(&up), [0, 200, 128]);

        let down = make(&|images| images.flip_normal = true);
        assert_eq!(green(&down), [255, 56, 128]);
        assert_ne!(up.fingerprint(), down.fingerprint());

        // Flat, as its height is.
        let made = make(&|images| images.normal.clear());
        assert_eq!(green(&made), [128; 3]);
        let without = make(&|images| images.occlusion.clear());
        assert_eq!(data(&without.file, [None; 4]).occlusion, 0.0);
    }

    #[test]
    fn values_of_a_file_reach_the_renderer() {
        let leaf = data(&MaterialFile::from_recipe(RecipeKind::Leaf), [None; 4]);
        assert_eq!((leaf.size, leaf.alpha_cutoff), (None, Some(0.5)));
        assert!(leaf.double_sided && leaf.roughness == 1.0 && leaf.metallic == 1.0);
        let plain = MaterialFile {
            size: 2.0,
            roughness: 0.3,
            emissive: [1.0, 2.0, 3.0],
            ..MaterialFile::default()
        };
        let plain = data(&plain, [None; 4]);
        assert_eq!((plain.size, plain.alpha_cutoff), (Some(2.0), None));
        assert_eq!((plain.roughness, plain.metallic), (0.3, 0.0));
        assert_eq!(plain.emissive, Vec3::new(1.0, 2.0, 3.0));
    }

    #[test]
    fn a_draft_is_smaller_and_counts_as_the_whole() {
        let bark = MaterialFile::from_recipe(RecipeKind::Bark);
        let [draft, whole] =
            [true, false].map(|draft| make_material(bark.clone(), Path::new(""), draft).unwrap());
        assert_eq!(draft.maps.color.as_ref().unwrap().width(), 256);
        assert!(whole.maps.color.as_ref().unwrap().width() > 256);
        assert_eq!(draft.fingerprint(), whole.fingerprint());
    }

    #[test]
    fn the_light_follows_the_material_and_not_its_name() {
        let folder = Folder::new("material-light");
        gray(&folder, "color.png", 2, 200);
        gray(&folder, "rough.png", 2, 90);
        write(&folder, "a.material.ron", &painted());
        write(&folder, "b.material.ron", &painted());
        let scene = |surface: &str| {
            folder.scene(&format!(
                "(id: \"box\", components: [Shape(Cube){surface}]),
                 (id: \"volume\", components: [LightVolume()]),"
            ))
        };
        let with = |name: &str| scene(&format!(", Surface(path: \"{name}.material.ron\")"));
        let document = with("a");
        let key = super::super::light_file::scene_key(&document, Fingerprints::new()).unwrap();
        let file = LightFile {
            key,
            light: Default::default(),
        };
        let light = light_path(document.path().unwrap());
        std::fs::write(light, file.to_bytes()).unwrap();
        let status = |document: &Document| check_light(document).unwrap();
        assert_eq!(status(&document), LightStatus::Current);
        assert_eq!(status(&with("b")), LightStatus::Current);
        assert_eq!(status(&scene("")), LightStatus::Outdated);
        // An image of the material.
        gray(&folder, "rough.png", 2, 91);
        assert_eq!(status(&with("a")), LightStatus::Outdated);
        gray(&folder, "rough.png", 2, 90);
        assert_eq!(status(&with("a")), LightStatus::Current);
        let brighter = MaterialFile {
            color: [0.5; 3],
            ..painted()
        };
        write(&folder, "a.material.ron", &brighter);
        assert_eq!(status(&with("a")), LightStatus::Outdated);
        std::fs::remove_file(folder.0.join("a.material.ron")).unwrap();
        let error = check_light(&with("a")).unwrap_err().to_string();
        assert!(error.contains("a.material.ron"), "{error}");
        // Without a `Surface`, the number is the one of before there was any.
        assert_ne!(light_key(&scene(""), &Fingerprints::new()), key);
    }

    #[test]
    fn what_is_wrong_with_a_material_is_told_without_a_gpu() {
        let folder = Folder::new("material-check");
        let names = boat(&folder);
        write(
            &folder,
            "good.material.ron",
            &MaterialFile::from_recipe(RecipeKind::Wood),
        );
        write(&folder, "hollow.material.ron", &painted());
        std::fs::write(
            folder.0.join("broken.material.ron"),
            "(version: 1, colr: 1)",
        )
        .unwrap();
        let check = |components: &str| {
            let document = folder.scene(&format!("(id: \"a\", components: [{components}]),"));
            let mut errors = check_materials(&document);
            errors.extend(check_models(&document).err().into_iter().flat_map(|e| e.0));
            let errors = errors.iter().map(ToString::to_string);
            errors.collect::<Vec<_>>().join("\n")
        };
        let good = "good.material.ron";
        assert_eq!(
            check(&format!("Shape(Cube), Surface(path: \"{good}\")")),
            ""
        );
        for (name, expected) in [
            ("none", "none.material.ron"),
            ("broken", "Did you mean \"color\"?"),
            ("hollow", "color.png"),
        ] {
            let error = check(&format!(
                "Shape(Cube), Surface(path: \"{name}.material.ron\")"
            ));
            assert!(error.contains(expected), "{name}: {error}");
        }
        let part = |name: &str| {
            check(&format!(
                "Model(path: \"boat.glb\"), Surface(parts: {{{name:?}: \"{good}\"}})"
            ))
        };
        assert_eq!(part(&names[1]), "");
        let error = part("Sail of gold");
        assert!(
            error.contains("Sail of gold") && error.contains(&names[0]),
            "{error}"
        );
    }

    #[test]
    fn each_part_takes_its_own_material() {
        let Some(gpu) = gpu() else { return };
        let folder = Folder::new("material-parts");
        let names = boat(&folder);
        for name in ["a", "b"] {
            write(
                &folder,
                &format!("{name}.material.ron"),
                &MaterialFile::default(),
            );
        }
        let document = folder.scene(&format!(
            "(id: \"boat\", components: [Model(path: \"boat.glb\"),
                Surface(path: \"a.material.ron\", parts: {{{:?}: \"b.material.ron\", {:?}: \"\"}})]),
             (id: \"ball\", components: [Shape(Sphere), Surface(path: \"b.material.ron\")]),
             (id: \"lost\", components: [Shape(Plane), Surface(path: \"none.material.ron\")]),",
            names[0], names[1]
        ));
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        let mut app = SceneApp::from_document("Test", &document);
        app.load(&gpu, &mut renderer).unwrap();
        let render::View::Scene(scene) = app.view() else {
            panic!("a scene app shows a scene")
        };
        // What has no material is still seen.
        assert_eq!(scene.objects.len(), 1);
        let ball = scene.meshes.last().unwrap();
        let mut used: Vec<MaterialHandle> = Vec::new();
        for mesh in &scene.meshes {
            if !used.contains(&mesh.material) {
                used.push(mesh.material);
            }
        }
        assert_eq!(used.len(), 3.min(names.len()));
        let model = quilha_assets::load_gltf(&folder.0.join("boat.glb")).unwrap();
        for (mesh, instance) in scene.meshes.iter().zip(&model.instances) {
            let is_first = names[instance.material] == names[0];
            assert_eq!(mesh.material == ball.material, is_first);
        }
    }

    #[test]
    fn materials_that_do_not_fit_are_left_out() {
        let Some(gpu) = gpu() else { return };
        let folder = Folder::new("material-budget");
        let small = MaterialFile {
            texture: Texture::Recipe(Recipe {
                pixels: 128.0,
                ..Recipe::new(RecipeKind::Metal)
            }),
            ..MaterialFile::default()
        };
        write(&folder, "a.material.ron", &small);
        write(&folder, "b.material.ron", &small);
        let document = folder.scene(
            "(id: \"a\", components: [Shape(Cube), Surface(path: \"a.material.ron\")]),
             (id: \"b\", components: [Shape(Cube), Surface(path: \"b.material.ron\")]),",
        );
        let mut world = World::new();
        spawn(&mut world, document.entities());
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        let mut load = |budget| {
            let loaded = load_materials(&mut world, &folder.0, budget, &gpu, &mut renderer);
            loaded.unwrap().0.paths().count()
        };
        let one = 3 * gpu_bytes((128, 128));
        assert_eq!([load(2 * one), load(2 * one - 1), load(1)], [2, 1, 0]);
    }
}
