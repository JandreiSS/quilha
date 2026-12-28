//! A character that walks and jumps in the XY plane, seen from the side.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use glam::Vec2;

use crate::{Input, Stage};

/// What a [`Walker2d`](crate::scene::Walker2d) is doing. [`Stage::walk2d`] adds
/// and writes it; for the rules of a game it is only to read.
#[derive(Component, Debug, Clone, Default, PartialEq)]
pub struct Walker2dState {
    /// Stands on something, not too steep.
    pub grounded: bool,
    /// Meters per second it really moved at in the last step.
    pub velocity: Vec2,
    pub facing_left: bool,
}

impl Stage<'_> {
    /// Walks and jumps as `input` asks, for one step. Does nothing while paused.
    pub fn walk2d(&mut self, _walker: Entity, _input: &Input) {}
}
