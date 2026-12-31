//! The components a scene file can hold. Doc comments and `@` limits are read
//! at run time: they are the schema and what validation enforces.

use std::collections::BTreeMap;
use std::fmt;

use bevy_ecs::component::Component;
use bevy_ecs::world::EntityWorldMut;
use bevy_reflect::{PartialReflect, Reflect, TypeInfo, Typed};
use glam::{EulerRot, Mat4, Quat, Vec3};
use quilha_render as render;
use serde::{Deserialize, Serialize};

/// Marks a field whose three numbers are a color, for the schema.
#[derive(Reflect)]
pub(crate) struct Rgb;

/// Marks a number that has no fraction, for the schema and validation.
#[derive(Reflect)]
pub(crate) struct Whole;

/// Where the entity is, relative to its parent.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Transform {
    /// Position in meters, `+Y` up.
    pub position: [f32; 3],
    /// Degrees: pitch (X), yaw (Y), roll (Z). Applied roll first, then pitch, then yaw.
    pub rotation: [f32; 3],
    /// Size factor along each local axis.
    #[reflect(@0.0001..=100000.0_f32)]
    pub scale: [f32; 3],
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            rotation: [0.0; 3],
            scale: [1.0; 3],
        }
    }
}

impl Transform {
    /// Local to parent.
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            Vec3::from_array(self.scale),
            self.orientation(),
            Vec3::from_array(self.position),
        )
    }

    /// `rotation` as a quaternion.
    pub(crate) fn orientation(&self) -> Quat {
        let [pitch, yaw, roll] = self.rotation.map(f32::to_radians);
        Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll)
    }
}

/// The point of view of the scene, looking towards the local `-Z`.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct Camera {
    /// Vertical field of view in degrees.
    #[reflect(@1.0..=179.0_f32)]
    pub fov_y: f32,
    /// Distance to the near plane in meters.
    #[reflect(@0.001..=10.0_f32)]
    pub near: f32,
    /// Brightness of the picture in EV: each unit up doubles the light.
    #[reflect(@-16.0..=16.0_f32)]
    pub exposure: f32,
    /// Part of the picture spread around bright things; 0 turns it off.
    #[reflect(@0.0..=1.0_f32)]
    pub bloom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            fov_y: 60.0,
            near: 0.05,
            exposure: 0.0,
            bloom: render::Effects::default().bloom,
        }
    }
}

/// A distant light, equally strong everywhere.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Sun {
    /// Direction the light travels. Its length does not matter, but it must be
    /// possible to normalize it: not zero, tiny or huge.
    pub direction: [f32; 3],
    /// Light intensity in linear RGB.
    #[reflect(@0.0..=1000.0_f32, @Rgb)]
    pub color: [f32; 3],
    /// Meters from the camera that have shadows; 0 turns them off.
    #[reflect(@0.0..=10000.0_f32)]
    pub shadow_distance: f32,
}

impl Default for Sun {
    fn default() -> Self {
        let sun = render::Sun::default();
        Self {
            direction: sun.direction.to_array(),
            color: sun.color.to_array(),
            shadow_distance: sun.shadow_distance,
        }
    }
}

/// Sky gradient, also used as ambient light and distance haze.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Sky {
    /// Color straight up, in linear RGB.
    #[reflect(@0.0..=1000.0_f32, @Rgb)]
    pub zenith: [f32; 3],
    /// Color at the horizon, in linear RGB.
    #[reflect(@0.0..=1000.0_f32, @Rgb)]
    pub horizon: [f32; 3],
    /// Color straight down, in linear RGB.
    #[reflect(@0.0..=1000.0_f32, @Rgb)]
    pub ground: [f32; 3],
}

impl Default for Sky {
    fn default() -> Self {
        let sky = render::Sky::default();
        Self {
            zenith: sky.zenith.to_array(),
            horizon: sky.horizon.to_array(),
            ground: sky.ground.to_array(),
        }
    }
}

/// Air that glows where light crosses it and hides what is far. It replaces the
/// distance haze of the sky.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Fog {
    /// Color of the air, in linear RGB.
    #[reflect(@0.0..=1.0_f32, @Rgb)]
    pub color: [f32; 3],
    /// Part of the light lost per meter.
    #[reflect(@0.0..=1.0_f32)]
    pub density: f32,
    /// Above 0, light goes mostly forward, so the fog is brighter around lamps;
    /// at 0, it goes evenly in every direction.
    #[reflect(@-0.9..=0.9_f32)]
    pub anisotropy: f32,
}

impl Default for Fog {
    fn default() -> Self {
        Self {
            color: [0.9; 3],
            density: 0.02,
            anisotropy: 0.5,
        }
    }
}

