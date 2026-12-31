//! Which node of a skeleton is which bone of a human.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::Node;
use crate::error::{AssetError, Fail, malformed, short};
use crate::source::read_file;

/// A map written by hand is small.
const MAX_MAP: u64 = 1 << 20;

macro_rules! human_bones {
    ($($bone:ident),* $(,)?) => {
        /// Left and right are those of the person, not of who looks at it.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum HumanBone { $($bone),* }

        impl HumanBone {
            pub const ALL: &[Self] = &[$(Self::$bone),*];

            /// As written in a map of bones.
            pub fn name(self) -> &'static str {
                match self { $(Self::$bone => stringify!($bone)),* }
            }
        }
    };
}

human_bones! {
    Hips, Spine, Chest, UpperChest, Neck, Head,
    LeftShoulder, LeftUpperArm, LeftLowerArm, LeftHand,
    RightShoulder, RightUpperArm, RightLowerArm, RightHand,
    LeftUpperLeg, LeftLowerLeg, LeftFoot, LeftToes,
    RightUpperLeg, RightLowerLeg, RightFoot, RightToes,
    LeftThumb1, LeftThumb2, LeftThumb3,
    LeftIndex1, LeftIndex2, LeftIndex3,
    LeftMiddle1, LeftMiddle2, LeftMiddle3,
    LeftRing1, LeftRing2, LeftRing3,
    LeftLittle1, LeftLittle2, LeftLittle3,
    RightThumb1, RightThumb2, RightThumb3,
    RightIndex1, RightIndex2, RightIndex3,
    RightMiddle1, RightMiddle2, RightMiddle3,
    RightRing1, RightRing2, RightRing3,
    RightLittle1, RightLittle2, RightLittle3,
}

use HumanBone as B;

/// Each limb of the body, from the trunk out: left, then right.
pub(crate) const LIMBS: [[B; 3]; 4] = [
    [B::LeftUpperArm, B::LeftLowerArm, B::LeftHand],
    [B::RightUpperArm, B::RightLowerArm, B::RightHand],
    [B::LeftUpperLeg, B::LeftLowerLeg, B::LeftFoot],
    [B::RightUpperLeg, B::RightLowerLeg, B::RightFoot],
];

impl HumanBone {
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|bone| bone.name() == name)
    }

    /// Without it, a clip cannot go from a skeleton to another.
    pub fn is_essential(self) -> bool {
        self == Self::Hips || LIMBS.iter().flatten().any(|&bone| bone == self)
    }

    /// The fingers and the ends, which many skeletons do not have.
    pub fn is_detail(self) -> bool {
        self >= Self::LeftThumb1 || matches!(self, Self::LeftToes | Self::RightToes | Self::Chest)
    }

    fn sided(self, right: bool) -> Self {
        // The names of both sides only differ in it.
        let other = self.name().replacen("Left", "Right", 1);
        match Self::from_name(&other) {
            Some(other) if right => other,
            _ => self,
        }
    }
}

/// How many nodes with the name of the same bone are looked at.
const MAX_NAMESAKES: usize = 8;

/// The nodes that are bones of a human.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bones(BTreeMap<HumanBone, usize>);

impl Bones {
    pub fn get(&self, bone: HumanBone) -> Option<usize> {
        self.0.get(&bone).copied()
    }

    /// In the order of [`HumanBone::ALL`].
    pub fn iter(&self) -> impl Iterator<Item = (HumanBone, usize)> + '_ {
        self.0.iter().map(|(&bone, &node)| (bone, node))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The bones without a node, in the order of [`HumanBone::ALL`].
    pub fn missing(&self) -> Vec<HumanBone> {
        let all = HumanBone::ALL.iter().copied();
        all.filter(|bone| !self.0.contains_key(bone)).collect()
    }

