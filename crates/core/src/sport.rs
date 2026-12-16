//! One short list of sports for what each source calls its own way.

/// What was done. The source's own name is kept with the recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sport {
    /// Running, on any surface.
    Run,
    /// Hiking, mountaineering included.
    Hike,
    /// Walking.
    Walk,
    /// Cycling, on any bike.
    Ride,
    /// Swimming.
    Swim,
    /// Rowing.
    Row,
    /// Skiing and snowboarding with lifts.
    Ski,
    /// Skiing under your own power.
    SkiTour,
    /// Snowshoeing.
    Snowshoe,
    /// Climbing and bouldering.
    Climb,
    /// Strength training.
    Strength,
    /// Yoga, stretching and the like.
    Mobility,
    /// Indoor cardio that is none of the above.
    Cardio,
    /// Anything else.
    Other,
}

/// Parts of names, in the order they are tried: `cross_country_skiing` has
/// to be found before `skiing`.
const NAMES: &[(&str, Sport)] = &[
    ("cross_country_ski", Sport::SkiTour),
    ("skate_ski", Sport::SkiTour),
    ("backcountry", Sport::SkiTour),
    ("snow_shoe", Sport::Snowshoe),
    ("snowshoe", Sport::Snowshoe),
    ("ski", Sport::Ski),
    ("snowboard", Sport::Ski),
    ("running", Sport::Run),
    ("cycling", Sport::Ride),
    ("biking", Sport::Ride),
    ("bike_bootcamp", Sport::Cardio),
    ("hiking", Sport::Hike),
    ("mountaineering", Sport::Hike),
    ("walking", Sport::Walk),
    ("swimming", Sport::Swim),
    ("rowing", Sport::Row),
    // Peloton's own name for its rower classes.
    ("caesar", Sport::Row),
    ("climbing", Sport::Climb),
    ("bouldering", Sport::Climb),
    ("strength", Sport::Strength),
    ("yoga", Sport::Mobility),
    ("pilates", Sport::Mobility),
    ("stretching", Sport::Mobility),
    ("cardio", Sport::Cardio),
    ("hiit", Sport::Cardio),
    ("elliptical", Sport::Cardio),
    ("stair", Sport::Cardio),
    ("circuit", Sport::Cardio),
];

impl Sport {
    /// Every sport there is.
    pub const ALL: [Self; 14] = [
        Self::Run,
        Self::Hike,
        Self::Walk,
        Self::Ride,
        Self::Swim,
        Self::Row,
        Self::Ski,
        Self::SkiTour,
        Self::Snowshoe,
        Self::Climb,
        Self::Strength,
        Self::Mobility,
        Self::Cardio,
        Self::Other,
    ];

    /// Finds the sport for a source's own name.
    #[must_use]
    pub fn from_source(name: &str) -> Self {
        NAMES
            .iter()
            .find(|(part, _)| name.contains(part))
            .map_or(Self::Other, |(_, sport)| *sport)
    }

    /// The name used in the records.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Hike => "hike",
            Self::Walk => "walk",
            Self::Ride => "ride",
            Self::Swim => "swim",
            Self::Row => "row",
            Self::Ski => "ski",
            Self::SkiTour => "ski_tour",
            Self::Snowshoe => "snowshoe",
            Self::Climb => "climb",
            Self::Strength => "strength",
            Self::Mobility => "mobility",
            Self::Cardio => "cardio",
            Self::Other => "other",
        }
    }

    /// Whether two sources could mean the same session by these two. People
    /// start a hike as a walk, and a strength class as cardio. `Other`
    /// matches only itself: it says too little to merge on.
    pub(crate) fn fits(self, other: Self) -> bool {
        const ON_FOOT: [Sport; 3] = [Sport::Run, Sport::Hike, Sport::Walk];
        const STUDIO: [Sport; 3] = [Sport::Strength, Sport::Mobility, Sport::Cardio];
        self == other
            || [ON_FOOT, STUDIO]
                .iter()
                .any(|group| group.contains(&self) && group.contains(&other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_names_find_their_sport() {
        for (name, sport) in [
            ("trail_running", Sport::Run),
            ("treadmill_running", Sport::Run),
            ("indoor_cycling", Sport::Ride),
            ("mountain_biking", Sport::Ride),
            ("resort_skiing_snowboarding_ws", Sport::Ski),
            ("cross_country_skiing_ws", Sport::SkiTour),
            ("backcountry_skiing", Sport::SkiTour),
            ("snow_shoe_ws", Sport::Snowshoe),
            ("lap_swimming", Sport::Swim),
            ("strength_training", Sport::Strength),
            ("stretching", Sport::Mobility),
            ("something_new", Sport::Other),
        ] {
            assert_eq!(Sport::from_source(name), sport, "{name}");
        }
    }
}
