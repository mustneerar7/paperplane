use std::sync::Arc;

use futures::future::try_join_all;
use paperplane_core::{
    AccessTokens, AccountId, CoreResult, LabelKind, MailProvider, NewLabel, ProviderFuture,
    ProviderKind, SystemLabel,
};

use crate::api::{GmailApi, GmailLabel, Mailbox};

impl MailProvider for GmailApi {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gmail
    }

    fn list_labels(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
    ) -> ProviderFuture<Vec<NewLabel>> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move { labels_with_counts(&mailbox).await })
    }
}

async fn labels_with_counts(mailbox: &Mailbox) -> CoreResult<Vec<NewLabel>> {
    let labels = mailbox.labels().await?;
    let counted = try_join_all(labels.into_iter().map(|label| async move {
        if needs_count(&label) {
            // `None` when the label was deleted since it was listed.
            mailbox.label(&label.id).await
        } else {
            Ok(Some(label))
        }
    }))
    .await?;
    Ok(counted.into_iter().flatten().map(new_label).collect())
}

// The list has no counts, and each one costs a request, so ask only for labels that show one.
fn needs_count(label: &GmailLabel) -> bool {
    kind(label) == LabelKind::User
        || matches!(
            SystemLabel::from_remote_id(&label.id),
            Some(SystemLabel::Inbox | SystemLabel::Unread)
        )
}

fn kind(label: &GmailLabel) -> LabelKind {
    if label.kind == "system" {
        LabelKind::System
    } else {
        LabelKind::User
    }
}

fn new_label(label: GmailLabel) -> NewLabel {
    NewLabel {
        kind: kind(&label),
        remote_id: label.id,
        name: label.name,
        unread_count: label.messages_unread.unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use paperplane_core::CoreError;
    use wiremock::MockServer;

    use super::*;
    use crate::test_util::{FakeTokens, api_for, mount};

    async fn list(server: &MockServer) -> CoreResult<Vec<NewLabel>> {
        api_for(server)
            .list_labels(AccountId::new(1), Arc::new(FakeTokens::default()))
            .await
    }

    #[tokio::test]
    async fn inbox_unread_and_user_labels_get_their_counts() {
        let server = MockServer::start().await;
        mount(
            &server,
            "GET",
            "/me/labels",
            200,
            r#"{"labels":[
                {"id":"INBOX","name":"INBOX","type":"system"},
                {"id":"UNREAD","name":"UNREAD","type":"system"},
                {"id":"CATEGORY_SOCIAL","name":"CATEGORY_SOCIAL","type":"system"},
                {"id":"Label_7","name":"Receipts","type":"user"},
                {"id":"Label_8","name":"Deleted meanwhile","type":"user"}]}"#,
        )
        .await;
        for (id, kind, unread) in [
            ("INBOX", "system", 4),
            ("UNREAD", "system", 9),
            ("Label_7", "user", 2),
        ] {
            mount(
                &server,
                "GET",
                &format!("/me/labels/{id}"),
                200,
                &format!(
                    r#"{{"id":"{id}","name":"{id}","type":"{kind}","messagesUnread":{unread}}}"#
                ),
            )
            .await;
        }

        let labels = list(&server).await.unwrap();

        let got: Vec<_> = labels
            .iter()
            .map(|l| (l.remote_id.as_str(), l.kind, l.unread_count))
            .collect();
        assert_eq!(
            got,
            [
                ("INBOX", LabelKind::System, 4),
                ("UNREAD", LabelKind::System, 9),
                ("CATEGORY_SOCIAL", LabelKind::System, 0),
                ("Label_7", LabelKind::User, 2),
            ]
        );
    }

    #[tokio::test]
    async fn a_reply_without_labels_is_an_error() {
        let server = MockServer::start().await;
        mount(&server, "GET", "/me/labels", 200, "{}").await;
        let result = list(&server).await;
        assert!(matches!(result, Err(CoreError::Network(_))), "{result:?}");
    }
}