    /// By the names, as Blender, Unreal, Mixamo and others write them, and by
    /// what is attached to what.
    pub fn recognize(nodes: &[Node]) -> Self {
        let tree = Tree::new(nodes);
        let mut named: BTreeMap<B, Vec<usize>> = BTreeMap::new();
        let mut spine = vec![false; nodes.len()];
        for (index, node) in nodes.iter().enumerate() {
            match part_of(&node.name) {
                Some(Part::Bone(bone)) => {
                    let nodes = named.entry(bone).or_default();
                    if nodes.len() < MAX_NAMESAKES {
                        nodes.push(index);
                    }
                }
                Some(Part::Spine) => spine[index] = true,
                None => {}
            }
        }

        // The first of each name is the closest to the root, but a mesh may be
        // called `Head` too: the hips are the ones that hold the most, and the
        // others are below them.
        let held = |hips: usize| {
            let below = |node: &usize| tree.is_below(*node, hips);
            named
                .values()
                .filter(|nodes| nodes.iter().any(below))
                .count()
        };
        let all_hips = named.get(&B::Hips).into_iter().flatten().copied();
        let hips = all_hips.rev().max_by_key(|&hips| held(hips));
        let mut found: BTreeMap<B, usize> = BTreeMap::new();
        for (&bone, nodes) in &named {
            let below = |node: &&usize| hips.is_some_and(|hips| tree.is_below(**node, hips));
            let node = match hips {
                Some(hips) if bone == B::Hips => Some(hips),
                _ => nodes.iter().find(below).or(nodes.first()).copied(),
            };
            found.extend(node.map(|node| (bone, node)));
        }

        // A limb whose name is not known, between two that are.
        for [upper, lower, end] in LIMBS {
            let [top, middle, bottom] = [upper, lower, end].map(|bone| found.get(&bone).copied());
            let guess = match (top, middle, bottom) {
                (Some(above), None, Some(below)) => tree.only_between(above, below),
                _ => None,
            };
            if let Some(node) = guess {
                found.insert(lower, node);
            }
            if let (None, Some(lower)) = (top, middle)
                && let Some(above) = nodes[lower].parent
                && part_of(&nodes[above].name).is_none()
                && !is_extra(&nodes[above].name)
            {
                found.insert(upper, above);
            }
        }
        let legs = (found.get(&B::LeftUpperLeg), found.get(&B::RightUpperLeg));
        if let (Some(&left), Some(&right)) = legs
            && !found.contains_key(&B::Hips)
            && let Some(both) = tree.common(left, right)
        {
            found.insert(B::Hips, both);
        }
        // What is not below the hips is the bone of something else.
        if let Some(&hips) = found.get(&B::Hips) {
            found.retain(|_, &mut node| node == hips || tree.is_below(node, hips));
        }
        // Nor is a forearm that no arm holds.
        for [upper, lower, end] in LIMBS {
            for (above, below) in [(upper, lower), (lower, end)] {
                if let (Some(&above), Some(&node)) = (found.get(&above), found.get(&below))
                    && !tree.is_below(node, above)
                {
                    found.remove(&below);
                }
            }
        }

        // The spine is whatever goes from the hips to the neck or the arms.
        let top = [B::Neck, B::Head]
            .iter()
            .find_map(|bone| found.get(bone).copied());
        let top = top.or_else(|| {
            let arm = |shoulder, arm| found.get(&shoulder).or(found.get(&arm)).copied();
            tree.common(
                arm(B::LeftShoulder, B::LeftUpperArm)?,
                arm(B::RightShoulder, B::RightUpperArm)?,
            )
        });
        if let (Some(&hips), Some(top)) = (found.get(&B::Hips), top) {
            let mut chain: Vec<usize> = tree
                .up(top)
                .take_while(|&node| node != hips)
                .filter(|&node| node != top || spine[node])
                .filter(|&node| spine[node] || part_of(&nodes[node].name).is_none())
                .collect();
            chain.reverse();
            match chain[..] {
                [] => {}
                [only] => {
                    found.insert(B::UpperChest, only);
                }
                [first, ref middle @ .., last] => {
                    found.insert(B::Spine, first);
                    if let Some(&chest) = middle.get(middle.len() / 2) {
                        found.insert(B::Chest, chest);
                    }
                    found.insert(B::UpperChest, last);
                }
            }
        }
        // An unnamed finger tip or a repeated name cannot be two bones.
        let mut taken = HashMap::new();
        found.retain(|&bone, &mut node| *taken.entry(node).or_insert(bone) == bone);
        Self(found)
    }

