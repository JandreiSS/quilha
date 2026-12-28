use std::fmt;
use std::str::FromStr;

/// Where the light that does not come straight from a lamp or the sun is from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Lighting {
    /// From [`Scene::light`](crate::Scene::light), worked out ahead of time, and
    /// from what the picture itself shows. Runs on any GPU.
    #[default]
    Baked,
    /// From rays traced in every frame, so it follows whatever moves or changes.
    /// Only for GPUs where [`Gpu::no_ray_tracing`](crate::Gpu::no_ray_tracing) is
    /// `None`; the others go on as [`Lighting::Baked`].
    Traced,
}

impl Lighting {
    pub const ALL: [Self; 2] = [Self::Baked, Self::Traced];

    /// As written in the command line and in files.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Baked => "baked",
            Self::Traced => "traced",
        }
    }
}

impl fmt::Display for Lighting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Lighting {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|lighting| lighting.name() == name)
            .ok_or_else(|| format!("there is no lighting called {name}. Use baked or traced"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_both_ways() {
        for lighting in Lighting::ALL {
            assert_eq!(lighting.name().parse(), Ok(lighting));
        }
        assert!("Traced".parse::<Lighting>().unwrap_err().contains("baked"));
    }
}