/// A lamp that shines in every direction and fades with the square of the
/// distance.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct PointLight {
    /// Irradiance at one meter in linear RGB, in the same unit as `Sun.color`.
    #[reflect(@0.0..=100000.0_f32, @Rgb)]
    pub color: [f32; 3],
    /// Meters at which the light has faded to nothing. `Transform.scale` does
    /// not change it.
    #[reflect(@0.01..=1000.0_f32)]
    pub range: f32,
    /// Whether things block this light. Only a limited number of lights can.
    pub shadows: bool,
}

impl Default for PointLight {
    fn default() -> Self {
        Self {
            color: [10.0; 3],
            range: 10.0,
            shadows: false,
        }
    }
}

/// A lamp that shines in a cone towards its local `-Z`, and fades with the
/// square of the distance.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct SpotLight {
    /// Irradiance at one meter in linear RGB, in the same unit as `Sun.color`.
    #[reflect(@0.0..=100000.0_f32, @Rgb)]
    pub color: [f32; 3],
    /// Meters at which the light has faded to nothing. `Transform.scale` does
    /// not change it.
    #[reflect(@0.01..=1000.0_f32)]
    pub range: f32,
    /// Whether things block this light. Only a limited number of lights can.
    pub shadows: bool,
    /// Degrees from the axis inside of which the light has full strength. At
    /// most `outer_angle`.
    #[reflect(@0.0..=80.0_f32)]
    pub inner_angle: f32,
    /// Degrees from the axis outside of which there is no light.
    #[reflect(@1.0..=80.0_f32)]
    pub outer_angle: f32,
}

impl Default for SpotLight {
    fn default() -> Self {
        let PointLight {
            color,
            range,
            shadows,
        } = PointLight::default();
        Self {
            color,
            range,
            shadows,
            inner_angle: 20.0,
            outer_angle: 30.0,
        }
    }
}

/// A box whose inside is lit by a grid of probes, instead of by the sky. The box
/// is the unit cube of `Transform`, whose `scale` is its size in meters. With
/// traced light it works at once. With baked light, it takes effect after
/// `quilha bake`.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct LightVolume {
    /// Meters between probes, at most.
    #[reflect(@0.25..=render::LightVolume::MAX_SPACING)]
    pub spacing: f32,
}

impl Default for LightVolume {
    fn default() -> Self {
        Self { spacing: 1.0 }
    }
}

/// A box whose inside reflects a picture taken from one point. The box is the
/// unit cube of `Transform`, whose `scale` is its size in meters: make it match
/// the walls. It takes effect after `quilha bake`.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct ReflectionProbe {
    /// Meters from the center of the box to where the picture is taken, along
    /// the sides of the box, which turn with it. Moves it out of furniture, and
    /// must leave it inside the box.
    pub offset: [f32; 3],
}

/// A built-in shape, one meter wide and centered at the entity.
#[derive(
    Component, Reflect, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq,
)]
#[require(Transform)]
pub enum Shape {
    /// A cube.
    #[default]
    Cube,
    /// A sphere.
    Sphere,
    /// A horizontal square facing `+Y`.
    Plane,
}

/// A 3D model from a file, with its own materials. `Material` does not affect it.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct Model {
    /// Required. A `.gltf` or `.glb` file, relative to the folder of the scene
    /// file and written with `/`, such as `models/boat.glb`.
    pub path: String,
}

/// How the surface of a shape looks.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Material {
    /// Base color in linear RGB.
    #[reflect(@0.0..=1.0_f32, @Rgb)]
    pub color: [f32; 3],
    /// 0 is a mirror-like highlight, 1 is fully matte.
    #[reflect(@0.0..=1.0_f32)]
    pub roughness: f32,
    /// 0 is plastic, wood or stone; 1 is bare metal.
    #[reflect(@0.0..=1.0_f32)]
    pub metallic: f32,
    /// Light the surface gives off by itself, in linear RGB. It only lights what
    /// is around through baked light, inside a `LightVolume`: elsewhere, add a
    /// `PointLight` for that.
    #[reflect(@0.0..=1000.0_f32, @Rgb)]
    pub emissive: [f32; 3],
    /// Draws a one-meter grid in world space, useful as a ruler on floors.
    pub grid: bool,
}

impl Default for Material {
    fn default() -> Self {
        let material = render::Material::default();
        Self {
            color: material.color.to_array(),
            roughness: material.roughness,
            metallic: material.metallic,
            emissive: material.emissive.to_array(),
            grid: material.grid,
        }
    }
}

/// How physics moves the entity. Its colliders are its own and those below it.
#[derive(
    Component, Reflect, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq,
)]
#[require(Transform)]
pub enum Body {
    /// Stays where it is: floors and walls. The same as no `Body` at all.
    #[default]
    Fixed,
    /// Falls, is pushed and bumps into things.
    Dynamic,
    /// Moved by the game, such as a door: pushes others and nothing pushes it.
    Kinematic,
}

