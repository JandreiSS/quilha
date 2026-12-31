//! The signs of the interface, drawn with lines, so that they are sharp at any
//! size and there is no file to load.
//!
//! Each is made on a square of 16 units. Every corner goes to the middle of a
//! pixel, or between two of them if the lines are two pixels wide.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use egui::{
    Color32, CornerRadius, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui,
    Vec2, pos2, vec2,
};
use quilha_engine::scene::{ComponentData, ComponentKind, EntityRecord, Shape as SceneShape};

use super::theme;
use crate::state::Template;

/// What tells the families apart, without shouting.
const NEUTRAL: Color32 = Color32::from_rgb(0xa9, 0xb1, 0xbe);
const SOLID: Color32 = Color32::from_rgb(0x8f, 0xb8, 0xee);
const LIGHT: Color32 = Color32::from_rgb(0xec, 0xc6, 0x74);
const PHYSICS: Color32 = Color32::from_rgb(0x82, 0xd0, 0x9f);
const LIVING: Color32 = Color32::from_rgb(0xcb, 0xa3, 0xf0);
const VIEW: Color32 = Color32::from_rgb(0xec, 0xa1, 0x82);

macro_rules! icons {
    ($($name:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon { $($name),* }

        #[cfg(test)]
        impl Icon {
            const ALL: &[Self] = &[$(Self::$name),*];
        }
    };
}

icons! {
    // Of the scene.
    Empty, Cube, Sphere, Plane, Model, PointLight, SpotLight, Camera, Sun, Sky, Fog, LightVolume,
    Probe, Walker, BoxCollider, BallCollider, CylinderCollider, MeshCollider, Body, Animation,
    Material, Transform, Component, Scene, Folder, Sprite, SpriteAnimation, Hinge,
    // What can be done.
    New, Open, Save, SaveAs, Recent, Undo, Redo, Duplicate, Delete, Rename, Plus, Search, Close,
    Check, Down, Right, More, Reset, Play, Stop, Bake, Frame, ToRoot, OpenAll, CloseAll,
    // How it is shown.
    Snap, Axes, Grid, Colliders, Tiles, Lines, PanelLeft, PanelRight, PanelBottom, Language, InterfaceSize,
    Keyboard, Update,
    // What is told.
    Info, Warning, Error, Good, MouseLeft, MouseRight, MouseWheel,
}

/// How far a line goes and where, in the units of the icon.
struct Pen<'a> {
    painter: &'a Painter,
    /// The corner of the icon, at a pixel.
    corner: Pos2,
    /// Pixels of a unit.
    scale: f32,
    /// Of a point.
    pixels: f32,
    /// Of the lines, in pixels.
    width: f32,
    color: Color32,
}

