//! The baked light of a scene on disk, and what tells whether it is current.
//! Needs no GPU.
//!
//! Little endian:
//!
//! ```text
//! 0   [u8; 8]  "QLHLIGHT"
//! 8   u32      version
//! 12  u32      1 if there is a volume
//! 16  u64      key of the inputs
//! 24  u64      FNV-1a of everything from byte 32 on
//! 32  volume:  counts [u32; 3], transform [f32; 16], irradiance, distances
//!     u32      number of reflection probes
//!     each:    position [f32; 3], transform [f32; 16], texels
//! ```

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use glam::{Mat4, Vec3};
use quilha_assets::{AssetError, load_gltf};
use quilha_render::{BakedLight, BakedProbe, BakedVolume};
use thiserror::Error;

use super::models::Fingerprints;
use super::surfaces::read_fingerprint;
use super::{
    Body, Body2d, Camera, ComponentData, ComponentKind, Document, EntityRecord, Fog, LightVolume,
    Material, MaterialError, Model, PointLight, ReflectionProbe, Shape, Sky, SpotLight, Sun,
    Surface, Transform,
};

const MAGIC: &[u8; 8] = b"QLHLIGHT";
/// Also fixes the sizes of the tiles, of the faces and of the mips.
const VERSION: u32 = 1;
const HEADER: usize = 32;
/// Raise it when the bake changes what it makes of the same scene.
const BAKE_VERSION: u32 = 2;
/// Above the largest light there can be, about 22 MB.
const MAX_BYTES: u64 = 32 << 20;

/// What the light file of a scene holds.
#[derive(Debug, Clone, PartialEq)]
pub struct LightFile {
    /// [`light_key`] of the scene it was baked from.
    pub key: u64,
    pub light: BakedLight,
}

#[derive(Debug, Error)]
pub enum LightFileError {
    #[error("cannot read {path}: {cause}. Check that the file is accessible")]
    Read { path: PathBuf, cause: io::Error },
    #[error("this is not a light file. Run `quilha bake` to make it again")]
    NotALightFile,
    #[error(
        "the light file has version {0}, and this Quilha reads version {VERSION}. Run `quilha bake` again"
    )]
    Version(u32),
    #[error("the light file is corrupt: {0}. Run `quilha bake` again")]
    Corrupt(String),
    #[error(transparent)]
    Model(#[from] AssetError),
    #[error(transparent)]
    Material(#[from] MaterialError),
}

impl LightFile {
    pub fn to_bytes(&self) -> Vec<u8> {
        let BakedLight { volume, probes } = &self.light;
        let mut body = Vec::new();
        if let Some(BakedVolume {
            transform,
            counts,
            irradiance,
            distances,
        }) = volume
        {
            put(&mut body, counts.map(u32::to_le_bytes));
            put_floats(&mut body, &transform.to_cols_array());
            put(&mut body, irradiance.iter().map(|half| half.to_le_bytes()));
            put(&mut body, distances.iter().map(|half| half.to_le_bytes()));
        }
        body.extend((probes.len() as u32).to_le_bytes());
        for BakedProbe {
            transform,
            position,
            texels,
        } in probes
        {
            put_floats(&mut body, &position.to_array());
            put_floats(&mut body, &transform.to_cols_array());
            put(&mut body, texels.iter().map(|half| half.to_le_bytes()));
        }

        let mut bytes = Vec::with_capacity(HEADER + body.len());
        bytes.extend(MAGIC);
        bytes.extend(VERSION.to_le_bytes());
        bytes.extend(u32::from(volume.is_some()).to_le_bytes());
        bytes.extend(self.key.to_le_bytes());
        bytes.extend(fnv(FNV_START, &body).to_le_bytes());
        bytes.extend(body);
        bytes
    }

    /// The bytes are not trusted: anything wrong is an error, and no more is
    /// allocated than they hold.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, LightFileError> {
        if !bytes.starts_with(MAGIC) {
            return Err(LightFileError::NotALightFile);
        }
        let mut reader = Reader(&bytes[MAGIC.len()..]);
        let version = reader.u32()?;
        if version != VERSION {
            return Err(LightFileError::Version(version));
        }
        let has_volume = reader.u32()?;
        let key = u64::from_le_bytes(reader.array()?);
        let checksum = u64::from_le_bytes(reader.array()?);
        if fnv(FNV_START, reader.0) != checksum {
            return Err(corrupt("the checksum does not match"));
        }

        let volume = match has_volume {
            0 => None,
            1 => Some(reader.volume()?),
            _ => return Err(corrupt("it does not tell whether there is a volume")),
        };
        let count = reader.u32()? as usize;
        if count > BakedLight::MAX_REFLECTION_PROBES {
            return Err(corrupt("it has too many reflection probes"));
        }
        let probes = (0..count)
            .map(|_| reader.probe())
            .collect::<Result<_, _>>()?;
        if !reader.0.is_empty() {
            return Err(corrupt("it is longer than what it describes"));
        }
        let light = BakedLight { volume, probes };
        light.validate().map_err(corrupt)?;
        Ok(Self { key, light })
    }
}