/// A solid box for physics. `BoxCollider()` covers `Shape(Cube)`.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct BoxCollider {
    /// Meters, before `Transform.scale`.
    #[reflect(@0.001..=1000.0_f32)]
    pub size: [f32; 3],
    /// From the entity to the center of the box, in local meters.
    pub offset: [f32; 3],
    /// 0 is ice; larger values slide less.
    #[reflect(@0.0..=2.0_f32)]
    pub friction: f32,
    /// Part of the speed kept after a hit: 0 stays down and 1 comes back as high.
    /// Of two things that touch, the one that bounces more counts.
    #[reflect(@0.0..=1.0_f32)]
    pub bounce: f32,
    /// Kilograms. Only counts in a moving body.
    #[reflect(@0.01..=10000.0_f32)]
    pub mass: f32,
    /// Blocks nothing and only tells what is inside of it.
    pub sensor: bool,
}

impl Default for BoxCollider {
    fn default() -> Self {
        Self {
            size: [1.0; 3],
            offset: [0.0; 3],
            friction: 0.6,
            bounce: 0.0,
            mass: 10.0,
            sensor: false,
        }
    }
}

/// A solid ball for physics. `BallCollider()` covers `Shape(Sphere)`.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct BallCollider {
    /// Meters, times the largest axis of `Transform.scale`.
    #[reflect(@0.001..=500.0_f32)]
    pub radius: f32,
    /// From the entity to the center of the ball, in local meters.
    pub offset: [f32; 3],
    /// 0 is ice; larger values slide less.
    #[reflect(@0.0..=2.0_f32)]
    pub friction: f32,
    /// Part of the speed kept after a hit: 0 stays down and 1 comes back as high.
    /// Of two things that touch, the one that bounces more counts.
    #[reflect(@0.0..=1.0_f32)]
    pub bounce: f32,
    /// How soon it stops rolling: 0 never does.
    #[reflect(@0.0..=20.0_f32)]
    pub rolling: f32,
    /// Kilograms. Only counts in a moving body.
    #[reflect(@0.01..=10000.0_f32)]
    pub mass: f32,
    /// Blocks nothing and only tells what is inside of it.
    pub sensor: bool,
}

impl Default for BallCollider {
    fn default() -> Self {
        let BoxCollider {
            size: _,
            offset,
            friction,
            bounce,
            mass,
            sensor,
        } = BoxCollider::default();
        Self {
            radius: 0.5,
            offset,
            friction,
            bounce,
            rolling: 0.3,
            mass,
            sensor,
        }
    }
}

/// A solid cylinder for physics, such as a can or a wheel. It stands along the
/// `Y` of the entity and rolls on its side.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct CylinderCollider {
    /// Meters, times the larger of X and Z of `Transform.scale`.
    #[reflect(@0.001..=500.0_f32)]
    pub radius: f32,
    /// Meters, times the Y of `Transform.scale`.
    #[reflect(@0.001..=1000.0_f32)]
    pub height: f32,
    /// From the entity to the center of the cylinder, in local meters.
    pub offset: [f32; 3],
    /// 0 is ice; larger values slide less.
    #[reflect(@0.0..=2.0_f32)]
    pub friction: f32,
    /// Part of the speed kept after a hit: 0 stays down and 1 comes back as high.
    /// Of two things that touch, the one that bounces more counts.
    #[reflect(@0.0..=1.0_f32)]
    pub bounce: f32,
    /// How soon it stops rolling: 0 never does.
    #[reflect(@0.0..=20.0_f32)]
    pub rolling: f32,
    /// Kilograms. Only counts in a moving body.
    #[reflect(@0.01..=10000.0_f32)]
    pub mass: f32,
    /// Blocks nothing and only tells what is inside of it.
    pub sensor: bool,
}

impl Default for CylinderCollider {
    fn default() -> Self {
        let BoxCollider {
            size: _,
            offset,
            friction,
            bounce,
            mass,
            sensor,
        } = BoxCollider::default();
        Self {
            radius: 0.5,
            height: 1.0,
            offset,
            friction,
            bounce,
            rolling: BallCollider::default().rolling,
            mass,
            sensor,
        }
    }
}

/// The triangles of the `Model` of the same entity, as a solid. For what does
/// not move.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct MeshCollider {
    /// 0 is ice; larger values slide less.
    #[reflect(@0.0..=2.0_f32)]
    pub friction: f32,
    /// Part of the speed kept after a hit: 0 stays down and 1 comes back as high.
    /// Of two things that touch, the one that bounces more counts.
    #[reflect(@0.0..=1.0_f32)]
    pub bounce: f32,
}