impl Pen<'_> {
    fn pixel(&self, value: f32) -> f32 {
        let value = value * self.scale;
        if self.width as u32 % 2 == 1 {
            value.floor() + 0.5
        } else {
            value.round()
        }
    }

    fn at(&self, [x, y]: [f32; 2]) -> Pos2 {
        self.corner + vec2(self.pixel(x), self.pixel(y)) / self.pixels
    }

    fn stroke(&self) -> Stroke {
        Stroke::new(self.width / self.pixels, self.color)
    }

    fn line(&self, points: &[[f32; 2]]) {
        let points = points.iter().map(|&point| self.at(point)).collect();
        self.painter.add(Shape::line(points, self.stroke()));
    }

    fn outline(&self, points: &[[f32; 2]]) {
        let points = points.iter().map(|&point| self.at(point)).collect();
        self.painter.add(Shape::closed_line(points, self.stroke()));
    }

    /// The faint inside of a shape without hollows.
    fn tone(&self, points: &[[f32; 2]]) {
        self.fill(points, self.color.gamma_multiply(0.28));
    }

    fn fill(&self, points: &[[f32; 2]], color: Color32) {
        let points = points.iter().map(|&point| self.at(point)).collect();
        self.painter
            .add(Shape::convex_polygon(points, color, Stroke::NONE));
    }

    /// With its inside faint.
    fn solid(&self, points: &[[f32; 2]]) {
        self.tone(points);
        self.outline(points);
    }

    fn rect(&self, from: [f32; 2], to: [f32; 2]) -> Rect {
        Rect::from_min_max(self.at(from), self.at(to))
    }

    fn frame(&self, from: [f32; 2], to: [f32; 2], round: f32) {
        self.painter.rect_stroke(
            self.rect(from, to),
            self.round(round),
            self.stroke(),
            StrokeKind::Middle,
        );
    }

    fn tone_rect(&self, from: [f32; 2], to: [f32; 2]) {
        let color = self.color.gamma_multiply(0.28);
        self.painter.rect_filled(self.rect(from, to), 0.0, color);
    }

    fn round(&self, units: f32) -> CornerRadius {
        CornerRadius::same((units * self.scale / self.pixels).round() as u8)
    }

    fn radius(&self, units: f32) -> f32 {
        (units * self.scale).round() / self.pixels
    }

    fn circle(&self, center: [f32; 2], radius: f32) {
        self.painter
            .circle_stroke(self.at(center), self.radius(radius), self.stroke());
    }

    fn ball(&self, center: [f32; 2], radius: f32) {
        let color = self.color.gamma_multiply(0.28);
        let at = self.at(center);
        self.painter
            .circle(at, self.radius(radius), color, self.stroke());
    }

    fn dot(&self, center: [f32; 2], radius: f32) {
        let radius = radius * self.scale / self.pixels;
        self.painter
            .circle_filled(self.at(center), radius, self.color);
    }

    /// Part of an ellipse, clockwise from the right.
    fn arc(&self, center: [f32; 2], radius: [f32; 2], from: f32, to: f32) {
        const PARTS: usize = 20;
        let center = self.at(center);
        let radius = vec2(self.radius(radius[0]), self.radius(radius[1]));
        let points = (0..=PARTS).map(|part| {
            let angle = from + (to - from) * part as f32 / PARTS as f32;
            center + vec2(angle.cos(), angle.sin()) * radius
        });
        self.painter
            .add(Shape::line(points.collect(), self.stroke()));
    }

    /// The four corners of a square around the middle.
    fn corners(&self, reach: f32, length: f32) {
        let (low, high) = (8.0 - reach, 8.0 + reach);
        for (x, inside_x) in [(low, low + length), (high, high - length)] {
            for (y, inside_y) in [(low, low + length), (high, high - length)] {
                self.line(&[[inside_x, y], [x, y], [x, inside_y]]);
            }
        }
    }

    fn disk(&self) {
        self.outline(&[
            [2.0, 2.0],
            [11.0, 2.0],
            [14.0, 5.0],
            [14.0, 14.0],
            [2.0, 14.0],
        ]);
        self.line(&[[5.0, 2.0], [5.0, 5.0], [10.0, 5.0], [10.0, 2.0]]);
    }

    fn mouse(&self) {
        self.frame([4.0, 1.0], [12.0, 15.0], 4.0);
        self.line(&[[4.0, 7.0], [12.0, 7.0]]);
    }

    #[expect(clippy::too_many_lines, reason = "one drawing after the other")]
    fn draw(&self, icon: Icon) {
        const TOP: [[f32; 2]; 4] = [[8.0, 2.0], [14.0, 5.0], [8.0, 8.0], [2.0, 5.0]];
        match icon {
            Icon::Empty => {
                self.corners(5.0, 3.0);
                self.dot([8.0, 8.0], 1.5);
            }
            Icon::Cube => {
                self.tone(&TOP);
                self.outline(&[
                    [8.0, 2.0],
                    [14.0, 5.0],
                    [14.0, 11.0],
                    [8.0, 14.0],
                    [2.0, 11.0],
                    [2.0, 5.0],
                ]);
                self.line(&[[2.0, 5.0], [8.0, 8.0], [14.0, 5.0]]);
                self.line(&[[8.0, 8.0], [8.0, 14.0]]);
            }
            Icon::Sphere => {
                self.ball([8.0, 8.0], 6.0);
                self.arc([8.0, 8.0], [6.0, 2.0], 0.0, PI);
            }
            Icon::Plane => {
                self.solid(&[[5.0, 5.0], [15.0, 5.0], [11.0, 11.0], [1.0, 11.0]]);
            }
            Icon::Model => {
                // Few sides, as of something modeled.
                self.tone(&[[8.0, 1.0], [12.0, 9.0], [4.0, 9.0]]);
                self.outline(&[
                    [8.0, 1.0],
                    [14.0, 5.0],
                    [14.0, 11.0],
                    [8.0, 15.0],
                    [2.0, 11.0],
                    [2.0, 5.0],
                ]);
                self.outline(&[[8.0, 1.0], [12.0, 9.0], [4.0, 9.0]]);
                self.line(&[
                    [2.0, 11.0],
                    [4.0, 9.0],
                    [8.0, 15.0],
                    [12.0, 9.0],
                    [14.0, 11.0],
                ]);
            }
            Icon::PointLight => {
                self.tone(&[[6.0, 9.0], [10.0, 9.0], [10.0, 11.0], [6.0, 11.0]]);
                self.ball([8.0, 6.0], 4.0);
                self.line(&[[6.0, 12.0], [10.0, 12.0]]);
                self.line(&[[7.0, 14.0], [9.0, 14.0]]);
            }
            Icon::SpotLight => {
                self.solid(&[[6.0, 2.0], [10.0, 2.0], [13.0, 8.0], [3.0, 8.0]]);
                self.line(&[[8.0, 11.0], [8.0, 14.0]]);
                self.line(&[[4.0, 11.0], [3.0, 13.0]]);
                self.line(&[[12.0, 11.0], [13.0, 13.0]]);
            }
            Icon::Camera => {
                self.tone_rect([1.0, 4.0], [10.0, 12.0]);
                self.frame([1.0, 4.0], [10.0, 12.0], 1.5);
                self.solid(&[[10.0, 7.0], [15.0, 4.0], [15.0, 12.0], [10.0, 9.0]]);
            }
            Icon::Sun => {
                self.ball([8.0, 8.0], 3.0);
                self.rays(8.0, 8.0);
            }
            Icon::Sky => {
                let dome: Vec<[f32; 2]> = (0..=12)
                    .map(|part| {
                        let angle = PI + PI * part as f32 / 12.0;
                        [8.0 + 6.0 * angle.cos(), 10.0 + 6.0 * angle.sin()]
                    })
                    .collect();
                self.tone(&dome);
                self.arc([8.0, 10.0], [6.0, 6.0], PI, TAU);
                self.line(&[[1.0, 10.0], [15.0, 10.0]]);
                self.line(&[[4.0, 13.0], [12.0, 13.0]]);
            }
            Icon::Fog => {
                for (y, from, to) in [
                    (3.0, 4.0, 12.0),
                    (6.0, 1.0, 11.0),
                    (9.0, 5.0, 15.0),
                    (12.0, 3.0, 12.0),
                ] {
                    self.line(&[[from, y], [to, y]]);
                }
            }
            Icon::LightVolume => {
                self.corners(6.0, 2.0);
                for x in [5.0, 8.0, 11.0] {
                    for y in [5.0, 8.0, 11.0] {
                        self.dot([x, y], 0.8);
                    }
                }
            }
            Icon::Probe => {
                self.corners(6.0, 3.0);
                self.ball([8.0, 8.0], 3.0);
            }
            Icon::Walker => {
                self.ball([8.0, 3.0], 2.0);
                self.line(&[[8.0, 5.0], [8.0, 10.0]]);
                self.line(&[[4.0, 7.0], [12.0, 7.0]]);
                self.line(&[[5.0, 15.0], [8.0, 10.0], [11.0, 15.0]]);
            }
            Icon::Sprite => {
                self.frame([2.0, 3.0], [14.0, 13.0], 1.0);
                self.dot([5.0, 6.0], 1.4);
                self.line(&[
                    [3.0, 12.0],
                    [7.0, 8.0],
                    [9.0, 10.0],
                    [11.0, 8.0],
                    [13.0, 11.0],
                ]);
            }
            Icon::SpriteAnimation => {
                self.frame([2.0, 5.0], [10.0, 13.0], 1.0);
                self.line(&[[5.0, 3.0], [12.0, 3.0], [12.0, 10.0]]);
                self.line(&[[8.0, 1.0], [14.0, 1.0], [14.0, 7.0]]);
            }
            Icon::Hinge => {
                self.line(&[[2.0, 5.0], [14.0, 9.0]]);
                self.solid(&[[8.0, 7.0], [11.0, 14.0], [5.0, 14.0]]);
            }
            Icon::BoxCollider => {
                self.frame([3.0, 3.0], [13.0, 13.0], 0.0);
                for x in [3.0, 13.0] {
                    for y in [3.0, 13.0] {
                        self.dot([x, y], 1.6);
                    }
                }
            }
            Icon::BallCollider => {
                self.circle([8.0, 8.0], 5.0);
                for [x, y] in [[8.0, 3.0], [13.0, 8.0], [8.0, 13.0], [3.0, 8.0]] {
                    self.dot([x, y], 1.6);
                }
            }
            Icon::CylinderCollider => {
                self.arc([8.0, 4.0], [5.0, 2.0], 0.0, TAU);
                self.line(&[[3.0, 4.0], [3.0, 12.0]]);
                self.line(&[[13.0, 4.0], [13.0, 12.0]]);
                self.arc([8.0, 12.0], [5.0, 2.0], 0.0, PI);
                self.dot([3.0, 8.0], 1.6);
                self.dot([13.0, 8.0], 1.6);
            }
            Icon::MeshCollider => {
                let corners = [[8.0, 3.0], [13.0, 12.0], [3.0, 12.0]];
                self.outline(&corners);
                for corner in corners {
                    self.dot(corner, 1.6);
                }
            }
            Icon::Body => {
                self.tone_rect([4.0, 1.0], [12.0, 8.0]);
                self.frame([4.0, 1.0], [12.0, 8.0], 0.0);
                self.line(&[[8.0, 10.0], [8.0, 15.0]]);
                self.line(&[[5.0, 12.0], [8.0, 15.0], [11.0, 12.0]]);
            }
            Icon::Animation => {
                self.line(&[[3.0, 12.0], [6.0, 11.0], [10.0, 5.0], [13.0, 4.0]]);
                for [x, y] in [[3.0, 12.0], [13.0, 4.0]] {
                    let diamond = [[x, y - 2.0], [x + 2.0, y], [x, y + 2.0], [x - 2.0, y]];
                    self.fill(&diamond, self.color);
                }
            }
            Icon::Material => {
                self.circle([8.0, 8.0], 6.0);
                let shade: Vec<[f32; 2]> = (0..=12)
                    .map(|part| {
                        let angle = -PI / 4.0 + PI * part as f32 / 12.0;
                        [8.0 + 6.0 * angle.cos(), 8.0 + 6.0 * angle.sin()]
                    })
                    .collect();
                self.fill(&shade, self.color.gamma_multiply(0.55));
            }
            Icon::Transform => {
                self.line(&[[8.0, 1.0], [8.0, 15.0]]);
                self.line(&[[1.0, 8.0], [15.0, 8.0]]);
                self.line(&[[6.0, 3.0], [8.0, 1.0], [10.0, 3.0]]);
                self.line(&[[6.0, 13.0], [8.0, 15.0], [10.0, 13.0]]);
                self.line(&[[3.0, 6.0], [1.0, 8.0], [3.0, 10.0]]);
                self.line(&[[13.0, 6.0], [15.0, 8.0], [13.0, 10.0]]);
            }
            Icon::Component => {
                self.tone_rect([3.0, 5.0], [13.0, 13.0]);
                self.frame([3.0, 5.0], [13.0, 13.0], 1.0);
                self.line(&[[6.0, 5.0], [6.0, 2.0], [10.0, 2.0], [10.0, 5.0]]);
            }
            Icon::Scene => {
                self.solid(&TOP);
                self.line(&[[2.0, 8.0], [8.0, 11.0], [14.0, 8.0]]);
                self.line(&[[2.0, 11.0], [8.0, 14.0], [14.0, 11.0]]);
            }
            Icon::Folder => {
                self.tone_rect([1.0, 5.0], [15.0, 13.0]);
                self.outline(&[
                    [1.0, 3.0],
                    [6.0, 3.0],
                    [8.0, 5.0],
                    [15.0, 5.0],
                    [15.0, 13.0],
                    [1.0, 13.0],
                ]);
            }
            Icon::New => {
                self.outline(&[
                    [3.0, 1.0],
                    [10.0, 1.0],
                    [13.0, 4.0],
                    [13.0, 15.0],
                    [3.0, 15.0],
                ]);
                self.line(&[[8.0, 6.0], [8.0, 12.0]]);
                self.line(&[[5.0, 9.0], [11.0, 9.0]]);
            }
            Icon::Open => {
                self.line(&[
                    [2.0, 13.0],
                    [2.0, 3.0],
                    [6.0, 3.0],
                    [8.0, 5.0],
                    [13.0, 5.0],
                    [13.0, 7.0],
                ]);
                self.solid(&[[4.0, 7.0], [15.0, 7.0], [13.0, 13.0], [2.0, 13.0]]);
            }
            Icon::Save => {
                self.disk();
                self.tone_rect([5.0, 9.0], [11.0, 14.0]);
                self.line(&[[5.0, 14.0], [5.0, 9.0], [11.0, 9.0], [11.0, 14.0]]);
            }
            Icon::SaveAs => {
                self.disk();
                for x in [5.0, 8.0, 11.0] {
                    self.dot([x, 10.0], 1.1);
                }
            }
            Icon::Recent => {
                self.circle([8.0, 8.0], 6.0);
                self.line(&[[8.0, 4.0], [8.0, 8.0], [11.0, 10.0]]);
            }
            Icon::Undo | Icon::Redo => {
                let side = |x: f32| if icon == Icon::Undo { x } else { 16.0 - x };
                self.line(&[[side(6.0), 2.0], [side(2.0), 6.0], [side(6.0), 10.0]]);
                let mut points = vec![[side(2.0), 6.0]];
                points.extend((0..=10).map(|part| {
                    let angle = -FRAC_PI_2 + PI * part as f32 / 10.0;
                    [side(10.0 + 4.0 * angle.cos()), 10.0 + 4.0 * angle.sin()]
                }));
                points.push([side(6.0), 14.0]);
                self.free_line(&points);
            }
            Icon::Duplicate => {
                self.tone_rect([6.0, 6.0], [14.0, 14.0]);
                self.frame([6.0, 6.0], [14.0, 14.0], 1.0);
                self.line(&[
                    [4.0, 10.0],
                    [2.0, 10.0],
                    [2.0, 2.0],
                    [10.0, 2.0],
                    [10.0, 4.0],
                ]);
            }
            Icon::Delete => {
                self.line(&[[2.0, 4.0], [14.0, 4.0]]);
                self.line(&[[6.0, 4.0], [6.0, 2.0], [10.0, 2.0], [10.0, 4.0]]);
                self.line(&[[4.0, 4.0], [4.0, 14.0], [12.0, 14.0], [12.0, 4.0]]);
                self.line(&[[7.0, 7.0], [7.0, 11.0]]);
                self.line(&[[9.0, 7.0], [9.0, 11.0]]);
            }
            Icon::Rename => {
                self.outline(&[
                    [11.0, 2.0],
                    [14.0, 5.0],
                    [5.0, 14.0],
                    [2.0, 14.0],
                    [2.0, 11.0],
                ]);
                self.line(&[[9.0, 4.0], [12.0, 7.0]]);
            }
            Icon::Plus => {
                self.line(&[[8.0, 3.0], [8.0, 13.0]]);
                self.line(&[[3.0, 8.0], [13.0, 8.0]]);
            }
            Icon::Search => {
                self.circle([7.0, 7.0], 4.0);
                self.line(&[[10.0, 10.0], [14.0, 14.0]]);
            }
            Icon::Close => {
                self.line(&[[4.0, 4.0], [12.0, 12.0]]);
                self.line(&[[12.0, 4.0], [4.0, 12.0]]);
            }
            Icon::Check => self.line(&[[3.0, 8.0], [6.0, 11.0], [13.0, 4.0]]),
            Icon::Down => self.line(&[[4.0, 6.0], [8.0, 10.0], [12.0, 6.0]]),
            Icon::Right => self.line(&[[6.0, 4.0], [10.0, 8.0], [6.0, 12.0]]),
            Icon::More => {
                for x in [3.0, 8.0, 13.0] {
                    self.dot([x, 8.0], 1.3);
                }
            }
            Icon::Reset => {
                self.arc([8.0, 8.0], [5.0, 5.0], -PI * 0.8, PI * 0.85);
                self.line(&[[3.0, 1.0], [3.0, 5.0], [7.0, 5.0]]);
            }
            Icon::Play => self.fill(&[[4.0, 2.0], [14.0, 8.0], [4.0, 14.0]], self.color),
            Icon::Stop => {
                let rect = self.rect([4.0, 4.0], [12.0, 12.0]);
                self.painter.rect_filled(rect, self.round(1.0), self.color);
            }
            Icon::Bake => {
                // A spark, and another.
                for (x, y, reach) in [(7.0, 9.0, 6.0), (13.0, 3.0, 2.0)] {
                    let waist = reach * 0.24;
                    let points: Vec<[f32; 2]> = (0..8)
                        .map(|part| {
                            let angle = FRAC_PI_2 * 0.5 * part as f32;
                            let far = if part % 2 == 0 { reach } else { waist * 1.41 };
                            [x + far * angle.cos(), y + far * angle.sin()]
                        })
                        .collect();
                    if reach > 3.0 {
                        self.outline(&points);
                    } else {
                        self.line(&[[x - 2.0, y], [x + 2.0, y]]);
                        self.line(&[[x, y - 2.0], [x, y + 2.0]]);
                    }
                }
            }
            Icon::Frame => {
                self.corners(6.0, 3.0);
                self.solid(&[[8.0, 5.0], [11.0, 8.0], [8.0, 11.0], [5.0, 8.0]]);
            }
            Icon::ToRoot => {
                self.line(&[[2.0, 2.0], [14.0, 2.0]]);
                self.line(&[[8.0, 5.0], [8.0, 14.0]]);
                self.line(&[[4.0, 9.0], [8.0, 5.0], [12.0, 9.0]]);
            }
            Icon::OpenAll => {
                self.line(&[[4.0, 6.0], [8.0, 2.0], [12.0, 6.0]]);
                self.line(&[[4.0, 10.0], [8.0, 14.0], [12.0, 10.0]]);
            }
            Icon::CloseAll => {
                self.line(&[[4.0, 2.0], [8.0, 6.0], [12.0, 2.0]]);
                self.line(&[[4.0, 14.0], [8.0, 10.0], [12.0, 14.0]]);
            }
            Icon::Snap => {
                // A magnet.
                self.line(&[[3.0, 8.0], [3.0, 2.0], [6.0, 2.0], [6.0, 8.0]]);
                self.line(&[[10.0, 8.0], [10.0, 2.0], [13.0, 2.0], [13.0, 8.0]]);
                self.line(&[[3.0, 5.0], [6.0, 5.0]]);
                self.line(&[[10.0, 5.0], [13.0, 5.0]]);
                self.arc([8.0, 8.0], [5.0, 6.0], 0.0, PI);
                self.arc([8.0, 8.0], [2.0, 2.0], 0.0, PI);
            }
            Icon::Axes => {
                self.line(&[[6.0, 10.0], [6.0, 2.0]]);
                self.line(&[[6.0, 10.0], [14.0, 10.0]]);
                self.line(&[[6.0, 10.0], [2.0, 14.0]]);
                self.line(&[[4.0, 4.0], [6.0, 2.0], [8.0, 4.0]]);
                self.line(&[[12.0, 8.0], [14.0, 10.0], [12.0, 12.0]]);
            }
            Icon::Grid => {
                self.outline(&[[5.0, 4.0], [11.0, 4.0], [15.0, 13.0], [1.0, 13.0]]);
                self.line(&[[8.0, 4.0], [8.0, 13.0]]);
                self.line(&[[3.0, 8.0], [13.0, 8.0]]);
            }
            Icon::Colliders => {
                self.corners(6.0, 2.0);
                self.line(&[[7.0, 2.0], [9.0, 2.0]]);
                self.line(&[[7.0, 14.0], [9.0, 14.0]]);
                self.line(&[[2.0, 7.0], [2.0, 9.0]]);
                self.line(&[[14.0, 7.0], [14.0, 9.0]]);
                self.ball([8.0, 8.0], 3.0);
            }
            Icon::Tiles => {
                for x in [2.0, 9.0] {
                    for y in [2.0, 9.0] {
                        self.tone_rect([x, y], [x + 5.0, y + 5.0]);
                        self.frame([x, y], [x + 5.0, y + 5.0], 1.0);
                    }
                }
            }
            Icon::Lines => {
                for y in [4.0, 8.0, 12.0] {
                    self.dot([3.0, y], 1.0);
                    self.line(&[[6.0, y], [14.0, y]]);
                }
            }
            Icon::PanelLeft => {
                self.tone_rect([2.0, 3.0], [6.0, 13.0]);
                self.line(&[[6.0, 3.0], [6.0, 13.0]]);
                self.frame([2.0, 3.0], [14.0, 13.0], 1.0);
            }
            Icon::PanelRight => {
                self.tone_rect([10.0, 3.0], [14.0, 13.0]);
                self.line(&[[10.0, 3.0], [10.0, 13.0]]);
                self.frame([2.0, 3.0], [14.0, 13.0], 1.0);
            }
            Icon::PanelBottom => {
                self.tone_rect([2.0, 9.0], [14.0, 13.0]);
                self.line(&[[2.0, 9.0], [14.0, 9.0]]);
                self.frame([2.0, 3.0], [14.0, 13.0], 1.0);
            }
            Icon::Language => {
                self.circle([8.0, 8.0], 6.0);
                self.arc([8.0, 8.0], [3.0, 6.0], 0.0, TAU);
                self.line(&[[2.0, 8.0], [14.0, 8.0]]);
            }
            Icon::InterfaceSize => {
                self.line(&[[1.0, 13.0], [5.0, 3.0], [9.0, 13.0]]);
                self.line(&[[3.0, 9.0], [7.0, 9.0]]);
                self.line(&[[10.0, 13.0], [12.5, 7.0], [15.0, 13.0]]);
                self.line(&[[11.0, 11.0], [14.0, 11.0]]);
            }
            Icon::Keyboard => {
                self.frame([1.0, 4.0], [15.0, 12.0], 1.0);
                for x in [4.0, 8.0, 12.0] {
                    self.dot([x, 7.0], 0.8);
                }
                self.line(&[[5.0, 10.0], [11.0, 10.0]]);
            }
            Icon::Update => {
                self.line(&[[8.0, 2.0], [8.0, 10.0]]);
                self.line(&[[4.0, 7.0], [8.0, 11.0], [12.0, 7.0]]);
                self.line(&[[2.0, 11.0], [2.0, 14.0], [14.0, 14.0], [14.0, 11.0]]);
            }
            Icon::Info => {
                self.ball([8.0, 8.0], 6.0);
                self.line(&[[8.0, 7.0], [8.0, 11.0]]);
                self.dot([8.0, 5.0], 0.9);
            }
            Icon::Warning => {
                self.solid(&[[8.0, 2.0], [15.0, 14.0], [1.0, 14.0]]);
                self.line(&[[8.0, 6.0], [8.0, 10.0]]);
                self.dot([8.0, 12.0], 0.9);
            }
            Icon::Error => {
                self.ball([8.0, 8.0], 6.0);
                self.line(&[[6.0, 6.0], [10.0, 10.0]]);
                self.line(&[[10.0, 6.0], [6.0, 10.0]]);
            }
            Icon::Good => {
                self.ball([8.0, 8.0], 6.0);
                self.line(&[[5.0, 8.0], [7.0, 10.0], [11.0, 6.0]]);
            }
            Icon::MouseLeft => {
                self.fill(
                    &[[5.0, 2.0], [8.0, 1.0], [8.0, 7.0], [4.0, 7.0], [4.0, 4.0]],
                    self.color,
                );
                self.mouse();
            }
            Icon::MouseRight => {
                let points = [
                    [8.0, 1.0],
                    [11.0, 2.0],
                    [12.0, 4.0],
                    [12.0, 7.0],
                    [8.0, 7.0],
                ];
                self.fill(&points, self.color);
                self.mouse();
            }
            Icon::MouseWheel => {
                self.frame([4.0, 1.0], [12.0, 15.0], 4.0);
                self.line(&[[8.0, 4.0], [8.0, 8.0]]);
            }
        }
    }

    /// Like [`Self::line`], where only the ends go to a pixel: the points between
    /// them are of a curve.
    fn free_line(&self, points: &[[f32; 2]]) {
        let last = points.len() - 1;
        let shift = if self.width as u32 % 2 == 1 { 0.5 } else { 0.0 };
        let points = points.iter().enumerate().map(|(index, &[x, y])| {
            if index == 0 || index == last {
                return self.at([x, y]);
            }
            self.corner + (vec2(x, y) * self.scale + Vec2::splat(shift)) / self.pixels
        });
        self.painter
            .add(Shape::line(points.collect(), self.stroke()));
    }

    fn rays(&self, x: f32, y: f32) {
        for part in 0..8 {
            let angle = PI / 4.0 * part as f32;
            // The slanted ones are as long as the others to the eye.
            let ends = [5.0, 7.0].map(|far| {
                let far = if part % 2 == 0 { far } else { far - 0.4 };
                [x + far * angle.cos(), y + far * angle.sin()]
            });
            self.line(&ends);
        }
    }
}

