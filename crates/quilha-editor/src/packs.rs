//! The packs of animations that the editor offers. Each is a single `.clip`
//! file, made with `quilha import pack.glb --together <id>` from what its author
//! gives away, and signed as the updates are.

/// Where the packs and what a person imports go, in the folder of the project.
pub const FOLDER: &str = "characters";
/// Of the release that has the packs, which is apart from those of the program.
pub const RELEASE: &str = "packs-1";
/// Whether that release exists. Until then, the button only tells so.
pub const PUBLISHED: bool = false;

#[derive(Debug, PartialEq, Eq)]
pub struct Pack {
    /// Also the name of its file.
    pub id: &'static str,
    pub name: &'static str,
    pub author: &'static str,
    pub license: &'static str,
    /// How many animations it has.
    pub clips: usize,
}

pub const PACKS: [Pack; 2] = [
    Pack {
        id: "quaternius-1",
        name: "Universal Animation Library",
        author: "Quaternius",
        license: "CC0",
        clips: 46,
    },
    Pack {
        id: "quaternius-2",
        name: "Universal Animation Library 2",
        author: "Quaternius",
        license: "CC0",
        clips: 43,
    },
];

impl Pack {
    pub fn by_id(id: &str) -> Option<&'static Self> {
        PACKS.iter().find(|pack| pack.id == id)
    }

    pub fn file(&self) -> String {
        format!("{}.clip", self.id)
    }

    /// Where it is in a project that has it.
    pub fn place(&self) -> String {
        format!("{FOLDER}/{}", self.file())
    }
}

/// The field of a `Locomotion` that a clip is for, by its name. `None` if the
/// name does not tell.
pub fn move_of(clip: &str) -> Option<&'static str> {
    let clip = clip.to_lowercase();
    let has = |word: &str| clip.contains(word);
    if has("land") {
        // Between the two, and neither.
        None
    } else if has("fall") || (has("jump") && has("loop")) {
        Some("fall")
    } else if has("jump") {
        Some("jump")
    } else if has("run") || has("sprint") || has("jog") {
        Some("run")
    } else if has("walk") {
        Some("walk")
    } else if has("idle") {
        Some("idle")
    } else {
        None
    }
}

/// The same for `Gestures`, for a clip that [`move_of`] does not tell.
pub fn gesture_of(clip: &str) -> Option<&'static str> {
    let clip = clip.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| clip.contains(word));
    if has(&["block", "guard", "aim"]) {
        Some("guard")
    } else if has(&[
        "attack", "punch", "melee", "hook", "kick", "slash", "strike", "shoot", "sword",
    ]) {
        Some("attack")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_tells_what_a_clip_is_for() {
        for (clip, expected) in [
            ("Idle_Loop", Some("idle")),
            ("Walk_Loop", Some("walk")),
            ("Jog_Fwd_Loop", Some("run")),
            ("Sprint_Loop", Some("run")),
            ("Jump_Start", Some("jump")),
            ("Jump_Loop", Some("fall")),
            ("Jump_Land", None),
            ("Falling Idle", Some("fall")),
            ("Sword_Attack", None),
        ] {
            assert_eq!(move_of(clip), expected, "{clip}");
        }
        for (clip, expected) in [
            ("Sword_Attack", Some("attack")),
            ("Punch_Jab", Some("attack")),
            ("Sword_Regular_A", Some("attack")),
            ("Sword_Block", Some("guard")),
            ("Pistol_Aim_Neutral", Some("guard")),
            ("Dance_Loop", None),
        ] {
            assert_eq!(
                (move_of(clip), gesture_of(clip)),
                (None, expected),
                "{clip}"
            );
        }
    }

    #[test]
    fn packs_have_names_that_fit_in_addresses() {
        for pack in &PACKS {
            assert_eq!(Pack::by_id(pack.id), Some(pack));
            let plain = |byte: u8| byte.is_ascii_lowercase() || b"-0123456789".contains(&byte);
            assert!(pack.id.bytes().all(plain), "{}", pack.id);
        }
    }
}
