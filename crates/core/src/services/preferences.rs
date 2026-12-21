use crate::Inner;
use crate::error::CoreResult;
use crate::model::{Appearance, SettingKey};
use crate::runtime::CoreTask;

/// Reads and saves the user's preferences; get one from [`crate::Core::preferences`].
#[derive(Debug, Clone, Copy)]
pub struct PreferencesService<'a> {
    inner: &'a Inner,
}

impl<'a> PreferencesService<'a> {
    pub(crate) fn new(inner: &'a Inner) -> Self {
        Self { inner }
    }

    /// `None` until the user picks one, so the UI can follow the system until then.
    pub fn appearance(&self) -> CoreTask<Option<Appearance>> {
        let settings = self.inner.settings.clone();
        self.inner.runtime.spawn_blocking(move || {
            let Some(raw) = settings.get(SettingKey::Appearance)? else {
                return Ok(None);
            };
            let appearance = Appearance::parse(&raw);
            if appearance.is_none() {
                tracing::warn!(%raw, "stored appearance is unknown; following the system");
            }
            CoreResult::Ok(appearance)
        })
    }

    pub fn set_appearance(&self, appearance: Appearance) -> CoreTask<()> {
        let settings = self.inner.settings.clone();
        self.inner
            .runtime
            .spawn_blocking(move || settings.set(SettingKey::Appearance, appearance.as_str()))
    }

    /// Whether mail lists show the start of each message; they do until the user hides it.
    pub fn shows_previews(&self) -> CoreTask<bool> {
        let settings = self.inner.settings.clone();
        self.inner.runtime.spawn_blocking(move || {
            let raw = settings.get(SettingKey::ShowsPreviews)?;
            CoreResult::Ok(raw.as_deref() != Some("false"))
        })
    }

    pub fn set_shows_previews(&self, shows: bool) -> CoreTask<()> {
        let settings = self.inner.settings.clone();
        self.inner
            .runtime
            .spawn_blocking(move || settings.set(SettingKey::ShowsPreviews, &shows.to_string()))
    }

    /// Whether the sidebar lists the user's own labels; it does until the user collapses them.
    pub fn labels_expanded(&self) -> CoreTask<bool> {
        let settings = self.inner.settings.clone();
        self.inner.runtime.spawn_blocking(move || {
            let raw = settings.get(SettingKey::LabelsExpanded)?;
            CoreResult::Ok(raw.as_deref() != Some("false"))
        })
    }

    pub fn set_labels_expanded(&self, expanded: bool) -> CoreTask<()> {
        let settings = self.inner.settings.clone();
        self.inner
            .runtime
            .spawn_blocking(move || settings.set(SettingKey::LabelsExpanded, &expanded.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use futures::executor::block_on;

    use crate::ports::SettingsRepository;
    use crate::test_support::{
        InMemoryAccounts, InMemoryCompose, InMemoryMail, InMemorySecretStore, InMemorySettings,
        InMemorySyncState,
    };
    use crate::{Core, CoreBuilder, CoreRuntime};

    use super::*;

    fn core() -> (Core, Arc<InMemorySettings>) {
        let settings = Arc::new(InMemorySettings::new());
        let core = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(settings.clone())
            .accounts(Arc::new(InMemoryAccounts::new()))
            .mail(Arc::new(InMemoryMail::new()))
            .compose(Arc::new(InMemoryCompose::new()))
            .sync_state(Arc::new(InMemorySyncState::new()))
            .secrets(Arc::new(InMemorySecretStore::new()))
            .build()
            .unwrap();
        (core, settings)
    }

    #[test]
    fn unset_until_the_user_picks_one() {
        let (core, _) = core();
        assert_eq!(block_on(core.preferences().appearance()), Ok(None));
    }

    #[test]
    fn a_saved_appearance_reads_back() {
        let (core, settings) = core();
        block_on(core.preferences().set_appearance(Appearance::Dark)).unwrap();
        assert_eq!(
            block_on(core.preferences().appearance()),
            Ok(Some(Appearance::Dark))
        );
        assert_eq!(
            settings.get(SettingKey::Appearance),
            Ok(Some("dark".to_owned()))
        );
    }

    #[test]
    fn an_unknown_stored_value_reads_as_unset() {
        let (core, settings) = core();
        settings.set(SettingKey::Appearance, "sepia").unwrap();
        assert_eq!(block_on(core.preferences().appearance()), Ok(None));
    }

    #[test]
    fn previews_show_until_they_are_hidden() {
        let (core, _) = core();
        assert_eq!(block_on(core.preferences().shows_previews()), Ok(true));
        for shows in [false, true] {
            block_on(core.preferences().set_shows_previews(shows)).unwrap();
            assert_eq!(block_on(core.preferences().shows_previews()), Ok(shows));
        }
    }

    #[test]
    fn labels_are_expanded_until_collapsed() {
        let (core, _) = core();
        assert_eq!(block_on(core.preferences().labels_expanded()), Ok(true));
        for expanded in [false, true] {
            block_on(core.preferences().set_labels_expanded(expanded)).unwrap();
            assert_eq!(block_on(core.preferences().labels_expanded()), Ok(expanded));
        }
    }
}