/// Draws one with its middle at `center`, `size` points wide.
pub fn paint(painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let pixels = painter.pixels_per_point();
    let whole = |value: f32| (value * pixels).round() / pixels;
    let corner = center - Vec2::splat(size / 2.0);
    let scale = size * pixels / 16.0;
    Pen {
        painter,
        corner: pos2(whole(corner.x), whole(corner.y)),
        scale,
        pixels,
        width: (scale * 1.15).round().max(1.0),
        color,
    }
    .draw(icon);
}

/// Takes the place of one in a line.
pub fn show(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui.painter(), icon, rect.center(), size, color);
    response
}

/// The mark of Quilha: a Q whose tail is the keel of a boat.
pub fn logo(painter: &Painter, center: Pos2, size: f32) {
    let at = |x: f32, y: f32| center + vec2(x, y) * size / 2.0;
    let ring = Stroke::new(size * 0.15, theme::ACCENT);
    painter.circle_stroke(at(-0.06, -0.1), size * 0.36, ring);
    let keel = [at(0.02, 0.2), at(0.4, 0.2), at(0.98, 0.94), at(0.5, 0.94)];
    let keel = Shape::convex_polygon(keel.into(), theme::BRIGHT, Stroke::NONE);
    painter.add(keel);
}

pub fn of_component(kind: ComponentKind) -> (Icon, Color32) {
    match kind {
        ComponentKind::Transform => (Icon::Transform, NEUTRAL),
        ComponentKind::Camera => (Icon::Camera, VIEW),
        ComponentKind::Sun => (Icon::Sun, LIGHT),
        ComponentKind::Sky => (Icon::Sky, LIGHT),
        ComponentKind::Fog => (Icon::Fog, LIGHT),
        ComponentKind::PointLight => (Icon::PointLight, LIGHT),
        ComponentKind::SpotLight => (Icon::SpotLight, LIGHT),
        ComponentKind::LightVolume => (Icon::LightVolume, LIGHT),
        ComponentKind::ReflectionProbe => (Icon::Probe, LIGHT),
        ComponentKind::Shape => (Icon::Cube, SOLID),
        ComponentKind::Model => (Icon::Model, SOLID),
        ComponentKind::Material | ComponentKind::Surface => (Icon::Material, SOLID),
        ComponentKind::Body => (Icon::Body, PHYSICS),
        ComponentKind::BoxCollider => (Icon::BoxCollider, PHYSICS),
        ComponentKind::BallCollider => (Icon::BallCollider, PHYSICS),
        ComponentKind::CylinderCollider => (Icon::CylinderCollider, PHYSICS),
        ComponentKind::MeshCollider => (Icon::MeshCollider, PHYSICS),
        ComponentKind::Walker => (Icon::Walker, LIVING),
        ComponentKind::Animation | ComponentKind::Locomotion | ComponentKind::Gestures => {
            (Icon::Animation, LIVING)
        }
        ComponentKind::PlayerView => (Icon::Camera, VIEW),
        ComponentKind::Attach => (Icon::Hinge, LIVING),
        ComponentKind::Camera2d => (Icon::Camera, VIEW),
        ComponentKind::Sprite => (Icon::Sprite, SOLID),
        ComponentKind::SpriteAnimation => (Icon::SpriteAnimation, LIVING),
        ComponentKind::Body2d => (Icon::Body, PHYSICS),
        ComponentKind::BoxCollider2d => (Icon::BoxCollider, PHYSICS),
        ComponentKind::BallCollider2d => (Icon::BallCollider, PHYSICS),
        ComponentKind::Hinge2d => (Icon::Hinge, PHYSICS),
        ComponentKind::Walker2d => (Icon::Walker, LIVING),
        #[expect(unreachable_patterns, reason = "for a component made after this")]
        _ => (Icon::Component, NEUTRAL),
    }
}