fn corrupt(cause: impl ToString) -> LightFileError {
    LightFileError::Corrupt(cause.to_string())
}

fn put<const N: usize>(bytes: &mut Vec<u8>, values: impl IntoIterator<Item = [u8; N]>) {
    for value in values {
        bytes.extend(value);
    }
}

fn put_floats(bytes: &mut Vec<u8>, values: &[f32]) {
    put(bytes, values.iter().map(|value| value.to_le_bytes()));
}

/// What is left to read.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], LightFileError> {
        let (taken, rest) = self
            .0
            .split_at_checked(count)
            .ok_or_else(|| corrupt("it ends too soon"))?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], LightFileError> {
        let mut array = [0; N];
        array.copy_from_slice(self.take(N)?);
        Ok(array)
    }

    fn u32(&mut self) -> Result<u32, LightFileError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn floats<const N: usize>(&mut self) -> Result<[f32; N], LightFileError> {
        let mut floats = [0.0; N];
        for float in &mut floats {
            *float = f32::from_le_bytes(self.array()?);
        }
        Ok(floats)
    }

    fn matrix(&mut self) -> Result<Mat4, LightFileError> {
        Ok(Mat4::from_cols_array(&self.floats()?))
    }

    fn halves(&mut self, count: usize) -> Result<Vec<u16>, LightFileError> {
        let size = count
            .checked_mul(2)
            .ok_or_else(|| corrupt("it is too large"))?;
        let (halves, _) = self.take(size)?.as_chunks::<2>();
        Ok(halves
            .iter()
            .map(|&half| u16::from_le_bytes(half))
            .collect())
    }

    fn volume(&mut self) -> Result<BakedVolume, LightFileError> {
        let counts = [self.u32()?, self.u32()?, self.u32()?];
        let probes = counts
            .iter()
            .try_fold(1_u32, |total, &count| total.checked_mul(count))
            .filter(|&total| total <= BakedLight::MAX_VOLUME_PROBES)
            .ok_or_else(|| corrupt("its volume has too many probes"))?
            as usize;
        let transform = self.matrix()?;
        let irradiance = BakedLight::IRRADIANCE_TILE.pow(2) as usize * 4;
        let distances = BakedLight::DISTANCE_TILE.pow(2) as usize * 2;
        Ok(BakedVolume {
            transform,
            counts,
            irradiance: self.halves(probes * irradiance)?,
            distances: self.halves(probes * distances)?,
        })
    }

    fn probe(&mut self) -> Result<BakedProbe, LightFileError> {
        let position = Vec3::from_array(self.floats()?);
        let transform = self.matrix()?;
        let texels: u32 = (0..BakedLight::PROBE_MIPS)
            .map(|mip| (BakedLight::PROBE_SIZE >> mip).pow(2) * 6)
            .sum();
        Ok(BakedProbe {
            transform,
            position,
            texels: self.halves(texels as usize * 4)?,
        })
    }
}

/// `room.ron` keeps its light in `room.light`.
pub fn light_path(scene: &Path) -> PathBuf {
    scene.with_extension("light")
}

