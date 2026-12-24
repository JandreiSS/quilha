//! Light spread around bright things, by blurs of many widths.

use crate::graph::{Graph, TextureId, TextureSpec};
use crate::pipelines::{HDR_FORMAT, Pipelines};
use crate::screen::Screen;

/// Sizes of the pictures that halve one of `size`, from half of it down.
pub(crate) fn pyramid_sizes(size: (u32, u32)) -> Vec<(u32, u32)> {
    let smallest_side = size.0.min(size.1).max(1);
    (1..=smallest_side.ilog2().clamp(1, 6))
        .map(|level| ((size.0 >> level).max(1), (size.1 >> level).max(1)))
        .collect()
}

/// Halves `picture` into each level of `pyramid`, from the largest.
pub(crate) fn halve<'f>(
    graph: &mut Graph<'f>,
    screen: Screen<'f>,
    pipelines: &'f Pipelines,
    picture: TextureId,
    pyramid: &'f [wgpu::TextureView],
) -> Vec<TextureId> {
    let mut last = picture;
    let halve = |view| {
        let level = graph.import("pyramid", view);
        screen.pass(graph, "bloom down", &pipelines.bloom_down, &[last], level);
        last = level;
        level
    };
    pyramid.iter().map(halve).collect()
}

/// Joins the levels made by [`halve`] of a picture of `size`. Returns the light
/// to spread over it, in half of its size.
pub(crate) fn join<'f>(
    graph: &mut Graph<'f>,
    screen: Screen<'f>,
    pipelines: &'f Pipelines,
    levels: &[TextureId],
    size: (u32, u32),
) -> Option<TextureId> {
    let mut finer = levels.iter().zip(pyramid_sizes(size)).rev();
    let (&smallest, _) = finer.next()?;
    Some(finer.fold(smallest, |wider, (&level, size)| {
        let joined = graph.texture(TextureSpec {
            label: "bloom",
            size,
            format: HDR_FORMAT,
            samples: 1,
        });
        let inputs = [wider, level];
        screen.pass(graph, "bloom up", &pipelines.bloom_up, &inputs, joined);
        joined
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pyramids_fit_every_size() {
        assert_eq!(pyramid_sizes((1, 1)), [(1, 1)]);
        assert_eq!(pyramid_sizes((1, 64)), [(1, 32)]);
        assert_eq!(pyramid_sizes((9, 5)), [(4, 2), (2, 1)]);
        let window = pyramid_sizes((2560, 1440));
        assert_eq!((window.len(), window[5]), (6, (40, 22)));
    }
}
