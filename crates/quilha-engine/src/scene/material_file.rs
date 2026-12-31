//! Materials kept in files of their own, `*.material.ron`, for any object of any
//! scene to use. Needs no GPU.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use bevy_reflect::{PartialReflect, Reflect, ReflectRef, TypeInfo, Typed};
use quilha_assets::{AssetError, recipe};
use ron::ser::PrettyConfig;
use ron::value::RawValue;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::component::{Rgb, Whole};
use super::format::{Source, write_atomic};
use super::schema::{field_limits, fields_of, is_whole, read_field, write_field};
use super::{FieldSchema, FieldValue, SceneErrors, ron_options};

/// The material file format this Quilha reads and writes.
pub const MATERIAL_VERSION: u32 = 1;
/// How the name of a material file ends.
pub const MATERIAL_EXTENSION: &str = ".material.ron";
/// Far above any material, which is a page of text.
const MAX_BYTES: u64 = 64 << 10;
/// Characters of the path of an image.
const MAX_PATH: usize = 1024;

/// How a surface looks.
///
/// The color multiplies the one of the texture. Where the texture has roughness or
/// metal, it takes the place of the number here.
#[derive(Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(try_from = "Written", into = "Written")]
pub struct MaterialFile {
    /// Linear RGB. White leaves the texture as it is.
    #[reflect(@0.0..=1.0_f32, @Rgb)]
    pub color: [f32; 3],
    /// 0 is a mirror-like highlight, 1 is fully matte.
    #[reflect(@0.0..=1.0_f32)]
    pub roughness: f32,
    /// 0 is plastic, wood or stone; 1 is bare metal.
    #[reflect(@0.0..=1.0_f32)]
    pub metallic: f32,
    /// Light the surface gives off by itself, in linear RGB.
    #[reflect(@0.0..=1000.0_f32, @Rgb)]
    pub emissive: [f32; 3],
    /// Meters that the texture covers before it repeats, from 0.01. 0 lays it as
    /// the mesh says, as leaves and models painted for their own images need.
    #[reflect(@0.0..=1000.0_f32)]
    pub size: f32,
    /// How deep the bumps look: 0 is flat and 1 is as the texture has them.
    #[reflect(@0.0..=4.0_f32)]
    pub bumps: f32,
    /// Parts of the texture less opaque than this are holes. 0 has no holes.
    #[reflect(@0.0..=1.0_f32)]
    pub cutoff: f32,
    /// Also shows the back, as in leaves and cloth.
    pub double_sided: bool,
    pub texture: Texture,
}

/// Where the detail of a material comes from.
#[derive(Reflect, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub enum Texture {
    /// The same all over.
    #[default]
    None,
    /// Images from files.
    Images(Images),
    /// Made by Quilha from a few numbers.
    Recipe(Recipe),
}

/// PNG files, relative to the folder of the material and written with `/`. An
/// empty one is not used.
#[derive(Reflect, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Images {
    /// Color, with the holes in its transparency.
    pub color: String,
    /// Bumps, as a normal map with green pointing up (OpenGL).
    pub normal: String,
    /// The normal map has green pointing down (DirectX).
    pub flip_normal: bool,
    /// White is matte.
    pub roughness: String,
    /// White is metal.
    pub metallic: String,
    /// White is high. Without a normal map, the bumps are made from it.
    pub height: String,
    /// Black is a crevice, which less of the light from around reaches.
    pub occlusion: String,
    /// What gives off light. It multiplies `emissive`, unless that is 0.
    pub emissive: String,
}

/// What a [`Recipe`] imitates.
#[derive(Reflect, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecipeKind {
    /// Bark of a tree. The accent is lichen.
    Bark,
    /// A single leaf. The accent is the color of autumn.
    Leaf,
    /// Earth. The accent is pebbles.
    Soil,
    /// Cracked rock. The accent is moss.
    Stone,
    /// A board. The accent is knots.
    Wood,
    /// Brushed metal. The accent is rust.
    Metal,
}