impl Default for MeshCollider {
    fn default() -> Self {
        Self {
            friction: BoxCollider::default().friction,
            bounce: BoxCollider::default().bounce,
        }
    }
}

/// A character that walks on what is solid. The entity is at its feet, and a
/// child `Camera` is at the height of its eyes.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct Walker {
    /// Meters from the feet to the top of the head.
    #[reflect(@0.2..=10.0_f32)]
    pub height: f32,
    /// Meters around its axis.
    #[reflect(@0.05..=5.0_f32)]
    pub radius: f32,
    /// Meters per second.
    #[reflect(@0.0..=100.0_f32)]
    pub speed: f32,
    /// How many times faster it runs.
    #[reflect(@1.0..=10.0_f32)]
    pub run: f32,
    /// Meters a jump rises; 0 does not jump.
    #[reflect(@0.0..=10.0_f32)]
    pub jump: f32,
    /// Meters of the highest step it climbs without jumping.
    #[reflect(@0.0..=2.0_f32)]
    pub step: f32,
    /// Degrees of the steepest ramp it climbs.
    #[reflect(@0.0..=89.0_f32)]
    pub slope: f32,
}

impl Default for Walker {
    fn default() -> Self {
        Self {
            height: 1.8,
            radius: 0.3,
            speed: 3.0,
            run: 1.7,
            jump: 0.9,
            step: 0.3,
            slope: 45.0,
        }
    }
}

/// Plays a clip on the `Model` of the same entity.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct Animation {
    /// Name of the clip; empty plays the first one.
    pub clip: String,
    /// Times the speed of the clip; 0 stops it.
    #[reflect(@0.0..=10.0_f32)]
    pub speed: f32,
    /// Seconds to pass from a clip to the next.
    #[reflect(@0.0..=5.0_f32)]
    pub fade: f32,
    /// Starts over at the end, instead of holding the last pose.
    pub repeat: bool,
    /// Where the clip is: a .clip file made by the import command of Quilha, from the folder of the scene, which plays on any human skeleton; empty uses the clips of the model.
    pub file: String,
}

impl Default for Animation {
    fn default() -> Self {
        Self {
            clip: String::new(),
            speed: 1.0,
            fade: 0.25,
            repeat: true,
            file: String::new(),
        }
    }
}

/// Moves the body of a character: chooses among five clips by how fast the Walker of this entity or of one above it goes, and by the ground under it. The steps follow the speed, so that the feet do not slide.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct Locomotion {
    /// Standing still: the name of a clip of the model, or a .clip file from the folder of the scene, which plays its first clip, or another as in moves/pack.clip#Walk. Empty leaves the body at rest.
    pub idle: String,
    /// Walking, written as idle; empty uses the one of running.
    pub walk: String,
    /// Running, written as idle; empty uses the one of walking.
    pub run: String,
    /// Going up in the air, played once, written as idle; empty uses the one of falling.
    pub jump: String,
    /// Falling, written as idle; empty uses the one of jumping.
    pub fall: String,
    /// The body faces where it goes, and keeps looking there when it stops. Otherwise it faces where the Walker looks, and goes backwards with its steps reversed.
    pub turn: bool,
    /// Seconds to pass from the ground to the air and back, and to change its pace.
    #[reflect(@0.0..=5.0_f32)]
    pub fade: f32,
}

impl Default for Locomotion {
    fn default() -> Self {
        Self {
            idle: String::new(),
            walk: String::new(),
            run: String::new(),
            jump: String::new(),
            fall: String::new(),
            turn: true,
            fade: 0.2,
        }
    }
}

impl Locomotion {
    /// The clips by the names of their fields.
    pub fn clips(&self) -> [(&'static str, &str); 5] {
        [
            ("idle", self.idle.as_str()),
            ("walk", self.walk.as_str()),
            ("run", self.run.as_str()),
            ("jump", self.jump.as_str()),
            ("fall", self.fall.as_str()),
        ]
    }

    /// The file and the name of a clip of [`Self::clips`], as in [`Animation`]:
    /// `walk.clip` is the first one of a file, `pack.clip#Walk` one of its clips by
    /// name, and all else a clip of the model.
    pub fn named(text: &str) -> (&str, &str) {
        const END: &str = ".clip";
        let small = text.to_ascii_lowercase();
        if small.ends_with(END) {
            (text, "")
        } else if let Some(at) = small.find(".clip#") {
            let end = at + END.len();
            (&text[..end], &text[end + 1..])
        } else {
            ("", text)
        }
    }
}

/// Shows a game through the eyes of a character or from behind it, on a Camera directly below a Walker: V changes between the two. During the game it puts the Camera in place, so its Transform only gives how much it looks up or down at the start.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct PlayerView {
    /// Starts behind the character, and the mouse goes around it. Otherwise it starts in its eyes, where only the camera does not see its head.
    pub behind: bool,
    /// Meters from the feet to the eyes, which is also what the camera behind looks at.
    #[reflect(@0.0..=10.0_f32)]
    pub eyes: f32,
    /// Meters from behind to the character. It comes closer where something fixed is in the way.
    #[reflect(@0.5..=50.0_f32)]
    pub distance: f32,
    /// Meters from the character to the side it is seen from behind; to the left if negative.
    #[reflect(@-5.0..=5.0_f32)]
    pub shoulder: f32,
}