/// Whether a bake may write to `path`: there is nothing, or a file that starts
/// as the ones of a bake do. An old or broken one also counts.
pub(crate) fn is_replaceable_light(path: &Path) -> Result<bool, LightFileError> {
    let mut head = Vec::new();
    let read =
        File::open(path).and_then(|file| file.take(MAGIC.len() as u64).read_to_end(&mut head));
    match read {
        Ok(_) => Ok(head == MAGIC),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(cause) => Err(LightFileError::Read {
            path: path.to_owned(),
            cause,
        }),
    }
}

/// The file at `path`, or `None` if there is none.
pub(crate) fn read_light(path: &Path) -> Result<Option<LightFile>, LightFileError> {
    let failed = |cause| LightFileError::Read {
        path: path.to_owned(),
        cause,
    };
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(failed(error)),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(corrupt("it is larger than any light file"));
    }
    LightFile::from_bytes(&bytes).map(Some)
}

/// How the light file of a scene stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightStatus {
    /// The scene has no `LightVolume` or `ReflectionProbe`.
    NotUsed,
    Missing,
    /// The scene, a model or a material changed since the bake.
    Outdated,
    Current,
    /// There is a file, but a model or a material that the light depends on was not
    /// read, so they cannot be compared. Only [`Preview`](super::Preview) says it.
    Unknown,
}

impl LightStatus {
    /// What to tell about the light of the scene at `scene`, if anything.
    pub fn advice(self, scene: &Path) -> Option<String> {
        let cause = match self {
            Self::NotUsed | Self::Current | Self::Unknown => return None,
            Self::Missing => "the light of this scene is not baked, so the sky lights it",
            Self::Outdated => "the baked light is from before the last changes to the scene",
        };
        Some(format!("{cause}. Run `{}`", bake_command(scene)))
    }
}

/// The command that bakes the scene at `scene`.
pub(crate) fn bake_command(scene: &Path) -> String {
    let scene = scene.display().to_string();
    if scene.contains(char::is_whitespace) {
        format!("quilha bake \"{scene}\"")
    } else {
        format!("quilha bake {scene}")
    }
}

/// What stays where the scene puts it: without `Walker`, `Animation`,
/// `Locomotion`, `Attach` and moving bodies, and without what is below them. The
/// baked light is made of this.
pub(crate) fn static_entities(document: &Document) -> Vec<EntityRecord> {
    let mut moving = HashSet::new();
    let mut still = Vec::new();
    // A document has parents before their children.
    for entity in document.entities() {
        let moves = entity.components.iter().any(|data| {
            matches!(
                data,
                ComponentData::Walker(_)
                    | ComponentData::Walker2d(_)
                    | ComponentData::Animation(_)
                    | ComponentData::Locomotion(_)
                    | ComponentData::Attach(_)
                    | ComponentData::Body(Body::Dynamic | Body::Kinematic)
                    | ComponentData::Body2d(Body2d::Dynamic | Body2d::Kinematic)
            )
        });
        let carried = entity
            .parent
            .as_deref()
            .is_some_and(|parent| moving.contains(parent));
        if moves || carried {
            moving.insert(entity.id.as_str());
        } else {
            still.push(entity.clone());
        }
    }
    still
}

/// Whether any of the [`static_entities`] has a box to bake.
pub(super) fn uses_light(still: &[EntityRecord]) -> bool {
    still.iter().flat_map(|e| &e.components).any(|data| {
        matches!(
            data.kind(),
            ComponentKind::LightVolume | ComponentKind::ReflectionProbe
        )
    })
}

/// How a light file with the key `baked` stands. Reads no file: `loaded` has the
/// models and materials read so far.
pub(super) fn compare_light(
    document: &Document,
    baked: Option<u64>,
    loaded: &Fingerprints,
) -> LightStatus {
    let still = static_entities(document);
    if !uses_light(&still) {
        return LightStatus::NotUsed;
    }
    let Some(baked) = baked else {
        return LightStatus::Missing;
    };
    let unread = still
        .iter()
        .flat_map(|e| &e.components)
        .any(|data| match data {
            ComponentData::Model(model) => !loaded.contains_key(&model.path),
            ComponentData::Surface(surface) => {
                surface.paths().any(|path| !loaded.contains_key(path))
            }
            _ => false,
        });
    if unread {
        LightStatus::Unknown
    } else if light_key(document, loaded) == baked {
        LightStatus::Current
    } else {
        LightStatus::Outdated
    }
}

