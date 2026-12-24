//! An entity as written in a scene, and the rules of its id.

use std::collections::HashSet;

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
    let base = slug(name);
    let taken: HashSet<&str> = taken.iter().map(|entity| entity.id.as_str()).collect();
    let mut id = base.clone();
    let mut number = 1;
    while taken.contains(id.as_str()) {
        number += 1;
        id = format!("{base}-{number}");
    }
    id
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
    }
}