/// The numbers that a texture is made from. In a file, whatever is left out but
/// the kind is as in [`Recipe::new`].
#[derive(Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(from = "RawRecipe")]
pub struct Recipe {
    pub kind: RecipeKind,
    /// Another one gives another texture of the same kind.
    #[reflect(@0.0..=1000000.0_f32, @Whole)]
    pub seed: f32,
    /// Of each side: 128, 256, 512, 1024 or 2048.
    #[reflect(@128.0..=2048.0_f32, @Whole)]
    pub pixels: f32,
    /// How many plates, blocks, rings or veins there are from side to side.
    #[reflect(@1.0..=32.0_f32, @Whole)]
    pub scale: f32,
    /// How much longer than wide the pattern is.
    #[reflect(@1.0..=16.0_f32)]
    pub stretch: f32,
    /// From the lowest to the highest point, in parts of the side of the texture.
    #[reflect(@0.0..=0.2_f32)]
    pub relief: f32,
    /// Color of what is deep, in linear RGB.
    #[reflect(@0.0..=1.0_f32, @Rgb)]
    pub dark: [f32; 3],
    /// Color of what is high, in linear RGB.
    #[reflect(@0.0..=1.0_f32, @Rgb)]
    pub light: [f32; 3],
    /// 0 is a mirror-like highlight, 1 is fully matte.
    #[reflect(@0.0..=1.0_f32)]
    pub roughness: f32,
    /// Color of the accent, in linear RGB.
    #[reflect(@0.0..=1.0_f32, @Rgb)]
    pub accent: [f32; 3],
    /// Roughly how much of the accent there is.
    #[reflect(@0.0..=1.0_f32)]
    pub accent_amount: f32,
}

/// What a file may say of a [`Recipe`].
#[derive(Deserialize)]
#[serde(rename = "Recipe", deny_unknown_fields)]
struct RawRecipe {
    kind: RecipeKind,
    seed: Option<f32>,
    pixels: Option<f32>,
    scale: Option<f32>,
    stretch: Option<f32>,
    relief: Option<f32>,
    dark: Option<[f32; 3]>,
    light: Option<[f32; 3]>,
    roughness: Option<f32>,
    accent: Option<[f32; 3]>,
    accent_amount: Option<f32>,
}

impl From<RawRecipe> for Recipe {
    fn from(raw: RawRecipe) -> Self {
        let usual = Self::new(raw.kind);
        Self {
            kind: raw.kind,
            seed: raw.seed.unwrap_or(usual.seed),
            pixels: raw.pixels.unwrap_or(usual.pixels),
            scale: raw.scale.unwrap_or(usual.scale),
            stretch: raw.stretch.unwrap_or(usual.stretch),
            relief: raw.relief.unwrap_or(usual.relief),
            dark: raw.dark.unwrap_or(usual.dark),
            light: raw.light.unwrap_or(usual.light),
            roughness: raw.roughness.unwrap_or(usual.roughness),
            accent: raw.accent.unwrap_or(usual.accent),
            accent_amount: raw.accent_amount.unwrap_or(usual.accent_amount),
        }
    }
}

impl From<RecipeKind> for recipe::RecipeKind {
    fn from(kind: RecipeKind) -> Self {
        match kind {
            RecipeKind::Bark => Self::Bark,
            RecipeKind::Leaf => Self::Leaf,
            RecipeKind::Soil => Self::Soil,
            RecipeKind::Stone => Self::Stone,
            RecipeKind::Wood => Self::Wood,
            RecipeKind::Metal => Self::Metal,
        }
    }
}

impl Recipe {
    /// A good start for each kind.
    pub fn new(kind: RecipeKind) -> Self {
        let recipe::Recipe {
            kind: _,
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
        } = recipe::Recipe::new(kind.into());
        Self {
            kind,
            seed: seed as f32,
            pixels: pixels as f32,
            scale: scale as f32,
            stretch,
            relief,
            dark,
            light,
            roughness,
            accent,
            accent_amount,
        }
    }

    /// What makes the images. Valid if the recipe is.
    pub fn to_paint(&self) -> recipe::Recipe {
        recipe::Recipe {
            kind: self.kind.into(),
            seed: self.seed as u32,
            pixels: self.pixels as u32,
            scale: self.scale as u32,
            stretch: self.stretch,
            relief: self.relief,
            dark: self.dark,
            light: self.light,
            roughness: self.roughness,
            accent: self.accent,
            accent_amount: self.accent_amount,
        }
    }
}