    /// Changes what a map says and keeps the rest: names of [`HumanBone`] to
    /// names of nodes. An empty name leaves the bone out.
    pub(crate) fn correct(
        &mut self,
        map: &BTreeMap<String, String>,
        nodes: &[Node],
    ) -> Result<(), Fail> {
        for (bone, name) in map {
            let known = HumanBone::from_name(bone).ok_or_else(|| {
                let all: Vec<_> = HumanBone::ALL.iter().map(|bone| bone.name()).collect();
                malformed(format!(
                    "`{}` is not a bone. Use one of {}",
                    short(bone),
                    all.join(", ")
                ))
            })?;
            if name.is_empty() {
                self.0.remove(&known);
                continue;
            }
            let mut named = (0..).zip(nodes).filter(|(_, node)| node.name == *name);
            let Some((node, _)) = named.next() else {
                return Err(malformed(format!(
                    "{bone} is given to `{}`, which the skeleton does not have",
                    short(name)
                )));
            };
            if named.next().is_some() {
                return Err(malformed(format!(
                    "{bone} is given to `{}`, a name that several nodes have",
                    short(name)
                )));
            }
            // The guess that used it was wrong.
            self.0.retain(|_, &mut other| other != node);
            self.0.insert(known, node);
        }
        Ok(())
    }

    /// The ones of a `.clip`. Those that a newer version may have are left out.
    pub(crate) fn written(map: &BTreeMap<String, usize>) -> Self {
        let bones = map
            .iter()
            .filter_map(|(bone, &node)| Some((HumanBone::from_name(bone)?, node)));
        Self(bones.collect())
    }
}

/// Where the map of the bones of `file` goes: beside it, as `hero.glb.bones`.
pub fn bones_path(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".bones");
    name.into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BoneMap {
    version: u32,
    bones: BTreeMap<String, String>,
}

/// The bones of the skeleton of `file`: the recognized ones, corrected by the
/// map beside it, if there is one (see [`bones_path`]).
pub fn load_bones(file: &Path, nodes: &[Node]) -> Result<Bones, AssetError> {
    let mut bones = Bones::recognize(nodes);
    correct_from(file, nodes, &mut bones)?;
    Ok(bones)
}

pub(crate) fn correct_from(
    file: &Path,
    nodes: &[Node],
    bones: &mut Bones,
) -> Result<(), AssetError> {
    let path = bones_path(file);
    let bad = |reason: String| AssetError::BadBones {
        file: path.display().to_string(),
        reason: short(&reason),
    };
    let bytes = match read_file(&path, MAX_MAP) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(bad(error.to_string())),
    };
    let map: BoneMap = ron::de::from_bytes(&bytes).map_err(|error| bad(error.to_string()))?;
    if map.version != 1 {
        return Err(bad(format!("version {} is not known; use 1", map.version)));
    }
    bones.correct(&map.bones, nodes).map_err(|fail| match fail {
        Fail::Malformed(reason) | Fail::Unsupported(reason) | Fail::Image(reason) => bad(reason),
        Fail::Read(_, error) => bad(error.to_string()),
    })
}

/// Questions about what is attached to what.
struct Tree<'a>(&'a [Node]);

impl<'a> Tree<'a> {
    fn new(nodes: &'a [Node]) -> Self {
        Self(nodes)
    }

    /// The node and all above it.
    fn up(&self, node: usize) -> impl Iterator<Item = usize> + use<'a> {
        let nodes = self.0;
        std::iter::successors(Some(node), move |&node| nodes[node].parent)
    }

    fn is_below(&self, node: usize, above: usize) -> bool {
        node != above && self.up(node).any(|node| node == above)
    }

    fn common(&self, a: usize, b: usize) -> Option<usize> {
        self.up(a).find(|&node| node == b || self.is_below(b, node))
    }

    fn only_between(&self, above: usize, below: usize) -> Option<usize> {
        if !self.is_below(below, above) {
            return None;
        }
        let mut between = self.up(below).skip(1).take_while(|&node| node != above);
        let only = between.next()?;
        between.next().is_none().then_some(only)
    }
}

#[derive(Debug, PartialEq)]
enum Part {
    Bone(HumanBone),
    /// Which one depends on how many there are.
    Spine,
}