pub fn of_data(data: &ComponentData) -> (Icon, Color32) {
    match data {
        ComponentData::Shape(SceneShape::Sphere) => (Icon::Sphere, SOLID),
        ComponentData::Shape(SceneShape::Plane) => (Icon::Plane, SOLID),
        data => of_component(data.kind()),
    }
}

/// The components from the one that says the most about an entity to the one that
/// says the least.
const TELLING: [ComponentKind; 27] = [
    ComponentKind::Walker,
    ComponentKind::Walker2d,
    ComponentKind::Camera,
    ComponentKind::Camera2d,
    ComponentKind::Sprite,
    ComponentKind::Sun,
    ComponentKind::Sky,
    ComponentKind::Fog,
    ComponentKind::PointLight,
    ComponentKind::SpotLight,
    ComponentKind::LightVolume,
    ComponentKind::ReflectionProbe,
    ComponentKind::Model,
    ComponentKind::Shape,
    ComponentKind::BoxCollider,
    ComponentKind::BallCollider,
    ComponentKind::CylinderCollider,
    ComponentKind::MeshCollider,
    ComponentKind::Body,
    ComponentKind::BoxCollider2d,
    ComponentKind::BallCollider2d,
    ComponentKind::Hinge2d,
    ComponentKind::Body2d,
    ComponentKind::Animation,
    ComponentKind::SpriteAnimation,
    ComponentKind::Material,
    ComponentKind::Surface,
];

