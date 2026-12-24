//! A character that walks, seen in first person.

use glam::Vec3;

/// Where a character's camera is and looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eye {
    pub position: Vec3,
    /// Of unit length.
    pub direction: Vec3,
}