impl Images {
    /// Each field with its path, also the empty ones.
    pub fn paths(&self) -> [(&'static str, &str); 7] {
        [
            ("color", &self.color),
            ("normal", &self.normal),
            ("roughness", &self.roughness),
            ("metallic", &self.metallic),
            ("height", &self.height),
            ("occlusion", &self.occlusion),
            ("emissive", &self.emissive),
        ]
    }
}

/// A material file as it is written: the version and then the fields.
#[derive(Serialize, Deserialize)]
#[serde(rename = "Material", default, deny_unknown_fields)]
struct Written {
    version: u32,
    color: [f32; 3],
    roughness: f32,
    metallic: f32,
    emissive: [f32; 3],
    size: f32,
    bumps: f32,
    cutoff: f32,
    double_sided: bool,
    texture: Texture,
}

impl Default for Written {
    fn default() -> Self {
        MaterialFile::default().into()
    }
}

impl From<MaterialFile> for Written {
    fn from(material: MaterialFile) -> Self {
        let MaterialFile {
            color,
            roughness,
            metallic,
            emissive,
            size,
            bumps,
            cutoff,
            double_sided,
            texture,
        } = material;
        Self {
            version: MATERIAL_VERSION,
            color,
            roughness,
            metallic,
            emissive,
            size,
            bumps,
            cutoff,
            double_sided,
            texture,
        }
    }
}

impl TryFrom<Written> for MaterialFile {
    type Error = String;

    fn try_from(written: Written) -> Result<Self, String> {
        let Written {
            version,
            color,
            roughness,
            metallic,
            emissive,
            size,
            bumps,
            cutoff,
            double_sided,
            texture,
        } = written;
        if version != MATERIAL_VERSION {
            return Err(format!(
                "version {version} is not known. Use {MATERIAL_VERSION}"
            ));
        }
        Ok(Self {
            color,
            roughness,
            metallic,
            emissive,
            size,
            bumps,
            cutoff,
            double_sided,
            texture,
        })
    }
}

/// Read before the rest, which another version may have in another way.
#[derive(Deserialize)]
#[serde(rename = "Material")]
struct Header<'a> {
    #[serde(borrow)]
    version: &'a RawValue,
}