/// What an entity is, and what else it has, each once.
pub fn of_entity(record: &EntityRecord) -> ((Icon, Color32), Vec<ComponentKind>) {
    let mut found = TELLING
        .iter()
        .filter_map(|&kind| record.component(kind))
        // Then the ones that nobody told about here, but not the place.
        .chain(record.components.iter().filter(|data| {
            let kind = data.kind();
            kind != ComponentKind::Transform && !TELLING.contains(&kind)
        }));
    let main = found.next().map_or((Icon::Empty, NEUTRAL), of_data);
    // Almost all that is drawn has a material.
    let others = found.map(ComponentData::kind);
    (
        main,
        others
            .filter(|kind| !matches!(kind, ComponentKind::Material | ComponentKind::Surface))
            .collect(),
    )
}

pub fn of_template(template: Template) -> (Icon, Color32) {
    match template {
        Template::Empty => (Icon::Empty, NEUTRAL),
        Template::Box2d => (Icon::BoxCollider, PHYSICS),
        Template::Ball2d => (Icon::BallCollider, PHYSICS),
        Template::Walker2d => (Icon::Walker, LIVING),
        Template::Camera2d => (Icon::Camera, VIEW),
        Template::Cube => (Icon::Cube, SOLID),
        Template::Sphere => (Icon::Sphere, SOLID),
        Template::Plane => (Icon::Plane, SOLID),
        Template::PointLight => (Icon::PointLight, LIGHT),
        Template::SpotLight => (Icon::SpotLight, LIGHT),
        Template::Camera => (Icon::Camera, VIEW),
        Template::Sun => (Icon::Sun, LIGHT),
        Template::Sky => (Icon::Sky, LIGHT),
    }
}

