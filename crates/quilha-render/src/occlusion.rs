//! Darkens corners and creases, where less light from around arrives.

use crate::graph::{Graph, TextureId, TextureSpec};
use crate::pipelines::{OCCLUSION_FORMAT, Pipelines};
use crate::screen::Screen;

/// Finds how much light from around reaches each pixel of a picture of `size`,
/// from what the prepass drew.
pub(crate) fn passes<'f>(
    graph: &mut Graph<'f>,
    screen: Screen<'f>,
    pipelines: &'f Pipelines,
    size: (u32, u32),
    [depth, normals]: [TextureId; 2],
) -> TextureId {
    let [noisy, smooth] = ["noisy occlusion", "occlusion"].map(|label| {
        graph.texture(TextureSpec {
            label,
            size,
            format: OCCLUSION_FORMAT,
            samples: 1,
        })
    });
    let found = &pipelines.occlusion;
    screen.pass(graph, "occlusion", found, &[depth, normals], noisy);
    let blur = &pipelines.occlusion_blur;
    let inputs = [depth, normals, noisy];
    screen.pass(graph, "occlusion blur", blur, &inputs, smooth);
    smooth
}