impl Default for PlayerView {
    fn default() -> Self {
        Self {
            behind: false,
            eyes: 1.65,
            distance: 2.8,
            shoulder: 0.4,
        }
    }
}

/// What the mouse buttons do with the body of a Locomotion. The strike of the left one pushes the dynamic bodies ahead of it; who is hurt by it is up to the rules of each game.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct Gestures {
    /// Left button: a strike, played once, written as Locomotion.idle; empty does nothing. While it walks, only the body above the waist strikes.
    pub attack: String,
    /// Right button: a pose, as to guard or to aim, kept while the button is held, written as Locomotion.idle; empty does nothing.
    pub guard: String,
    /// Part of the strike, from 0 to 1, in which it hits.
    #[reflect(@0.0..=1.0_f32)]
    pub moment: f32,
    /// Meters ahead of the character that the strike reaches.
    #[reflect(@0.0..=20.0_f32)]
    pub reach: f32,
    /// How hard it pushes, in kilograms times meters per second: 40 takes 10 kg to 4 m/s, and 80 kg to 0.5 m/s. 0 pushes nothing.
    #[reflect(@0.0..=10000.0_f32)]
    pub push: f32,
}

impl Default for Gestures {
    fn default() -> Self {
        Self {
            attack: String::new(),
            guard: String::new(),
            moment: 0.3,
            reach: 1.6,
            push: 40.0,
        }
    }
}

impl Gestures {
    /// The clips by the names of their fields, as [`Locomotion::clips`].
    pub fn clips(&self) -> [(&'static str, &str); 2] {
        [
            ("attack", self.attack.as_str()),
            ("guard", self.guard.as_str()),
        ]
    }
}

/// Holds the entity to a bone of the Model of its parent, as a helmet or a sword: its Transform starts at the bone, in meters, and follows it. It is only seen: physics does not know where the bone is.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct Attach {
    /// The bone: Head, RightHand, LeftHand or another human bone, which has the same name in every skeleton, or the name of a joint as in the file of the model.
    pub bone: String,
}

impl Default for Attach {
    fn default() -> Self {
        Self {
            bone: "RightHand".to_owned(),
        }
    }
}

/// The point of view of a 2D scene: it looks straight at the XY plane, with
/// nothing smaller for being far. Only sprites are drawn, over one color.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct Camera2d {
    /// Meters that fit vertically in the picture.
    #[reflect(@0.1..=1000.0_f32)]
    pub height: f32,
    /// What is seen where there is no sprite, in linear RGB. It is shown as is.
    #[reflect(@0.0..=1.0_f32, @Rgb)]
    pub background: [f32; 3],
}

impl Default for Camera2d {
    fn default() -> Self {
        Self {
            height: 10.0,
            background: [0.05, 0.07, 0.12],
        }
    }
}

/// A flat image in the XY plane of the entity, in the exact colors of its file.
/// No light touches it, and it is in front of everything that is 3D.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct Sprite {
    /// Required. A `.png` file, relative to the folder of the scene file and
    /// written with `/`, such as `images/ball.png`.
    pub image: String,
    /// Meters, times the X of `Transform.scale`.
    #[reflect(@0.001..=1000.0_f32)]
    pub width: f32,
    /// Meters, times the Y of `Transform.scale`.
    #[reflect(@0.001..=1000.0_f32)]
    pub height: f32,
    /// How many frames of the same size are side by side in the image. There are
    /// at most 256 frames in all.
    #[reflect(@1.0..=256.0_f32, @Whole)]
    pub columns: f32,
    /// How many lines of frames the image has.
    #[reflect(@1.0..=256.0_f32, @Whole)]
    pub rows: f32,
    /// Which frame to show, counted from 0 at the top left, line by line.
    #[reflect(@0.0..=255.0_f32, @Whole)]
    pub frame: f32,
    /// Multiplies the image, in linear RGB. White leaves it as it is.
    #[reflect(@0.0..=1.0_f32, @Rgb)]
    pub color: [f32; 3],
    /// 0 is invisible and 1 is as solid as the image.
    #[reflect(@0.0..=1.0_f32)]
    pub opacity: f32,
    /// A larger one is in front, whatever the Z of `Transform.position`.
    #[reflect(@-1000.0..=1000.0_f32)]
    pub layer: f32,
    /// Within a layer, a larger one is in front. If equal, the one that comes
    /// later in the scene.
    #[reflect(@-1000.0..=1000.0_f32)]
    pub order: f32,
    /// Mirrors the image from left to right.
    pub flip_x: bool,
    /// Adds its light to what is behind, instead of covering it.
    pub glow: bool,
    /// Keeps the hard pixels of pixel art when it is enlarged.
    pub pixel: bool,
}

