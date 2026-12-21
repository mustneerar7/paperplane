use gpui::{Rgba, SharedString};
use paperplane_core::{Label, SystemLabel};

use crate::views::components::{IconName, NavIcon};

/// How a label appears in the sidebar. Lower ranks come first.
pub(crate) struct LabelLook {
    pub(crate) name: SharedString,
    pub(crate) icon: NavIcon,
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
            let color = label
                .color
                .as_deref()
                .and_then(|hex| Rgba::try_from(hex).ok());
            return LabelLook {
                name: label.name.clone().into(),
                icon: NavIcon::Dot(color.map(Into::into)),
                rank: 8,
            };
        }
    };
    LabelLook {
        name: name.into(),
        icon: icon.into(),
        rank,
    }
}

#[cfg(test)]
mod tests {
    use gpui::rgb;
    use paperplane_core::{LabelId, LabelKind};

    use super::*;

    fn label(remote_id: &str, kind: LabelKind, color: Option<&str>) -> Label {
        Label {
            id: LabelId::new(1),
            remote_id: remote_id.to_owned(),
            name: remote_id.to_owned(),
            kind,
            unread_count: 0,
            color: color.map(str::to_owned),
        }
    }

    #[test]
    fn user_labels_show_a_dot_in_their_color() {
        let icon = |remote_id, kind, color| label_look(&label(remote_id, kind, color)).icon;
        assert_eq!(
            icon("Label_1", LabelKind::User, Some("#16a766")),
            NavIcon::Dot(Some(rgb(0x16a766).into()))
        );
        assert_eq!(icon("Label_2", LabelKind::User, None), NavIcon::Dot(None));
        assert_eq!(
            icon("Label_3", LabelKind::User, Some("not a color")),
            NavIcon::Dot(None)
        );
        assert_eq!(
            icon("INBOX", LabelKind::System, None),
            NavIcon::Icon(IconName::Tray)
        );
    }
}
