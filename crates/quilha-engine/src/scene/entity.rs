//! An entity as written in a scene, and the rules of its id.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::{ComponentData, ComponentKind};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct EntityRecord {
    /// Readable and immutable: renaming changes only `name`.
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Sorted by kind, at most one of each.
    pub components: Vec<ComponentData>,
}

impl EntityRecord {
    pub fn component(&self, kind: ComponentKind) -> Option<&ComponentData> {
        self.components.iter().find(|data| data.kind() == kind)
    }
}

/// The most characters of an id or of a name.
pub(crate) const MAX_NAME: usize = 200;

/// Lowercase letters and digits in groups separated by single hyphens.
pub(crate) fn is_valid_id(id: &str) -> bool {
    id.split('-').all(|group| {
        !group.is_empty()
            && group
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    })
}

/// The valid id closest to `name`, with Portuguese accents folded.
pub(crate) fn slug(name: &str) -> String {
    let folded: String = name
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        })
        .collect();
    let slug = folded
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|group| !group.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() {
        "entity".to_owned()
    } else {
        slug
    }
}

/// An id from `name` that no entity in `taken` uses.
pub(crate) fn new_id(name: &str, taken: &[EntityRecord]) -> String {
    let taken: HashSet<&str> = taken.iter().map(|entity| entity.id.as_str()).collect();
    free_id(&slug(name), |id| taken.contains(id), &mut 1)
}

/// `base`, or the first of `base-2`, `base-3`... that is not taken, from the
/// `number` on. Leaves there where it stopped, to go on from it.
fn free_id(base: &str, is_taken: impl Fn(&str) -> bool, number: &mut usize) -> String {
    loop {
        let suffix = match *number {
            1 => String::new(),
            number => format!("-{number}"),
        };
        // A slug has only ASCII.
        let room = base.len().min(MAX_NAME - suffix.len());
        let id = format!("{}{suffix}", base[..room].trim_end_matches('-'));
        if !is_taken(&id) {
            return id;
        }
        *number += 1;
    }
}

/// Gives ids to many entities, as [`new_id`] to each, without going through all
/// that are taken every time.
pub(crate) struct Ids {
    taken: HashSet<String>,
    /// The last number tried for each slug.
    numbers: HashMap<String, usize>,
}

impl Ids {
    pub fn new(taken: &[EntityRecord]) -> Self {
        Self {
            taken: taken.iter().map(|entity| entity.id.clone()).collect(),
            numbers: HashMap::new(),
        }
    }

    pub fn take(&mut self, id: String) {
        self.taken.insert(id);
    }

    pub fn next(&mut self, name: &str) -> String {
        let base = slug(name);
        let mut number = self.numbers.get(&base).copied().unwrap_or(1);
        let id = free_id(&base, |id| self.taken.contains(id), &mut number);
        self.numbers.insert(base, number);
        self.take(id.clone());
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entity(id: &str) -> EntityRecord {
        EntityRecord {
            id: id.to_owned(),
            name: id.to_owned(),
            parent: None,
            components: Vec::new(),
        }
    }

    #[test]
    fn valid_ids() {
        for id in ["a", "lamp-2", "red-sphere", "42"] {
            assert!(is_valid_id(id), "{id}");
        }
        for id in ["", "-a", "a-", "a--b", "Lamp", "red lamp", "a_b", "maçã"] {
            assert!(!is_valid_id(id), "{id}");
        }
    }

    #[test]
    fn slugs_fold_accents_and_join_other_runs() {
        let cases = [
            ("Red Lamp", "red-lamp"),
            ("  Maçã do Chão!! ", "maca-do-chao"),
            ("ÁÉÍÓÚ Ñ ü", "aeiou-n-u"),
            ("a__b--c", "a-b-c"),
            ("***", "entity"),
            ("", "entity"),
        ];
        for (name, expected) in cases {
            assert_eq!(slug(name), expected, "{name:?}");
            assert!(is_valid_id(&slug(name)));
        }
    }

    #[test]
    fn new_ids_skip_the_taken_ones() {
        assert_eq!(new_id("Lamp", &[]), "lamp");
        let taken = [entity("lamp"), entity("lamp-2")];
        assert_eq!(new_id("Lamp", &taken), "lamp-3");

        let mut ids = Ids::new(&taken);
        ids.take("lamp-4".to_owned());
        let names = ["Lamp", "Lamp", "Lamp 5", "Lamp", "Door"];
        assert_eq!(
            names.map(|name| ids.next(name)),
            ["lamp-3", "lamp-5", "lamp-5-2", "lamp-6", "door"]
        );
    }

    #[test]
    fn new_ids_of_long_names_still_fit() {
        let name = "x".repeat(MAX_NAME);
        assert_eq!(new_id(&name, &[]), name);
        let second = new_id(&name, &[entity(&name)]);
        assert_eq!(second.len(), MAX_NAME);
        assert!(second.ends_with("x-2"));
        // Each of these letters becomes two, and a cut may fall on a hyphen.
        for name in ["İ".repeat(MAX_NAME), "ab ".repeat(MAX_NAME)] {
            let first = new_id(&name, &[]);
            for id in [new_id(&name, &[entity(&first)]), first] {
                assert!(is_valid_id(&id) && id.len() <= MAX_NAME, "{id}");
            }
        }
    }
}