/// Compares the light file next to the scene with the scene and its models.
pub fn check_light(document: &Document) -> Result<LightStatus, LightFileError> {
    find_light(document, Fingerprints::new()).map(|(status, _)| status)
}

/// [`check_light`], along with the file it read. For `loaded`, see
/// [`scene_key`].
pub(crate) fn find_light(
    document: &Document,
    loaded: Fingerprints,
) -> Result<(LightStatus, Option<LightFile>), LightFileError> {
    if !uses_light(&static_entities(document)) {
        return Ok((LightStatus::NotUsed, None));
    }
    let Some(scene) = document.path() else {
        return Ok((LightStatus::Missing, None));
    };
    let Some(file) = read_light(&light_path(scene))? else {
        return Ok((LightStatus::Missing, None));
    };
    let status = if file.key == scene_key(document, loaded)? {
        LightStatus::Current
    } else {
        LightStatus::Outdated
    };
    Ok((status, Some(file)))
}

/// [`light_key`] of the document and of the model and material files it refers to. Reads only
/// those that are not `loaded`, which takes most of the time.
pub(crate) fn scene_key(document: &Document, loaded: Fingerprints) -> Result<u64, LightFileError> {
    let folder = document.path().and_then(Path::parent);
    let folder = folder.unwrap_or(Path::new(""));
    let mut models = loaded;
    for data in static_entities(document).iter().flat_map(|e| &e.components) {
        if let ComponentData::Surface(surface) = data {
            for path in surface.paths() {
                if !models.contains_key(path) {
                    let fingerprint = read_fingerprint(&folder.join(path))?;
                    models.insert(path.to_owned(), fingerprint);
                }
            }
        }
        if let ComponentData::Model(model) = data
            && !models.contains_key(&model.path)
        {
            let fingerprint = load_gltf(&folder.join(&model.path))?.fingerprint();
            models.insert(model.path.clone(), fingerprint);
        }
    }
    Ok(light_key(document, &models))
}