/// The name in lowercase words, without what tools put before it:
/// `mixamorig:LeftUpLeg` is `left up leg`, `DEF-f_index.01.L` is `f index 01 l`.
fn words(name: &str) -> Vec<String> {
    let name = name.rsplit([':', '|']).next().unwrap_or_default();
    let mut words: Vec<String> = Vec::new();
    let mut last = ' ';
    for letter in name.chars() {
        let new = !letter.is_alphanumeric()
            || (letter.is_uppercase() && last.is_lowercase())
            || (letter.is_numeric() != last.is_numeric());
        if new || words.is_empty() {
            words.push(String::new());
        }
        if letter.is_alphanumeric()
            && let Some(word) = words.last_mut()
        {
            word.extend(letter.to_lowercase());
        }
        last = letter;
    }
    words.retain(|word| !word.is_empty());
    // `Bip01 L Thigh`, `mixamorig1_Hips`.
    let prefixes = ["def", "bip", "mixamorig", "j", "b", "bone", "jnt"];
    while words.len() > 1 && prefixes.contains(&words[0].as_str()) {
        words.remove(0);
        if words.len() > 1 && words[0].chars().all(char::is_numeric) {
            words.remove(0);
        }
    }
    words
}

/// Bones that follow others, or that only exist to animate.
fn is_extra(name: &str) -> bool {
    const EXTRA: &[&str] = &[
        "twist",
        "roll",
        "ik",
        "fk",
        "pole",
        "target",
        "end",
        "leaf",
        "tip",
        "nub",
        "helper",
        "mch",
        "org",
        "ctrl",
        "control",
        "socket",
        "metacarpal",
        "palm",
        "eye",
        "jaw",
        "root",
        "armature",
    ];
    words(name)
        .iter()
        .any(|word| EXTRA.contains(&word.as_str()))
}

