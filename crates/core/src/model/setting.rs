/// A known settings key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingKey {
    Counter,
    Appearance,
    ShowsPreviews,
    LabelsExpanded,
    AutomaticUpdates,
}

impl SettingKey {
    /// The stable string stored in the database;
    /// never change an existing value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Counter => "counter",
            Self::Appearance => "appearance",
            Self::ShowsPreviews => "shows_previews",
            Self::LabelsExpanded => "labels_expanded",
            Self::AutomaticUpdates => "automatic_updates",
        }
    }
}

/// Light or dark, as the user last picked it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    /// The stable string stored in the database;
    /// never change an existing value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
}
