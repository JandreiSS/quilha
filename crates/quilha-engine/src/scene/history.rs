//! What Undo and Redo keep: how to get back each list of entities, without
//! copying what stayed the same.

use std::collections::HashMap;
use std::mem;
use std::ops::Range;
use std::sync::Arc;

use super::schema::texts;
use super::{ComponentData, EntityRecord};

pub(super) const MAX_STEPS: usize = 100;
/// A hundred copies of the largest things a scene may have would take gigabytes.
const MAX_BYTES: usize = 64 << 20;

/// Where two lists differ. What is before `start` and after each end is equal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Change {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
}

impl Change {
    pub fn between(old: &[EntityRecord], new: &[EntityRecord]) -> Self {
        let same = |(old, new): &(&EntityRecord, &EntityRecord)| old == new;
        let start = old.iter().zip(new).take_while(same).count();
        let after = old[start..]
            .iter()
            .rev()
            .zip(new[start..].iter().rev())
            .take_while(same)
            .count();
        Self {
            start,
            old_end: old.len() - after,
            new_end: new.len() - after,
        }
    }

    pub fn is_empty(self) -> bool {
        self.start == self.old_end && self.start == self.new_end
    }

    pub fn before(self) -> Range<usize> {
        self.start..self.old_end
    }

    pub fn after(self) -> Range<usize> {
        self.start..self.new_end
    }

    /// The entities of `new` that `old` does not have as they are, by their
    /// place. One that only moved is not among them.
    pub fn edited(self, old: &[EntityRecord], new: &[EntityRecord]) -> Vec<usize> {
        let before: HashMap<&str, &EntityRecord> = old[self.before()]
            .iter()
            .map(|entity| (entity.id.as_str(), entity))
            .collect();
        self.after()
            .filter(|&at| before.get(new[at].id.as_str()) != Some(&&new[at]))
            .collect()
    }

    pub fn reversed(self) -> Self {
        Self {
            start: self.start,
            old_end: self.new_end,
            new_end: self.old_end,
        }
    }
}

/// How to turn a list into the one from before, or after, an edit.
#[derive(Debug, PartialEq)]
pub(super) struct Step {
    /// What `pieces` take the place of.
    replaced: Range<usize>,
    pieces: Vec<Piece>,
    bytes: usize,
}

#[derive(Debug, PartialEq)]
enum Piece {
    /// Entities that the list still has, by their place in it.
    Kept(Range<usize>),
    Lost(EntityRecord),
}

impl Step {
    /// From the list `from` to `to`, which differ by `change`.
    pub fn new(from: &[EntityRecord], to: &[EntityRecord], change: Change) -> Self {
        let replaced = change.before();
        let places: HashMap<&str, usize> = replaced
            .clone()
            .map(|index| (from[index].id.as_str(), index))
            .collect();
        let mut pieces = Vec::new();
        let mut bytes = 0;
        for entity in &to[change.after()] {
            let place = places.get(entity.id.as_str()).copied();
            match (place.filter(|&at| from[at] == *entity), pieces.last_mut()) {
                (Some(at), Some(Piece::Kept(run))) if run.end == at => run.end += 1,
                (Some(at), _) => pieces.push(Piece::Kept(at..at + 1)),
                (None, _) => {
                    bytes += size(entity);
                    pieces.push(Piece::Lost(entity.clone()));
                }
            }
        }
        pieces.shrink_to_fit();
        bytes += pieces.len() * mem::size_of::<Piece>();
        Self {
            replaced,
            pieces,
            bytes,
        }
    }

    /// How many entities it holds.
    #[cfg(test)]
    pub fn lost(&self) -> usize {
        let is_lost = |piece: &&Piece| matches!(piece, Piece::Lost(_));
        self.pieces.iter().filter(is_lost).count()
    }

    pub fn apply(&self, from: &[EntityRecord]) -> Vec<EntityRecord> {
        let mut to = from[..self.replaced.start].to_vec();
        for piece in &self.pieces {
            match piece {
                Piece::Kept(run) => to.extend_from_slice(&from[run.clone()]),
                Piece::Lost(entity) => to.push(entity.clone()),
            }
        }
        to.extend_from_slice(&from[self.replaced.end..]);
        to
    }
}

