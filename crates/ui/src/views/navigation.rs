use gpui::Action;

use crate::actions::{ShowAccounts, ShowDrafts, ShowImportant, ShowInbox, ShowSent};
use crate::views::components::IconName;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Inbox,
    Sent,
    Important,
    Drafts,
    Accounts,
}

impl Page {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 5] = [
        Self::Inbox,
        Self::Sent,
        Self::Important,
        Self::Drafts,
        Self::Accounts,
    ];

    pub(crate) const MAILBOXES: [Self; 4] =
        [Self::Inbox, Self::Sent, Self::Important, Self::Drafts];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Inbox => "Inbox",
            Self::Sent => "Sent",
            Self::Important => "Important",
            Self::Drafts => "Drafts",
            Self::Accounts => "Accounts",
        }
    }

    pub(crate) fn icon(self) -> IconName {
        match self {
            Self::Inbox => IconName::Tray,
            Self::Sent => IconName::PaperPlaneTilt,
            Self::Important => IconName::TagChevron,
            Self::Drafts => IconName::NotePencil,
            Self::Accounts => IconName::UserCircle,
        }
    }

    pub(crate) fn nav_id(self) -> &'static str {
        match self {
            Self::Inbox => "nav-inbox",
            Self::Sent => "nav-sent",
            Self::Important => "nav-important",
            Self::Drafts => "nav-drafts",
            Self::Accounts => "nav-accounts",
        }
    }

    pub(crate) fn action(self) -> Box<dyn Action> {
        match self {
            Self::Inbox => Box::new(ShowInbox),
            Self::Sent => Box::new(ShowSent),
            Self::Important => Box::new(ShowImportant),
            Self::Drafts => Box::new(ShowDrafts),
            Self::Accounts => Box::new(ShowAccounts),
        }
    }
}
