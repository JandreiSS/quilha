//! Shows on smooth surfaces what is elsewhere in the picture.

use crate::graph::{Graph, TextureId, TextureSpec};
use crate::pipelines::{HDR_FORMAT, Pipelines};
use crate::screen::Screen;

/// What [`passes`] read.
pub(crate) struct Inputs {
    pub depth: TextureId,
    pub normals: TextureId,
    pub motion: TextureId,
    /// The last picture.
    pub history: TextureId,
    /// And its smaller copies, from half of its size down.
    pub pyramid: TextureId,
}

/// Finds what each pixel of a picture of `size` reflects, with how much to trust
/// it in alpha.
pub(crate) fn passes<'f>(
    graph: &mut Graph<'f>,
    screen: Screen<'f>,
    pipelines: &'f Pipelines,
    size: (u32, u32),
    inputs: Inputs,
) -> TextureId {
    let noisy = graph.texture(TextureSpec {
        label: "noisy reflections",
        size,
        format: HDR_FORMAT,
        samples: 1,
    });
    let Inputs {
        depth,
        normals,
        motion,
        history,
        pyramid,
    } = inputs;
    let inputs = [depth, normals, motion, history, pyramid];
    let found = &pipelines.reflections;
    screen.pass(graph, "reflections", found, &inputs, noisy);
    blur(graph, screen, pipelines, size, [depth, normals, noisy])
}

/// Joins the reflections of the pixels around. `inputs` are the depth, the normals
/// and one reflection for each pixel.
pub(crate) fn blur<'f>(
    graph: &mut Graph<'f>,
    screen: Screen<'f>,
    pipelines: &'f Pipelines,
    size: (u32, u32),
    inputs: [TextureId; 3],
) -> TextureId {
    let smooth = graph.texture(TextureSpec {
        label: "reflections",
        size,
        format: HDR_FORMAT,
        samples: 1,
    });
    let blur = &pipelines.reflections_blur;
    screen.pass(graph, "reflections blur", blur, &inputs, smooth);
    smooth
}