/// Adds a step, and forgets the oldest ones if there are too many or they take
/// too much memory. The newest always stays.
pub(super) fn remember(steps: &mut Vec<Arc<Step>>, step: Step) {
    steps.push(Arc::new(step));
    forget(steps, MAX_STEPS, MAX_BYTES);
}

fn forget(steps: &mut Vec<Arc<Step>>, max_steps: usize, max_bytes: usize) {
    let mut bytes = 0;
    let kept = steps
        .iter()
        .rev()
        .take(max_steps)
        .take_while(|step| {
            bytes += step.bytes;
            bytes <= max_bytes
        })
        .count()
        .max(1);
    steps.drain(..steps.len().saturating_sub(kept));
}

/// About how much memory an entity takes, besides its place in a list.
fn size(entity: &EntityRecord) -> usize {
    let components = entity.components.iter();
    let texts: usize = components.flat_map(texts).map(|(_, text)| text.len()).sum();
    entity.id.len()
        + entity.name.len()
        + entity.parent.as_ref().map_or(0, String::len)
        + entity.components.len() * mem::size_of::<ComponentData>()
        + texts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Model;

    fn entity(id: &str, name: &str) -> EntityRecord {
        EntityRecord {
            id: id.to_owned(),
            name: name.to_owned(),
            parent: None,
            components: Vec::new(),
        }
    }

    fn list(ids: &str) -> Vec<EntityRecord> {
        ids.chars().map(|id| entity(&id.to_string(), "")).collect()
    }

    fn step(from: &[EntityRecord], to: &[EntityRecord]) -> Step {
        Step::new(from, to, Change::between(from, to))
    }

    #[test]
    fn a_step_leads_from_any_list_to_any_other() {
        let mut renamed = list("abcdef");
        renamed[3].name = "New".to_owned();
        let lists = [
            list(""),
            list("a"),
            list("abcdef"),
            list("abef"),
            list("defabc"),
            list("fedcba"),
            list("xabcyzdef"),
            renamed,
        ];
        for from in &lists {
            for to in &lists {
                let change = Change::between(from, to);
                assert_eq!(change.is_empty(), from == to);
                assert_eq!(change.reversed(), Change::between(to, from));
                assert_eq!(step(from, to).apply(from), *to);
            }
        }
    }

    #[test]
    fn a_step_keeps_only_what_the_list_lost() {
        let all = list("abcdefgh");
        let moved = step(&list("aefgbcdh"), &all);
        assert_eq!(moved.pieces, [Piece::Kept(4..7), Piece::Kept(1..4)]);
        let deleted = step(&list("abefgh"), &all);
        assert_eq!(deleted.pieces.len(), 2);
        assert_eq!(step(&all, &list("abefgh")).pieces, []);
        let (moved, mut renamed) = (list("aefgbcdh"), list("aefgbcxh"));
        renamed[2].name = "New".to_owned();
        let edited = |new: &[_]| Change::between(&all, new).edited(&all, new);
        assert!(edited(&moved).is_empty());
        assert_eq!(edited(&renamed), [2, 6]);
    }

    #[test]
    fn the_oldest_steps_go_when_they_take_too_much() {
        let long = |id: &str| EntityRecord {
            components: vec![ComponentData::Model(Model {
                path: "x".repeat(1000),
            })],
            ..entity(id, &"y".repeat(500))
        };
        let steps = || -> Vec<Arc<Step>> {
            ["a", "b", "c", "d"]
                .map(|id| Arc::new(step(&[], &[long(id)])))
                .into()
        };
        let bytes = steps()[0].bytes;
        assert!((1500..2500).contains(&bytes), "{bytes}");
        for (max_steps, max_bytes, left) in [
            (4, bytes * 4, 4),
            (3, bytes * 4, 3),
            (4, bytes * 4 - 1, 3),
            (4, bytes * 2, 2),
            (4, 1, 1),
        ] {
            let mut kept = steps();
            forget(&mut kept, max_steps, max_bytes);
            assert_eq!(kept, steps()[4 - left..]);
        }
    }
}