impl Default for Sprite {
    fn default() -> Self {
        Self {
            image: String::new(),
            width: 1.0,
            height: 1.0,
            columns: 1.0,
            rows: 1.0,
            frame: 0.0,
            color: [1.0; 3],
            opacity: 1.0,
            layer: 0.0,
            order: 0.0,
            flip_x: false,
            glow: false,
            pixel: false,
        }
    }
}

/// Shows one frame after another of the `Sprite` of the same entity.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteAnimation {
    /// The first frame, counted from 0.
    #[reflect(@0.0..=255.0_f32, @Whole)]
    pub first: f32,
    /// How many frames, one after another in the image.
    #[reflect(@1.0..=256.0_f32, @Whole)]
    pub count: f32,
    /// Frames per second; 0 stops it.
    #[reflect(@0.0..=60.0_f32)]
    pub fps: f32,
    /// Starts over at the end, instead of holding the last frame.
    pub repeat: bool,
}

impl Default for SpriteAnimation {
    fn default() -> Self {
        Self {
            first: 0.0,
            count: 1.0,
            fps: 12.0,
            repeat: true,
        }
    }
}

/// How 2D physics treats the entity and the 2D colliders on it and below it.
#[derive(
    Component, Reflect, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq,
)]
#[require(Transform)]
pub enum Body2d {
    /// Stays where it is: ground and walls. The same as having no `Body2d`.
    #[default]
    Fixed,
    /// Falls, is pushed and hits things. Only turns around Z.
    Dynamic,
    /// Moved by the game, like a gate: it pushes others and nothing pushes it.
    Kinematic,
}

/// A solid rectangle for 2D physics, centered at the entity.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct BoxCollider2d {
    /// Meters, times the X of `Transform.scale`.
    #[reflect(@0.001..=1000.0_f32)]
    pub width: f32,
    /// Meters, times the Y of `Transform.scale`.
    #[reflect(@0.001..=1000.0_f32)]
    pub height: f32,
    /// 0 is ice; larger values slide less.
    #[reflect(@0.0..=2.0_f32)]
    pub friction: f32,
    /// Part of the speed kept after a hit: 0 stays down and 1 comes back as high.
    /// Of two things that touch, the one that bounces more counts.
    #[reflect(@0.0..=1.0_f32)]
    pub bounce: f32,
    /// Kilograms. Only counts in a moving body.
    #[reflect(@0.01..=10000.0_f32)]
    pub mass: f32,
    /// Blocks nothing and only tells what is inside of it.
    pub sensor: bool,
}

impl Default for BoxCollider2d {
    fn default() -> Self {
        let BoxCollider {
            size: _,
            offset: _,
            friction,
            bounce,
            mass,
            sensor,
        } = BoxCollider::default();
        Self {
            width: 1.0,
            height: 1.0,
            friction,
            bounce,
            mass,
            sensor,
        }
    }
}

/// A solid disc for 2D physics, centered at the entity.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct BallCollider2d {
    /// Meters, times the larger of X and Y of `Transform.scale`.
    #[reflect(@0.001..=500.0_f32)]
    pub radius: f32,
    /// 0 is ice; larger values slide less.
    #[reflect(@0.0..=2.0_f32)]
    pub friction: f32,
    /// Part of the speed kept after a hit: 0 stays down and 1 comes back as high.
    /// Of two things that touch, the one that bounces more counts.
    #[reflect(@0.0..=1.0_f32)]
    pub bounce: f32,
    /// How soon it stops rolling: 0 never does.
    #[reflect(@0.0..=20.0_f32)]
    pub rolling: f32,
    /// Kilograms. Only counts in a moving body.
    #[reflect(@0.01..=10000.0_f32)]
    pub mass: f32,
    /// Blocks nothing and only tells what is inside of it.
    pub sensor: bool,
}

impl Default for BallCollider2d {
    fn default() -> Self {
        let BallCollider {
            radius,
            offset: _,
            friction,
            bounce,
            rolling,
            mass,
            sensor,
        } = BallCollider::default();
        Self {
            radius,
            friction,
            bounce,
            rolling,
            mass,
            sensor,
        }
    }
}