fn part_of(name: &str) -> Option<Part> {
    if is_extra(name) {
        return None;
    }
    let mut words = words(name);
    let mut right = None;
    words.retain(|word| {
        let side = match word.as_str() {
            "l" | "left" => false,
            "r" | "right" => true,
            _ => return true,
        };
        right = Some(side);
        false
    });
    let number: Option<u32> = words.iter().rev().find_map(|word| word.parse().ok());
    words.retain(|word| !word.chars().all(char::is_numeric));
    let mut text = words.concat();
    // `leftarm`, all in lowercase.
    if right.is_none() {
        for (side, start) in [(false, "left"), (true, "right")] {
            if let Some(rest) = text.strip_prefix(start) {
                (right, text) = (Some(side), rest.to_owned());
                break;
            }
        }
    }

    if right.is_none() {
        return Some(match text.as_str() {
            "hips" | "hip" | "pelvis" => Part::Bone(B::Hips),
            "spine" | "chest" | "upperchest" | "torso" | "abdomen" => Part::Spine,
            "neck" => Part::Bone(B::Neck),
            "head" => Part::Bone(B::Head),
            _ => return None,
        });
    }
    let bone = match text.as_str() {
        "shoulder" | "clavicle" | "collar" | "collarbone" => B::LeftShoulder,
        "upperarm" | "uparm" | "arm" => B::LeftUpperArm,
        "forearm" | "lowerarm" | "elbow" => B::LeftLowerArm,
        "hand" | "wrist" => B::LeftHand,
        "thigh" | "upleg" | "upperleg" | "hip" => B::LeftUpperLeg,
        "calf" | "shin" | "leg" | "lowerleg" | "knee" => B::LeftLowerLeg,
        "foot" | "ankle" => B::LeftFoot,
        "toe" | "toes" | "toebase" | "ball" => B::LeftToes,
        _ => {
            let finger = text.strip_prefix("hand").unwrap_or(&text);
            let finger = finger.strip_prefix('f').unwrap_or(finger);
            let finger = finger.strip_prefix("inger").unwrap_or(finger);
            let first = match finger {
                "thumb" => B::LeftThumb1,
                "index" => B::LeftIndex1,
                "middle" | "mid" => B::LeftMiddle1,
                "ring" => B::LeftRing1,
                "pinky" | "little" => B::LeftLittle1,
                _ => return None,
            };
            let number = number.filter(|number| (1..=3).contains(number))?;
            B::ALL[first as usize + number as usize - 1]
        }
    };
    Some(Part::Bone(bone.sided(right == Some(true))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn is(name: &str, bone: HumanBone) {
        assert_eq!(part_of(name), Some(Part::Bone(bone)), "{name}");
    }

    #[test]
    fn names_of_several_tools_are_known() {
        for (blender, unreal, mixamo, bone) in [
            ("DEF-hips", "pelvis", "mixamorig:Hips", B::Hips),
            ("DEF-head", "Head", "mixamorig:Head", B::Head),
            (
                "DEF-shoulder.L",
                "clavicle_l",
                "mixamorig:LeftShoulder",
                B::LeftShoulder,
            ),
            (
                "DEF-upper_arm.L",
                "upperarm_l",
                "mixamorig:LeftArm",
                B::LeftUpperArm,
            ),
            (
                "DEF-forearm.R",
                "lowerarm_r",
                "mixamorig:RightForeArm",
                B::RightLowerArm,
            ),
            (
                "DEF-thigh.R",
                "thigh_r",
                "mixamorig:RightUpLeg",
                B::RightUpperLeg,
            ),
            (
                "DEF-shin.L",
                "calf_l",
                "mixamorig1:LeftLeg",
                B::LeftLowerLeg,
            ),
            (
                "DEF-toe.R",
                "ball_r",
                "mixamorig:RightToeBase",
                B::RightToes,
            ),
            (
                "DEF-f_index.02.L",
                "index_02_l",
                "mixamorig:LeftHandIndex2",
                B::LeftIndex2,
            ),
            (
                "DEF-f_pinky.03.R",
                "pinky_03_r",
                "mixamorig_RightHandPinky3",
                B::RightLittle3,
            ),
        ] {
            is(blender, bone);
            is(unreal, bone);
            is(mixamo, bone);
        }
        is("Bip01 L Thigh", B::LeftUpperLeg);
        is("leftarm", B::LeftUpperArm);
        for other in [
            "index_04_leaf_l",
            "upperarm_twist_01_l",
            "mixamorig:LeftHandIndex4",
            "mixamorig:HeadTop_End",
            "ball_leaf_l",
            "root",
            "Armature",
            "sword",
            "",
        ] {
            assert_eq!(part_of(other), None, "{other}");
        }
    }

    fn skeleton(names: &[(&str, Option<usize>)]) -> Vec<Node> {
        let node = |&(name, parent): &(&str, Option<usize>)| Node {
            name: name.to_owned(),
            parent,
            rest: crate::Placement::IDENTITY,
        };
        names.iter().map(node).collect()
    }

    #[test]
    fn the_hierarchy_tells_what_the_names_do_not() {
        let nodes = skeleton(&[
            ("root", None),
            ("Center", Some(0)),
            ("thigh_l", Some(1)),
            ("thigh_r", Some(1)),
            ("spine_a", Some(1)),
            ("body", Some(4)),
            ("neck", Some(5)),
            ("neck_2", Some(6)),
            ("upperarm_l", Some(5)),
            ("Joint7", Some(8)),
            ("hand_l", Some(9)),
            ("calf_l", Some(0)),
        ]);
        let bones = Bones::recognize(&nodes);
        let get = |bone| bones.get(bone);
        assert_eq!(get(B::Hips), Some(1), "holds both legs");
        assert_eq!(get(B::LeftLowerArm), Some(9), "between arm and hand");
        assert_eq!((get(B::Spine), get(B::UpperChest)), (Some(4), Some(5)));
        assert_eq!(get(B::Neck), Some(6), "the first one");
        assert_eq!(get(B::LeftLowerLeg), None, "is not below the thigh");
        assert!(bones.missing().contains(&B::RightHand));
    }

    #[test]
    fn a_map_corrects_the_guesses() {
        let nodes = skeleton(&[("hips", None), ("head", Some(0)), ("skull", Some(1))]);
        let mut bones = Bones::recognize(&nodes);
        let map = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            let pairs = pairs.iter().map(|&(a, b)| (a.to_owned(), b.to_owned()));
            pairs.collect()
        };
        let changed = bones.correct(&map(&[("Head", "skull"), ("Neck", "head")]), &nodes);
        assert!(changed.is_ok());
        assert_eq!((bones.get(B::Head), bones.get(B::Neck)), (Some(2), Some(1)));
        assert!(bones.correct(&map(&[("Neck", "")]), &nodes).is_ok());
        assert_eq!(bones.get(B::Neck), None);
        assert!(bones.correct(&map(&[("Tail", "head")]), &nodes).is_err());
        assert!(bones.correct(&map(&[("Head", "tail")]), &nodes).is_err());
    }
}