pub const SCENE: (Icon, Color32) = (Icon::Scene, VIEW);
pub const MATERIAL: (Icon, Color32) = (Icon::Material, SOLID);
pub const IMAGE: (Icon, Color32) = (Icon::Sprite, SOLID);
pub const MODEL: (Icon, Color32) = (Icon::Model, SOLID);

#[cfg(test)]
mod tests {
    use egui::{Context, RawInput};
    use quilha_engine::render::{Gpu, OffscreenTarget};

    use super::*;

    /// Every one of them, at every size and scale, for a person to look at:
    /// `cargo test -p quilha-editor --lib icons -- --ignored`
    #[test]
    #[ignore = "only a person can judge the picture"]
    fn a_sheet_with_every_icon() {
        const SIZES: [f32; 4] = [16.0, 18.0, 20.0, 24.0];
        let gpu = Gpu::headless().unwrap();
        for scale in [1.0, 1.25, 1.5, 2.0_f32] {
            let (width, height) = (1240.0, 760.0);
            let size = ((width * scale) as u32, (height * scale) as u32);
            let target = OffscreenTarget::new(&gpu, size.0, size.1).unwrap();
            let ctx = Context::default();
            theme::apply(&ctx);
            theme::set_fonts(&ctx, theme::Fonts::System);
            ctx.set_pixels_per_point(scale);
            let mut renderer = egui_wgpu::Renderer::new(
                gpu.device(),
                OffscreenTarget::FORMAT,
                egui_wgpu::RendererOptions::default(),
            );
            let input = || RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, height))),
                ..RawInput::default()
            };
            let mut first = ctx.run_ui(input(), |_| {});
            let mut textures = std::mem::take(&mut first.textures_delta);
            let full = ctx.run_ui(input(), |ui| {
                let painter = ui.painter();
                painter.rect_filled(ui.max_rect(), 0.0, theme::PANEL);
                for (index, &icon) in Icon::ALL.iter().enumerate() {
                    let at = pos2(
                        16.0 + 204.0 * (index % 6) as f32,
                        30.0 + 58.0 * (index / 6) as f32,
                    );
                    let color = ComponentKind::ALL
                        .iter()
                        .map(|&kind| of_component(kind))
                        .find(|&(other, _)| other == icon)
                        .map_or(theme::TEXT, |(_, color)| color);
                    let mut x = at.x + 10.0;
                    for size in SIZES {
                        paint(painter, icon, pos2(x, at.y), size, color);
                        x += size + 16.0;
                    }
                    let name = format!("{icon:?}");
                    let below = at + vec2(0.0, 16.0);
                    let font = theme::font(11.0);
                    painter.text(below, egui::Align2::LEFT_TOP, name, font, theme::WEAK);
                }
                logo(painter, pos2(1100.0, 700.0), 64.0);
                logo(painter, pos2(1170.0, 700.0), 20.0);
            });
            textures.append(full.textures_delta);
            let meshes = ctx.tessellate(full.shapes, scale);
            let screen = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [size.0, size.1],
                pixels_per_point: scale,
            };
            target
                .draw_with(&gpu, |view, _| {
                    for (id, deltas) in &textures.set {
                        for delta in deltas {
                            renderer.update_texture(gpu.device(), gpu.queue(), *id, delta);
                        }
                    }
                    let mut encoder = gpu.device().create_command_encoder(&Default::default());
                    let (device, queue) = (gpu.device(), gpu.queue());
                    renderer.update_buffers(device, queue, &mut encoder, &meshes, &screen);
                    let attachment = wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    };
                    let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        color_attachments: &[Some(attachment)],
                        ..Default::default()
                    });
                    renderer.render(&mut pass.forget_lifetime(), &meshes, &screen);
                    queue.submit([encoder.finish()]);
                    Ok(())
                })
                .unwrap();
            textures.clear();
            let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
            std::fs::create_dir_all(&out).unwrap();
            let image = target.read_image(&gpu).unwrap();
            image.save(out.join(format!("icons-{scale}.png"))).unwrap();
        }
    }
}