/// A number that changes with whatever in the scene changes its baked light, and
/// is the same on any system. `files` has the
/// [`fingerprint`](quilha_assets::Model::fingerprint) of each `Model.path` and the
/// number of each material of a `Surface`.
///
/// It is made of the values written in the scene, not of matrices, whose sines
/// and cosines differ between systems. The camera, the fog, the shadow distance
/// of the sun, names and ids do not count, and neither does what moves (see
/// [`Body`], [`Body2d`], [`Walker`](super::Walker), [`Walker2d`](super::Walker2d) and [`Animation`](super::Animation)) nor
/// physics.
pub fn light_key(document: &Document, files: &HashMap<String, u64>) -> u64 {
    let entities = static_entities(document);
    let by_id: HashMap<&str, &EntityRecord> = entities.iter().map(|e| (&*e.id, e)).collect();
    let mut key = Key(FNV_START);
    key.number(BAKE_VERSION.into());

    // The first of each in the scene, or the default: the same light.
    let first = |kind| entities.iter().find_map(|e| e.component(kind));
    let Sun {
        direction,
        color,
        shadow_distance: _,
    } = match first(ComponentKind::Sun) {
        Some(ComponentData::Sun(sun)) => sun.clone(),
        _ => Sun::default(),
    };
    key.floats(&direction);
    key.floats(&color);
    let Sky {
        zenith,
        horizon,
        ground,
    } = match first(ComponentKind::Sky) {
        Some(ComponentData::Sky(sky)) => sky.clone(),
        _ => Sky::default(),
    };
    key.floats(&zenith);
    key.floats(&horizon);
    key.floats(&ground);

    for entity in &entities {
        let EntityRecord {
            id: _,
            name: _,
            parent: _,
            components,
        } = entity;
        for data in components {
            match data {
                // Where things are is hashed with what is there.
                ComponentData::Transform(Transform { .. }) => continue,
                ComponentData::Camera(Camera { .. }) | ComponentData::Fog(Fog { .. }) => continue,
                // Hashed above.
                ComponentData::Sun(_) | ComponentData::Sky(_) => continue,
                // Only counts along with a shape.
                ComponentData::Material(_) => continue,
                // Physics gives no light, and what moves is not here.
                ComponentData::Body(_)
                | ComponentData::BoxCollider(_)
                | ComponentData::BallCollider(_)
                | ComponentData::CylinderCollider(_)
                | ComponentData::MeshCollider(_)
                | ComponentData::Walker(_)
                | ComponentData::Animation(_)
                | ComponentData::Locomotion(_)
                | ComponentData::Attach(_)
                | ComponentData::PlayerView(_)
                | ComponentData::Gestures(_) => continue,
                // What is 2D neither gives light nor takes it.
                ComponentData::Camera2d(_)
                | ComponentData::Sprite(_)
                | ComponentData::SpriteAnimation(_)
                | ComponentData::Body2d(_)
                | ComponentData::BoxCollider2d(_)
                | ComponentData::BallCollider2d(_)
                | ComponentData::Hinge2d(_)
                | ComponentData::Walker2d(_) => continue,
                _ => {}
            }
            key.number(data.kind() as u64);
            key.placement(entity, &by_id);
            match data {
                ComponentData::PointLight(PointLight {
                    color,
                    range,
                    shadows,
                }) => {
                    key.floats(color);
                    key.floats(&[*range]);
                    key.number((*shadows).into());
                }
                ComponentData::SpotLight(SpotLight {
                    color,
                    range,
                    shadows,
                    inner_angle,
                    outer_angle,
                }) => {
                    key.floats(color);
                    key.floats(&[*range, *inner_angle, *outer_angle]);
                    key.number((*shadows).into());
                }
                ComponentData::LightVolume(LightVolume { spacing }) => key.floats(&[*spacing]),
                ComponentData::ReflectionProbe(ReflectionProbe { offset }) => key.floats(offset),
                ComponentData::Shape(shape) => {
                    key.number(match shape {
                        Shape::Cube => 0,
                        Shape::Sphere => 1,
                        Shape::Plane => 2,
                    });
                    let Material {
                        color,
                        roughness,
                        metallic,
                        emissive,
                        grid,
                    } = match entity.component(ComponentKind::Material) {
                        Some(ComponentData::Material(material)) => material.clone(),
                        _ => Material::default(),
                    };
                    key.floats(&color);
                    key.floats(&[roughness, metallic]);
                    key.floats(&emissive);
                    key.number(grid.into());
                }
                ComponentData::Model(Model { path }) => {
                    key.file(path, files);
                }
                ComponentData::Surface(Surface { path, parts }) => {
                    key.file(path, files);
                    key.number(parts.len() as u64);
                    for (part, path) in parts {
                        key.number(part.len() as u64);
                        key.0 = fnv(key.0, part.as_bytes());
                        key.file(path, files);
                    }
                }
                _ => {}
            }
        }
    }
    key.0
}

struct Key(u64);

impl Key {
    fn number(&mut self, number: u64) {
        self.0 = fnv(self.0, &number.to_le_bytes());
    }

    fn floats(&mut self, values: &[f32]) {
        for value in values {
            // Adding zero turns -0.0 into 0.0.
            self.0 = fnv(self.0, &(value + 0.0).to_le_bytes());
        }
    }

    /// What is in the file at `path`, and not where it is.
    fn file(&mut self, path: &str, files: &HashMap<String, u64>) {
        let fingerprint = files.get(path);
        self.number(fingerprint.is_some().into());
        self.number(fingerprint.copied().unwrap_or_default());
    }

