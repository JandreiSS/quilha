//! Air that glows where light crosses it and hides what is far.

use crate::graph::{Graph, TextureId, TextureSpec};
use crate::pipelines::{HDR_FORMAT, Pipelines};
use crate::screen::Screen;

/// Puts the fog over `picture`, whose size is `size`. `lit` has everything the
/// scene shaders read in place of the globals.
pub(crate) fn passes<'f>(
    graph: &mut Graph<'f>,
    screen: Screen<'f>,
    lit: &'f wgpu::BindGroup,
    pipelines: &'f Pipelines,
    size: (u32, u32),
    [depth, picture]: [TextureId; 2],
) {
    let fog = graph.texture(TextureSpec {
        label: "fog",
        size: (size.0.div_ceil(2), size.1.div_ceil(2)),
        format: HDR_FORMAT,
        samples: 1,
    });
    let lit = Screen {
        globals: lit,
        ..screen
    };
    lit.pass(graph, "fog", &pipelines.fog, &[depth], fog);
    let blend = &pipelines.fog_blend;
    screen.pass(graph, "fog blend", blend, &[depth, fog], picture);
}