/// Holds the center of a `Body2d(Dynamic)` where it starts, so that it only
/// turns, like a seesaw or a wheel.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct Hinge2d {
    /// Degrees it can turn to each side of the rotation 0; 180 turns freely.
    #[reflect(@0.0..=180.0_f32)]
    pub limit: f32,
}

impl Default for Hinge2d {
    fn default() -> Self {
        Self { limit: 180.0 }
    }
}

/// A character that walks and jumps, seen from the side. The entity is at its
/// feet, and what is drawn is a child.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct Walker2d {
    /// Meters from the feet to the top of the head.
    #[reflect(@0.2..=10.0_f32)]
    pub height: f32,
    /// Meters around its axis.
    #[reflect(@0.05..=5.0_f32)]
    pub radius: f32,
    /// Meters per second.
    #[reflect(@0.0..=100.0_f32)]
    pub speed: f32,
    /// How many times faster it runs.
    #[reflect(@1.0..=10.0_f32)]
    pub run: f32,
    /// Meters a jump rises if the key is held; 0 does not jump.
    #[reflect(@0.0..=10.0_f32)]
    pub jump: f32,
    /// Meters of the highest step it climbs without jumping.
    #[reflect(@0.0..=2.0_f32)]
    pub step: f32,
    /// Degrees of the steepest ramp it climbs.
    #[reflect(@0.0..=89.0_f32)]
    pub slope: f32,
}

impl Default for Walker2d {
    fn default() -> Self {
        Self {
            height: 1.8,
            radius: 0.3,
            speed: 4.0,
            run: 1.6,
            jump: 1.5,
            step: 0.2,
            slope: 45.0,
        }
    }
}

/// Materials from files, for the shape or the model of the entity. Takes the place
/// of `Material` and of the materials of the model.
#[derive(Component, Reflect, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[require(Transform)]
#[serde(default, deny_unknown_fields)]
pub struct Surface {
    /// A `.material.ron` file for the whole object, relative to the folder of the
    /// scene file and written with `/`, such as `materials/bark.material.ron`. Empty
    /// keeps the materials that the model has.
    pub path: String,
    /// Other files for some parts of the model, by the name of the material that each
    /// part has in it. An empty one keeps that material.
    pub parts: BTreeMap<String, String>,
}

macro_rules! components {
    ($($name:ident),+ $(,)?) => {
        /// One component with its values.
        #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
        pub enum ComponentData {
            $($name($name),)+
        }

        /// Which component, without values. The order is the save order.
        #[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum ComponentKind {
            $($name,)+
        }

        impl ComponentKind {
            pub const ALL: &[Self] = &[$(Self::$name,)+];

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$name => stringify!($name),)+
                }
            }

            pub(crate) fn type_info(self) -> &'static TypeInfo {
                match self {
                    $(Self::$name => <$name as Typed>::type_info(),)+
                }
            }

            pub fn default_data(self) -> ComponentData {
                match self {
                    $(Self::$name => ComponentData::$name($name::default()),)+
                }
            }
        }

        impl ComponentData {
            pub fn kind(&self) -> ComponentKind {
                match self {
                    $(Self::$name(_) => ComponentKind::$name,)+
                }
            }

            /// The clips written as in [`Locomotion::named`], with the names of the
            /// fields.
            pub fn moves(&self) -> Vec<(&'static str, &str)> {
                match self {
                    Self::Locomotion(locomotion) => locomotion.clips().to_vec(),
                    Self::Gestures(gestures) => gestures.clips().to_vec(),
                    _ => Vec::new(),
                }
            }

            /// The files of clips that it plays, with the names of the fields.
            pub fn clip_files(&self) -> Vec<(&'static str, &str)> {
                match self {
                    Self::Animation(animation) if !animation.file.is_empty() => {
                        vec![("file", animation.file.as_str())]
                    }
                    _ => {
                        let clips = self.moves().into_iter();
                        let files = clips.map(|(name, text)| (name, Locomotion::named(text).0));
                        files.filter(|(_, file)| !file.is_empty()).collect()
                    }
                }
            }

            pub(crate) fn as_reflect(&self) -> &dyn PartialReflect {
                match self {
                    $(Self::$name(component) => component,)+
                }
            }

            pub(crate) fn as_reflect_mut(&mut self) -> &mut dyn PartialReflect {
                match self {
                    $(Self::$name(component) => component,)+
                }
            }

            /// Removes every component of a scene from `entity`.
            pub(crate) fn remove_all(entity: &mut EntityWorldMut) {
                $(entity.remove::<$name>();)+
            }

            pub(crate) fn insert_into(self, entity: &mut EntityWorldMut) {
                match self {
                    $(Self::$name(component) => {
                        entity.insert(component);
                    })+
                }
            }
        }
    };
}

