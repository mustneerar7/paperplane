/// A known settings key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingKey {
    Counter,
}

impl SettingKey {
    /// The stable string stored in the database;
    /// never change an existing value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Counter => "counter",
        }
    }
}
