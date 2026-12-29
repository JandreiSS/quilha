use std::fmt;
use std::str::FromStr;

/// How many of the pixels of a picture are drawn in 3D. The others are found
/// from the pictures before, which show the scene from a fraction of a pixel to
/// the side. What goes over the picture, as text does, is always whole.
///
/// The shares are the ones that DLSS and FSR use, for them to be compared.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Resolution {
    /// All of them.
    #[default]
    Native,
    /// 67% of each side, 44% of the pixels.
    Quality,
    /// 58% of each side, a third of the pixels.
    Balanced,
    /// Half of each side, a quarter of the pixels.
    Performance,
}

impl Resolution {
    pub const ALL: [Self; 4] = [
        Self::Native,
        Self::Quality,
        Self::Balanced,
        Self::Performance,
    ];

    /// As written in the command line and in files.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Quality => "quality",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }

    /// Of each side of the picture.
    pub const fn percent(self) -> u32 {
        match self {
            Self::Native => 100,
            Self::Quality => 67,
            Self::Balanced => 58,
            Self::Performance => 50,
        }
    }

    /// Pixels drawn for a picture of `size`.
    pub fn drawn(self, size: (u32, u32)) -> (u32, u32) {
        let part = match self {
            Self::Native => return size,
            Self::Quality => 2.0 / 3.0,
            Self::Balanced => 0.58,
            Self::Performance => 0.5,
        };
        let side = |side: u32| ((f64::from(side) * part).round() as u32).max(1);
        (side(size.0), side(size.1))
    }

    /// Places in a drawn pixel that a picture takes before it repeats them: as
    /// many for each pixel of the final one as [`Resolution::Native`] would need,
    /// from what the guides of DLSS and FSR ask for.
    pub(crate) const fn places(self) -> u32 {
        match self {
            // See `jitter`.
            Self::Native => 16,
            Self::Quality => 18,
            Self::Balanced => 24,
            Self::Performance => 32,
        }
    }
}

impl fmt::Display for Resolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Resolution {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|resolution| resolution.name() == name)
            .ok_or_else(|| {
                let names = Self::ALL.map(Self::name).join(", ");
                format!("there is no resolution called {name}. Use one of: {names}")
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_both_ways() {
        for resolution in Resolution::ALL {
            assert_eq!(resolution.name().parse(), Ok(resolution));
        }
        let error = "50".parse::<Resolution>().unwrap_err();
        assert!(error.contains("performance"), "{error}");
    }

    #[test]
    fn each_draws_its_part_and_never_nothing() {
        let size = (2560, 1440);
        let drawn = Resolution::ALL.map(|resolution| resolution.drawn(size));
        assert_eq!(drawn, [size, (1707, 960), (1485, 835), (1280, 720)]);
        for resolution in Resolution::ALL {
            assert_eq!(resolution.drawn((1, 1)), (1, 1));
            let side = resolution.drawn((1000, 1000)).0;
            assert_eq!((side + 5) / 10, resolution.percent());
        }
    }
}