components!(
    Transform,
    Camera,
    Sun,
    Sky,
    Fog,
    PointLight,
    SpotLight,
    LightVolume,
    ReflectionProbe,
    Shape,
    Material,
    Model,
    Body,
    BoxCollider,
    BallCollider,
    MeshCollider,
    Walker,
    Animation,
    CylinderCollider,
    Camera2d,
    Sprite,
    SpriteAnimation,
    Body2d,
    BoxCollider2d,
    BallCollider2d,
    Hinge2d,
    Walker2d,
    Surface,
    Locomotion,
    Attach,
    PlayerView,
    Gestures,
);

impl fmt::Display for ComponentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::ron_options;

    #[test]
    fn defaults_match_the_renderer() {
        let camera = render::Camera::default();
        let ours = Camera::default();
        assert_eq!(ours.fov_y.to_radians(), camera.fov_y);
        assert_eq!(ours.near, camera.near);
        assert_eq!(ours.exposure, camera.exposure);
        assert_eq!(ours.bloom, render::Effects::default().bloom);

        let sun = render::Sun::default();
        assert_eq!(Sun::default().direction, sun.direction.to_array());
        assert_eq!(Sun::default().color, sun.color.to_array());
        assert_eq!(Sun::default().shadow_distance, sun.shadow_distance);

        let sky = render::Sky::default();
        assert_eq!(Sky::default().zenith, sky.zenith.to_array());
        assert_eq!(Sky::default().horizon, sky.horizon.to_array());
        assert_eq!(Sky::default().ground, sky.ground.to_array());

        let material = render::Material::default();
        assert_eq!(Material::default().color, material.color.to_array());
        assert_eq!(Material::default().roughness, material.roughness);
        assert_eq!(Material::default().grid, material.grid);
        assert_eq!(Material::default().metallic, material.metallic);
        assert_eq!(Material::default().emissive, material.emissive.to_array());
    }

    #[test]
    fn matrix_rolls_then_pitches_then_yaws() {
        let transform = Transform {
            position: [1.0, 2.0, 3.0],
            rotation: [30.0, 40.0, 50.0],
            scale: [2.0, 3.0, 4.0],
        };
        let expected = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0))
            * Mat4::from_rotation_y(40_f32.to_radians())
            * Mat4::from_rotation_x(30_f32.to_radians())
            * Mat4::from_rotation_z(50_f32.to_radians())
            * Mat4::from_scale(Vec3::new(2.0, 3.0, 4.0));
        assert!(transform.matrix().abs_diff_eq(expected, 1e-5));
    }

    #[test]
    fn component_data_round_trips_through_ron() {
        let options = ron_options();
        let changed = [
            ComponentData::Transform(Transform {
                position: [-0.0, 0.1, 1e-7],
                rotation: [-15.387351, 26.565052, 0.0],
                scale: [16777216.0, 1.0, 1.0],
            }),
            ComponentData::Shape(Shape::Plane),
            ComponentData::Material(Material {
                grid: true,
                ..Material::default()
            }),
        ];
        let defaults = ComponentKind::ALL.iter().map(|kind| kind.default_data());
        for data in defaults.chain(changed) {
            let text = options.to_string(&data).unwrap();
            assert!(text.starts_with(data.kind().name()), "{text}");
            assert!(!text.contains("(("), "{text}");
            let back: ComponentData = options.from_str(&text).unwrap();
            assert_eq!(options.to_string(&back).unwrap(), text);
            assert_eq!(back, data);
        }
    }

    #[test]
    fn a_clip_of_a_locomotion_is_in_the_model_or_in_a_file() {
        for (text, expected) in [
            ("", ("", "")),
            ("Walk", ("", "Walk")),
            ("moves/walk.clip", ("moves/walk.clip", "")),
            ("Pack.CLIP#Walk.001", ("Pack.CLIP", "Walk.001")),
            ("á.clip#Ação#2", ("á.clip", "Ação#2")),
        ] {
            assert_eq!(Locomotion::named(text), expected, "{text}");
        }
    }

    #[test]
    fn remove_all_leaves_no_component_of_a_scene() {
        let mut world = bevy_ecs::world::World::new();
        let mut entity = world.spawn_empty();
        for kind in ComponentKind::ALL {
            kind.default_data().insert_into(&mut entity);
        }
        ComponentData::remove_all(&mut entity);
        assert_eq!(entity.archetype().component_count(), 0);
    }

    #[test]
    fn omitted_fields_take_defaults_and_unknown_ones_fail() {
        let options = ron_options();
        let data: ComponentData = options.from_str("Material(roughness: 0.2)").unwrap();
        let expected = Material {
            roughness: 0.2,
            ..Material::default()
        };
        assert_eq!(data, ComponentData::Material(expected));
        assert!(
            options
                .from_str::<ComponentData>("Material(colour: (1, 1, 1))")
                .is_err()
        );
    }
}