    /// The transforms of the entity and of its parents. Those that change
    /// nothing are left out: writing them or not is the same.
    fn placement(&mut self, entity: &EntityRecord, by_id: &HashMap<&str, &EntityRecord>) {
        let mut next = Some(entity);
        while let Some(entity) = next {
            if let Some(ComponentData::Transform(transform)) =
                entity.component(ComponentKind::Transform)
                && *transform != Transform::default()
            {
                let Transform {
                    position,
                    rotation,
                    scale,
                } = transform;
                self.number(1);
                self.floats(position);
                self.floats(rotation);
                self.floats(scale);
            }
            // A document has no cycles.
            next = entity
                .parent
                .as_deref()
                .and_then(|id| by_id.get(id).copied());
        }
        self.number(0);
    }
}

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a.
fn fnv(start: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(start, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A volume of 2 probes and, if asked, a reflection probe.
    fn file(reflection: bool) -> LightFile {
        let probe = BakedProbe {
            transform: Mat4::from_scale(Vec3::splat(2.0)),
            position: Vec3::new(1.0, 2.0, 3.0),
            texels: (0..21840 * 6 * 4).map(|i| (i % 0x7000) as u16).collect(),
        };
        LightFile {
            key: 0x0123_4567_89ab_cdef,
            light: BakedLight {
                volume: Some(BakedVolume {
                    transform: Mat4::from_scale(Vec3::new(6.0, 3.0, 4.0)),
                    counts: [2, 1, 1],
                    irradiance: (0..2 * 64 * 4).collect(),
                    distances: (0..2 * 256 * 2).collect(),
                }),
                probes: if reflection { vec![probe] } else { Vec::new() },
            },
        }
    }

    /// Rewrites the checksum, to reach what is checked after it.
    fn sealed(mut bytes: Vec<u8>) -> Vec<u8> {
        let checksum = fnv(FNV_START, &bytes[HEADER..]);
        bytes[24..HEADER].copy_from_slice(&checksum.to_le_bytes());
        bytes
    }

    #[test]
    fn light_goes_and_comes_back() {
        let empty = LightFile {
            key: 7,
            light: BakedLight::default(),
        };
        for file in [file(true), file(false), empty] {
            assert_eq!(LightFile::from_bytes(&file.to_bytes()).unwrap(), file);
        }
    }

    #[test]
    fn every_cut_and_changed_byte_is_an_error() {
        let file = file(false);
        let bytes = file.to_bytes();
        for length in 0..bytes.len() {
            assert!(LightFile::from_bytes(&bytes[..length]).is_err(), "{length}");
        }
        let longer = [&bytes[..], &[0]].concat();
        assert!(LightFile::from_bytes(&longer).is_err());
        for at in 0..bytes.len() {
            let mut changed = bytes.clone();
            changed[at] ^= 1;
            let result = LightFile::from_bytes(&changed);
            // A changed key reads as the light of another scene.
            if (16..24).contains(&at) {
                assert_ne!(result.unwrap().key, file.key);
            } else {
                assert!(result.is_err(), "byte {at}");
            }
        }
    }

    #[test]
    fn what_the_checksum_lets_through_is_still_checked() {
        let bytes = file(false).to_bytes();
        let with = |at: usize, value: u32| {
            let mut changed = bytes.clone();
            changed[at..at + 4].copy_from_slice(&value.to_le_bytes());
            LightFile::from_bytes(&sealed(changed))
        };
        // Counts that would take far more memory than there is.
        for value in [u32::MAX, 8193, 0, 3] {
            assert!(with(HEADER, value).is_err(), "{value}");
        }
        assert!(with(bytes.len() - 4, u32::MAX).is_err(), "probes");
        assert!(with(bytes.len() - 4, 1).is_err(), "missing probe");
        // The first half of the irradiance, not a number.
        assert!(with(HEADER + 12 + 64, 0x7C00).is_err());
        assert!(matches!(with(8, 2), Err(LightFileError::Version(2))));
        assert!(matches!(
            LightFile::from_bytes(b"(version: 1)"),
            Err(LightFileError::NotALightFile)
        ));
    }

    #[test]
    fn the_light_is_next_to_the_scene() {
        assert_eq!(
            light_path(Path::new("demos/room.ron")),
            Path::new("demos/room.light")
        );
    }

    const SCENE: &str = r#"(version: 1, entities: [
        (id: "camera", name: "Camera", components: [Camera()]),
        (id: "sun", name: "Sun", components: [Sun()]),
        (id: "room", name: "Room", components: [Transform(position: (1.0, 0.0, 0.0))]),
        (id: "wall", name: "Wall", parent: "room", components: [Shape(Cube)]),
        (id: "boat", name: "Boat", components: [Model(path: "boat.glb")]),
        (id: "lamp", name: "Lamp", components: [PointLight()]),
        (id: "volume", name: "Volume", components: [LightVolume()]),
    ])"#;

    fn key_of(text: &str, fingerprint: u64) -> u64 {
        let document = Document::from_ron(text, Path::new("test.ron")).unwrap();
        light_key(
            &document,
            &HashMap::from([("boat.glb".to_owned(), fingerprint)]),
        )
    }

    #[test]
    fn the_key_follows_only_what_changes_the_light() {
        let key = key_of(SCENE, 1);
        let changed = |from: &str, to: &str| {
            assert!(SCENE.contains(from), "{from}");
            key_of(&SCENE.replace(from, to), 1) != key
        };
        let same = [
            (
                "Camera()",
                "Camera(fov_y: 30.0), Transform(position: (0.0, 5.0, 0.0))",
            ),
            ("Sun()", "Sun(shadow_distance: 5.0)"),
            ("[Sun()]", "[]"),
            ("Sun()", "Sun(), Fog(density: 0.5)"),
            (r#"name: "Wall""#, r#"name: "North wall""#),
            (r#"id: "lamp""#, r#"id: "bulb""#),
            ("Shape(Cube)", "Transform(), Shape(Cube), Material()"),
            ("position: (1.0, 0.0, 0.0)", "position: (1.0, -0.0, 0.0)"),
        ];
        for (from, to) in same {
            assert!(!changed(from, to), "{from} -> {to}");
        }
        let different = [
            ("Sun()", "Sun(color: (1.0, 1.0, 1.0))"),
            ("Sun()", "Sun(), Sky(ground: (1.0, 1.0, 1.0))"),
            ("position: (1.0, 0.0, 0.0)", "position: (2.0, 0.0, 0.0)"),
            (r#"parent: "room", "#, ""),
            ("Shape(Cube)", "Shape(Sphere)"),
            ("Shape(Cube)", "Shape(Cube), Material(roughness: 0.1)"),
            ("PointLight()", "PointLight(shadows: true)"),
            ("PointLight()", "SpotLight()"),
            ("LightVolume()", "LightVolume(spacing: 0.5)"),
            ("LightVolume()", "LightVolume(), ReflectionProbe()"),
        ];
        for (from, to) in different {
            assert!(changed(from, to), "{from} -> {to}");
        }
        assert_ne!(key_of(SCENE, 2), key, "model");
    }

    #[test]
    fn what_moves_does_not_change_the_key() {
        let key = key_of(SCENE, 1);
        let with = |more: &str| {
            let text = SCENE.replace("LightVolume()]),", &format!("LightVolume()]), {more}"));
            assert_ne!(text, SCENE);
            key_of(&text, 1)
        };
        let crate_at = |x: f32| {
            with(&format!(
                r#"(id: "crate", components: [Transform(position: ({x:?}, 0.0, 0.0)),
                    Shape(Cube), Body(Dynamic), BoxCollider()]),
                (id: "lid", parent: "crate", components: [Shape(Plane), PointLight()]),"#
            ))
        };
        // Creating, moving and deleting it.
        assert_eq!(crate_at(1.0), key);
        assert_eq!(crate_at(2.0), key);
        for moving in [
            r#"(id: "a", components: [Shape(Cube), Body(Kinematic), BoxCollider()]),"#,
            r#"(id: "a", components: [Model(path: "other.glb"), Animation()]),"#,
            r#"(id: "a", components: [Walker()]),
               (id: "b", parent: "a", components: [SpotLight()]),"#,
        ] {
            assert_eq!(with(moving), key, "{moving}");
        }
        // Physics alone changes nothing, and what has it still counts.
        let solid = SCENE.replace("Shape(Cube)", "Shape(Cube), Body(Fixed), BoxCollider()");
        let ball = SCENE.replace("Shape(Cube)", "Shape(Cube), BallCollider()");
        let mesh = SCENE.replace(
            r#"Model(path: "boat.glb")"#,
            r#"Model(path: "boat.glb"), MeshCollider()"#,
        );
        let can = SCENE.replace("Shape(Cube)", "Shape(Cube), CylinderCollider()");
        let sprite = SCENE.replace("Shape(Cube)", r#"Shape(Cube), Sprite(image: "a.png")"#);
        for text in [solid, ball, can, mesh, sprite] {
            assert_ne!(text, SCENE);
            assert_eq!(key_of(&text, 1), key, "{text}");
        }
        let wall = SCENE.replace(
            "Shape(Cube)",
            "Transform(position: (0.0, 1.0, 0.0)), Shape(Cube)",
        );
        assert_ne!(key_of(&wall, 1), key);
        assert_ne!(
            with(r#"(id: "a", components: [Shape(Cube), BoxCollider()]),"#),
            key
        );
    }

    #[test]
    fn a_box_that_moves_is_not_baked_or_asked_for() {
        let text = r#"(version: 1, entities: [
            (id: "player", components: [Walker()]),
            (id: "volume", parent: "player", components: [LightVolume()]),
        ])"#;
        let document = Document::from_ron(text, Path::new("test.ron")).unwrap();
        // Else it would ask for a bake that finds nothing to do.
        assert_eq!(check_light(&document).unwrap(), LightStatus::NotUsed);
    }

    #[test]
    fn what_moves_in_2d_is_left_out_as_in_3d() {
        let text = r#"(version: 1, entities: [
            (id: "eye", components: [Camera2d()]),
            (id: "ground", components: [BoxCollider2d()]),
            (id: "crate", components: [Body2d(Dynamic), BoxCollider2d()]),
            (id: "gate", components: [Body2d(Kinematic), BoxCollider2d()]),
            (id: "hero", components: [Walker2d()]),
            (id: "picture", parent: "hero", components: [Sprite(image: "a.png")]),
        ])"#;
        let document = Document::from_ron(text, Path::new("test.ron")).unwrap();
        let still: Vec<String> = static_entities(&document)
            .into_iter()
            .map(|entity| entity.id)
            .collect();
        assert_eq!(still, ["eye", "ground"]);
    }

    #[test]
    fn the_key_only_reads_models_that_are_not_loaded() {
        let document = Document::from_ron(SCENE, Path::new("test.ron")).unwrap();
        let loaded = HashMap::from([("boat.glb".to_owned(), 7)]);
        // There is no such file.
        assert!(scene_key(&document, HashMap::new()).is_err());
        assert_eq!(scene_key(&document, loaded).unwrap(), key_of(SCENE, 7));
    }

    #[test]
    fn the_status_tells_how_the_file_stands() {
        let folder = std::env::temp_dir().join(format!("quilha-light-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let scene = folder.join("room.ron");
        let text = SCENE.replace(
            r#"(id: "boat", name: "Boat", components: [Model(path: "boat.glb")]),"#,
            "",
        );
        std::fs::write(&scene, &text).unwrap();
        let document = Document::open(&scene).unwrap();
        let status = || check_light(&document);
        let missing = status().unwrap();

        let mut file = file(false);
        std::fs::write(light_path(&scene), file.to_bytes()).unwrap();
        let outdated = status().unwrap();
        file.key = light_key(&document, &HashMap::new());
        std::fs::write(light_path(&scene), file.to_bytes()).unwrap();
        let current = status().unwrap();
        std::fs::write(light_path(&scene), "broken").unwrap();
        let broken = status();
        std::fs::remove_dir_all(&folder).unwrap();

        assert_eq!(missing, LightStatus::Missing);
        assert_eq!(outdated, LightStatus::Outdated);
        assert_eq!(current, LightStatus::Current);
        assert!(matches!(broken, Err(LightFileError::NotALightFile)));
        assert_eq!(check_light(&Document::new()).unwrap(), LightStatus::NotUsed);
    }
}
