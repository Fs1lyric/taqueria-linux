//! Media aspect ratios.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aspect {
    Square,
    Portrait,
    Landscape,
    Story,
    /// A real photo's own width / height (live data).
    Exact(f32),
}

impl Aspect {
    /// width / height
    pub fn ratio(self) -> f32 {
        match self {
            Aspect::Square => 1.0,
            Aspect::Portrait => 4.0 / 5.0,
            Aspect::Landscape => 16.0 / 9.0,
            Aspect::Story => 9.0 / 16.0,
            Aspect::Exact(r) => r,
        }
    }
}
