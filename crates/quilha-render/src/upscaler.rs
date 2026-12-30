use std::fmt;
use std::str::FromStr;

use quilha_experimental::dlss::{Dlss, Library, Picture};

use crate::temporal::Moment;
use crate::{Gpu, Resolution};

/// Who joins the pictures so far in one, with all of its pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Upscaler {
    /// Quilha. Runs on any GPU.
    #[default]
    Own,
    /// The DLSS of NVIDIA, which was trained to do it. Only for programs built with
    /// it and GPUs where [`Gpu::no_dlss`] is `None`; the others go on as
    /// [`Upscaler::Own`]. A picture of its own, as of a capture, never uses it: it
    /// does not promise to give the same one twice.
    Dlss,
}

impl Upscaler {
    pub const ALL: [Self; 2] = [Self::Own, Self::Dlss];

    /// As written in the command line and in files.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::Dlss => "dlss",
        }
    }
}

impl fmt::Display for Upscaler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Upscaler {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|upscaler| upscaler.name() == name)
            .ok_or_else(|| format!("there is no upscaler called {name}. Use own or dlss"))
    }
}

/// What a [`Dlss`] is made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Frame {
    drawn: (u32, u32),
    output: (u32, u32),
}

/// The textures of a picture for DLSS.
pub(crate) struct Textures<'a> {
    pub color: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    pub motion: &'a wgpu::TextureView,
    pub output: &'a wgpu::TextureView,
}

/// What DLSS did not work for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    /// It may still work for others, as of another size.
    Of(Frame),
    All,
}

/// DLSS, opened when it is first needed.
#[derive(Default)]
pub(crate) struct DlssUpscaler {
    library: Option<Library>,
    dlss: Option<(Frame, Dlss)>,
    /// What failed is not tried again.
    failure: Option<Failure>,
    /// The last one that went to the log.
    reported: Option<Failure>,
    /// Makes the next picture fail, as if the library had refused it.
    #[cfg(all(test, feature = "dlss"))]
    pub breaks: bool,
}

impl DlssUpscaler {
    /// Smaller pictures are refused by the library.
    const SMALLEST: (u32, u32) = (64, 32);

    /// Gets ready for a picture. Returns whether DLSS can draw it, and says why not
    /// in the log, once.
    pub fn prepare(&mut self, gpu: &Gpu, output: (u32, u32), resolution: Resolution) -> bool {
        if output.0 < Self::SMALLEST.0 || output.1 < Self::SMALLEST.1 {
            return false;
        }
        let frame = Frame {
            drawn: resolution.drawn(output),
            output,
        };
        if let Some(reason) = gpu.no_dlss() {
            self.fail(Failure::All, reason);
        }
        if let Some(failure) = &self.failure {
            if [Failure::All, Failure::Of(frame)].contains(failure) {
                return false;
            }
            self.failure = None;
        }
        if self.dlss.as_ref().is_some_and(|(of, _)| *of == frame) {
            return true;
        }
        // It waits for the GPU to be done with the last one.
        self.dlss = None;
        match self.open(gpu, frame) {
            Ok(dlss) => self.dlss = Some((frame, dlss)),
            Err(reason) => {
                // Without a library there is nothing for any size.
                let failure = match self.library {
                    Some(_) => Failure::Of(frame),
                    None => Failure::All,
                };
                self.fail(failure, &reason);
            }
        }
        self.dlss.is_some()
    }

    fn fail(&mut self, failure: Failure, reason: &str) {
        // Once for some size, and once if it is over for all of them.
        let is_news = match self.reported {
            None => true,
            Some(Failure::Of(_)) => failure == Failure::All,
            Some(Failure::All) => false,
        };
        if is_news {
            self.reported = Some(failure);
            tracing::warn!("no DLSS, so Quilha enlarges the picture: {reason}");
        }
        self.failure = Some(failure);
    }

    fn open(&mut self, gpu: &Gpu, frame: Frame) -> Result<Dlss, String> {
        let library = match self.library.take() {
            Some(library) => library,
            None => Library::open(&gpu.device)?,
        };
        let library = self.library.insert(library);
        let [drawn, output] = [frame.drawn, frame.output].map(<[u32; 2]>::from);
        Dlss::new(library, &gpu.device, &gpu.queue, drawn, output)
    }

    /// Records the picture, to go to the queue right after `before`. On `None`, DLSS
    /// is over and the picture has to be drawn again without it.
    pub fn record(
        &mut self,
        gpu: &Gpu,
        textures: &Textures<'_>,
        moment: &Moment,
        before: &mut wgpu::CommandEncoder,
    ) -> Option<wgpu::CommandBuffer> {
        let (frame, dlss) = self.dlss.as_mut()?;
        let picture = Picture {
            color: textures.color,
            depth: textures.depth,
            motion: textures.motion,
            output: textures.output,
            jitter: jitter_in_pixels(moment.jitter.to_array(), frame.drawn),
            reset: !moment.has_last,
        };
        let recorded = dlss.record(&gpu.adapter, &picture, before);
        #[cfg(all(test, feature = "dlss"))]
        let recorded = match self.breaks {
            true => Err("it was broken by a test".to_owned()),
            false => recorded,
        };
        match recorded {
            Ok(commands) => Some(commands),
            Err(reason) => {
                self.fail(Failure::All, &reason);
                self.rest();
                None
            }
        }
    }

    /// Frees what it holds, for as long as it is not used.
    pub fn rest(&mut self) {
        self.dlss = None;
        self.library = None;
    }
}

/// To the right and down, from clip space, where up is positive.
fn jitter_in_pixels([x, y]: [f32; 2], (width, height): (u32, u32)) -> [f32; 2] {
    [x * width as f32 / 2.0, -y * height as f32 / 2.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_both_ways() {
        for upscaler in Upscaler::ALL {
            assert_eq!(upscaler.name().parse(), Ok(upscaler));
        }
        assert!("DLSS".parse::<Upscaler>().unwrap_err().contains("own"));
    }

    #[test]
    fn jitter_goes_right_and_down_in_pixels() {
        let clip = [1.0 / 200.0, 1.0 / 50.0];
        assert_eq!(jitter_in_pixels(clip, (200, 50)), [0.5, -0.5]);
    }
}