/// Why a material cannot be read, written or used.
#[derive(Debug, Error)]
pub enum MaterialError {
    #[error("cannot {action} the material {}: {cause}. Check that the file exists and is accessible", path.display())]
    File {
        action: &'static str,
        path: PathBuf,
        cause: io::Error,
    },
    #[error("{} is larger than any material. Check that it is the right file", .0.display())]
    TooLarge(PathBuf),
    /// Says where in the file.
    #[error(transparent)]
    Text(#[from] SceneErrors),
    #[error("{}{problem}", at_file(path))]
    Value { path: PathBuf, problem: String },
    #[error("{} changed since it was opened, and saving would lose that. Open it again, or save with another name", .0.display())]
    Changed(PathBuf),
    #[error("{} already exists. Use another name", .0.display())]
    Exists(PathBuf),
    /// One of its images.
    #[error(transparent)]
    Image(#[from] AssetError),
    #[error("cannot write the material as text: {0}")]
    Write(#[from] ron::Error),
}

fn at_file(path: &Path) -> String {
    if path.as_os_str().is_empty() {
        String::new()
    } else {
        format!("{}: ", path.display())
    }
}

impl Default for MaterialFile {
    fn default() -> Self {
        Self {
            color: [1.0; 3],
            roughness: 0.6,
            metallic: 0.0,
            emissive: [0.0; 3],
            size: 1.0,
            bumps: 1.0,
            cutoff: 0.0,
            double_sided: false,
            texture: Texture::None,
        }
    }
}

impl MaterialFile {
    /// A material ready to use, made from a recipe.
    pub fn from_recipe(kind: RecipeKind) -> Self {
        let leaf = kind == RecipeKind::Leaf;
        Self {
            // A leaf does not repeat.
            size: if leaf { 0.0 } else { 1.0 },
            cutoff: if leaf { 0.5 } else { 0.0 },
            double_sided: leaf,
            texture: Texture::Recipe(Recipe::new(kind)),
            ..Self::default()
        }
    }

    /// Reads a text and checks its values. `origin` is only for the errors.
    pub fn parse(text: &str, origin: &Path) -> Result<Self, MaterialError> {
        let source = Source::new(text, origin);
        let header: Header = source.decode(source.text, "material", None)?;
        let version = header.version.trim().get_ron();
        let found: u32 = source.decode(version, "material", None)?;
        if found != MATERIAL_VERSION {
            let problem = super::Problem::UnsupportedVersion {
                found,
                supported: MATERIAL_VERSION,
            };
            return Err(SceneErrors(vec![source.error(version, None, problem)]).into());
        }
        let material: Self = source.decode(source.text, "material", None)?;
        material.validate_at(origin)?;
        Ok(material)
    }

    /// The text of the file, with every field, always in the same order.
    pub fn to_text(&self) -> Result<String, MaterialError> {
        self.validate()?;
        // The default line break depends on the system.
        let config = PrettyConfig::default().new_line("\n");
        let mut text = ron_options().to_string_pretty(&Written::from(self.clone()), config)?;
        text.push('\n');
        Ok(text)
    }

    /// The material and the text of its file, which [`save`](Self::save) needs.
    pub fn open(path: &Path) -> Result<(Self, String), MaterialError> {
        let text = read(path)?;
        Ok((Self::parse(&text, path)?, text))
    }

    /// Replaces the file, if it still has the text `before`, and returns the new
    /// text. Without `before`, there must be no file.
    pub fn save(&self, path: &Path, before: Option<&str>) -> Result<String, MaterialError> {
        let text = self.to_text()?;
        let failed = |cause| MaterialError::File {
            action: "write",
            path: path.to_owned(),
            cause,
        };
        match before {
            Some(before) => {
                if read(path)? != before {
                    return Err(MaterialError::Changed(path.to_owned()));
                }
                write_atomic(path, text.as_bytes()).map_err(failed)?;
            }
            None => {
                // Reserves the name, so that a file made meanwhile is not lost.
                let reserved = fs::File::create_new(path);
                drop(reserved.map_err(|cause| match cause.kind() {
                    io::ErrorKind::AlreadyExists => MaterialError::Exists(path.to_owned()),
                    _ => failed(cause),
                })?);
                if let Err(cause) = write_atomic(path, text.as_bytes()) {
                    // Only what was reserved. The first error is the one to tell.
                    let _ = fs::remove_file(path);
                    return Err(failed(cause));
                }
            }
        }
        Ok(text)
    }

    /// Whether every value is one that the format allows.
    pub fn validate(&self) -> Result<(), MaterialError> {
        self.validate_at(Path::new(""))
    }

    fn validate_at(&self, path: &Path) -> Result<(), MaterialError> {
        match self.problem() {
            Some(problem) => Err(MaterialError::Value {
                path: path.to_owned(),
                problem,
            }),
            None => Ok(()),
        }
    }

    fn problem(&self) -> Option<String> {
        if let Some(problem) = number_problem(self, Self::type_info(), "") {
            return Some(problem);
        }
        if self.size > 0.0 && self.size < 0.01 {
            return Some(format!(
                "size is {}. Use at least 0.01, or 0 to lay the texture as the mesh says",
                self.size
            ));
        }
        match &self.texture {
            Texture::None => None,
            Texture::Images(images) => {
                let mut paths = images.paths().into_iter();
                paths.find_map(|(field, path)| image_problem(field, path))
            }
            Texture::Recipe(recipe) => number_problem(recipe, Recipe::type_info(), "texture.")
                // The rules that are not only limits, such as those of `pixels`.
                .or_else(|| {
                    let refused = recipe.to_paint().validate().err()?;
                    Some(format!("texture.{refused}"))
                }),
        }
    }
}

/// The fields of a kind of value, one by one: what panels and the schema are made of.
macro_rules! by_field {
    ($($kind:ident: $default:expr;)*) => { $(
        impl $kind {
            /// What it has besides other structs, with the limits and the defaults.
            pub fn fields() -> Vec<FieldSchema> {
                fields_of(&$default, Self::type_info())
            }

            /// `None` if there is no such field.
            pub fn field(&self, name: &str) -> Option<FieldValue> {
                read_field(self, name)
            }

            /// Whether there is such a field, of this type. The limits are for
            /// [`MaterialFile::validate`].
            pub fn set_field(&mut self, name: &str, value: FieldValue) -> bool {
                write_field(self, name, value)
            }
        }
    )* };
}

by_field! {
    MaterialFile: MaterialFile::default();
    Images: Images::default();
    Recipe: Recipe::new(RecipeKind::Bark);
}

impl RecipeKind {
    pub const ALL: [Self; 6] = [
        Self::Bark,
        Self::Leaf,
        Self::Soil,
        Self::Stone,
        Self::Wood,
        Self::Metal,
    ];

    /// As in the file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Bark => "Bark",
            Self::Leaf => "Leaf",
            Self::Soil => "Soil",
            Self::Stone => "Stone",
            Self::Wood => "Wood",
            Self::Metal => "Metal",
        }
    }
}

fn read(path: &Path) -> Result<String, MaterialError> {
    let failed = |cause| MaterialError::File {
        action: "read",
        path: path.to_owned(),
        cause,
    };
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(failed)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(MaterialError::TooLarge(path.to_owned()));
    }
    String::from_utf8(bytes)
        .map_err(|error| failed(io::Error::new(io::ErrorKind::InvalidData, error)))
}

