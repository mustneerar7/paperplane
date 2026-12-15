use gpui::SharedString;
use paperplane_core::{Label, SystemLabel};

use crate::views::components::IconName;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Mail,
    Accounts,
}

/// How a label appears in the sidebar. Lower ranks come first.
pub(crate) struct LabelLook {
    pub(crate) name: SharedString,
    pub(crate) icon: IconName,
    pub(crate) rank: u8,
}

pub(crate) fn label_look(label: &Label) -> LabelLook {
    let (name, icon, rank) = match label.system() {
        Some(SystemLabel::Inbox) => ("Inbox", IconName::Tray, 0),
        Some(SystemLabel::Unread) => ("Unread", IconName::EnvelopeSimple, 1),
        Some(SystemLabel::Starred) => ("Starred", IconName::Star, 2),
        Some(SystemLabel::Important) => ("Important", IconName::TagChevron, 3),
        Some(SystemLabel::Sent) => ("Sent", IconName::PaperPlaneTilt, 4),
        Some(SystemLabel::Draft) => ("Drafts", IconName::NotePencil, 5),
        Some(SystemLabel::Spam) => ("Spam", IconName::WarningOctagon, 6),
        Some(SystemLabel::Trash) => ("Trash", IconName::Trash, 7),
        None => {
            return LabelLook {
                name: label.name.clone().into(),
                icon: IconName::Tag,
                rank: 8,
            };
        }
    };
    LabelLook {
        name: name.into(),
        icon,
        rank,
    }
}