/// The first number out of the limits that its field declares.
fn number_problem(
    value: &dyn PartialReflect,
    info: &'static TypeInfo,
    owner: &str,
) -> Option<String> {
    let (TypeInfo::Struct(info), ReflectRef::Struct(values)) = (info, value.reflect_ref()) else {
        return None;
    };
    info.iter().find_map(|field| {
        let value = values.field(field.name())?;
        let numbers = match value.try_downcast_ref::<f32>() {
            Some(number) => std::slice::from_ref(number),
            None => value.try_downcast_ref::<[f32; 3]>()?.as_slice(),
        };
        numbers.iter().find_map(|number| {
            let name = field.name();
            if !number.is_finite() {
                return Some(format!("{owner}{name} is {number}. Use a finite number"));
            }
            if is_whole(field) && number.fract() != 0.0 {
                return Some(format!("{owner}{name} is {number}. Use a whole number"));
            }
            let limits = field_limits(field).filter(|limits| !limits.contains(number))?;
            Some(format!(
                "{owner}{name} is {number}. Use a value from {} to {}",
                limits.start(),
                limits.end()
            ))
        })
    })
}

fn image_problem(field: &str, path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let length = path.chars().count();
    if length > MAX_PATH {
        return Some(format!(
            "texture.{field} has {length} characters. Use at most {MAX_PATH}"
        ));
    }
    let foreign = |c: char| c == '\\' || c == ':' || c.is_control();
    let is_png = path
        .rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("png"));
    if is_png && !path.starts_with('/') && !path.contains(foreign) {
        return None;
    }
    Some(format!(
        "texture.{field} is {path:?}. Use a .png file relative to the material file and written \
         with /, such as \"bark/color.png\""
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [RecipeKind; 6] = [
        RecipeKind::Bark,
        RecipeKind::Leaf,
        RecipeKind::Soil,
        RecipeKind::Stone,
        RecipeKind::Wood,
        RecipeKind::Metal,
    ];

    fn parse(text: &str) -> Result<MaterialFile, String> {
        MaterialFile::parse(text, Path::new("t.material.ron")).map_err(|error| error.to_string())
    }

    fn images() -> MaterialFile {
        MaterialFile {
            color: [0.1, 0.2, 0.3],
            size: 2.5,
            texture: Texture::Images(Images {
                color: "bark/color.png".to_owned(),
                normal: "../shared/bumps.PNG".to_owned(),
                ..Images::default()
            }),
            ..MaterialFile::default()
        }
    }

    #[test]
    fn materials_go_and_come_back() {
        let mut all = vec![MaterialFile::default(), images()];
        all.extend(KINDS.map(MaterialFile::from_recipe));
        for material in all {
            let text = material.to_text().unwrap();
            assert_eq!(parse(&text).unwrap(), material, "{text}");
            // What was read is written in the same way.
            assert_eq!(parse(&text).unwrap().to_text().unwrap(), text);
        }
    }

    #[test]
    fn what_a_file_leaves_out_is_the_usual() {
        assert_eq!(parse("(version: 1)").unwrap(), MaterialFile::default());
        // The usual of its own kind, not of another.
        for (name, kind) in [("Leaf", RecipeKind::Leaf), ("Metal", RecipeKind::Metal)] {
            let text = format!("(version: 1, texture: Recipe(kind: {name}, seed: 9))");
            let expected = Recipe {
                seed: 9.0,
                ..Recipe::new(kind)
            };
            assert_eq!(parse(&text).unwrap().texture, Texture::Recipe(expected));
        }
    }

    #[test]
    fn recipes_reach_the_painter_as_they_are() {
        for kind in KINDS {
            let usual = recipe::Recipe::new(kind.into());
            assert_eq!(Recipe::new(kind).to_paint(), usual);
        }
    }

    #[test]
    fn mistakes_are_told_with_their_place_and_cure() {
        for (text, expected) in [
            ("", "t.material.ron"),
            ("()", "version"),
            ("(version: 2)", "update Quilha"),
            (
                "(version: 1,\n  colour: (1, 1, 1))",
                "Did you mean \"color\"?",
            ),
            ("(version: 1,\n  colour: (1, 1, 1))", ":2:"),
            ("(version: 1, texture: Recipe(seed: 3))", "kind"),
            ("(version: 1, texture: Recipe(kind: Brick))", "Bark"),
            ("(version: 1, texture: Painting())", "Images"),
            (
                "(version: 1, roughness: 1.5)",
                "roughness is 1.5. Use a value from 0 to 1",
            ),
            ("(version: 1, color: (0, NaN, 0))", "color is NaN"),
            ("(version: 1, size: 0.001)", "at least 0.01"),
            (
                "(version: 1, texture: Recipe(kind: Bark, seed: 1.5))",
                "texture.seed is 1.5. Use a whole number",
            ),
            (
                "(version: 1, texture: Recipe(kind: Bark, pixels: 300))",
                "texture.pixels is 300. Use 128",
            ),
        ] {
            let error = parse(text).unwrap_err();
            assert!(error.contains(expected), "{text}: {error}");
        }
    }

    #[test]
    fn images_stay_portable() {
        for path in [
            "/etc/a.png",
            "C:/a.png",
            "a\\b.png",
            "a.jpg",
            "a",
            "\\\\server\\a.png",
        ] {
            let material = MaterialFile {
                texture: Texture::Images(Images {
                    normal: path.to_owned(),
                    ..Images::default()
                }),
                ..MaterialFile::default()
            };
            let error = material.to_text().unwrap_err().to_string();
            assert!(error.contains("texture.normal is"), "{path}: {error}");
        }
    }

    #[test]
    fn a_save_never_loses_what_others_wrote() {
        let folder = std::env::temp_dir().join(format!("quilha-material-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("bark.material.ron");
        let bark = MaterialFile::from_recipe(RecipeKind::Bark);
        let text = bark.save(&path, None).unwrap();
        let again = bark.save(&path, None);
        let opened = MaterialFile::open(&path).unwrap();
        let saved = images().save(&path, Some(&text)).unwrap();
        // With the text from before the last save.
        let late = bark.save(&path, Some(&text));
        let left = fs::read_to_string(&path).unwrap();
        let files = fs::read_dir(&folder).unwrap().count();
        fs::write(&path, vec![b' '; MAX_BYTES as usize + 1]).unwrap();
        let large = MaterialFile::open(&path);
        fs::remove_dir_all(&folder).unwrap();

        assert!(matches!(again, Err(MaterialError::Exists(_))));
        assert_eq!(opened, (bark, text));
        assert!(matches!(late, Err(MaterialError::Changed(_))));
        assert_eq!(left, saved);
        assert_eq!(files, 1);
        assert!(matches!(large, Err(MaterialError::TooLarge(_))));
        assert!(matches!(
            MaterialFile::open(&path),
            Err(MaterialError::File { .. })
        ));
    }

    #[test]
    fn every_field_is_told_and_can_be_set() {
        let mut material = MaterialFile::default();
        let names: Vec<_> = MaterialFile::fields().iter().map(|f| f.name).collect();
        // The texture has fields of its own.
        assert_eq!(names.len(), 8);
        assert!(Recipe::fields().iter().any(|f| f.name == "seed" && f.whole));
        assert_eq!(Images::fields().len(), 8);
        assert!(material.set_field("roughness", FieldValue::Number(0.25)));
        assert_eq!(material.field("roughness"), Some(FieldValue::Number(0.25)));
        assert!(!material.set_field("roughness", FieldValue::Bool(true)));
        assert!(!material.set_field("texture", FieldValue::Bool(true)));
        let (recipe, images) = (Recipe::fields(), Images::fields());
        for field in MaterialFile::fields().iter().chain(&recipe).chain(&images) {
            assert!(!field.description.is_empty(), "{}", field.name);
        }
    }
}
