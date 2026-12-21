// @generated automatically by Diesel CLI.

diesel::table! {
    accounts (id) {
        id -> BigInt,
        provider -> Text,
        email -> Text,
        display_name -> Nullable<Text>,
        scopes -> Text,
        status -> Text,
        created_at -> BigInt,
        updated_at -> BigInt,
        avatar -> Nullable<Binary>,
    }
}

diesel::table! {
    bodies (message_id) {
        message_id -> BigInt,
        text -> Nullable<Text>,
        html -> Nullable<Text>,
        raw_size -> BigInt,
        attachments_known -> Bool,
    }
}

diesel::table! {
    contacts (account_id, email_key) {
        account_id -> BigInt,
        email_key -> Text,
        email -> Text,
        name -> Nullable<Text>,
        use_count -> BigInt,
        sent_count -> BigInt,
        last_used_at -> BigInt,
    }
}

diesel::table! {
    draft_attachments (id) {
        id -> BigInt,
        draft_id -> BigInt,
        position -> BigInt,
        name -> Text,
        mime_type -> Text,
        size -> BigInt,
        file -> Text,
    }
}

diesel::table! {
    drafts (id) {
        id -> BigInt,
        account_id -> BigInt,
        to_addrs -> Text,
        cc_addrs -> Text,
        bcc_addrs -> Text,
        subject -> Text,
        body_json -> Text,
        reply_thread -> Nullable<Text>,
        in_reply_to -> Nullable<Text>,
        references_header -> Nullable<Text>,
        updated_at -> BigInt,
        signature_id -> Nullable<BigInt>,
    }
}

diesel::table! {
    labels (id) {
        id -> BigInt,
        account_id -> BigInt,
        remote_id -> Text,
        name -> Text,
        kind -> Text,
        unread_count -> BigInt,
        color -> Nullable<Text>,
    }
}

diesel::table! {
    message_attachments (message_id, position) {
        message_id -> BigInt,
        position -> BigInt,
        name -> Text,
        mime_type -> Text,
        size -> BigInt,
        inline -> Bool,
    }
}

diesel::table! {
    message_labels (message_id, label_id) {
        message_id -> BigInt,
        label_id -> BigInt,
    }
}

diesel::table! {
    messages (id) {
        id -> BigInt,
        account_id -> BigInt,
        thread_id -> BigInt,
        remote_id -> Text,
        from_addr -> Text,
        to_addrs -> Text,
        subject -> Text,
        date -> BigInt,
        snippet -> Text,
        size -> BigInt,
        has_body -> Bool,
        cc_addrs -> Nullable<Text>,
        reply_to -> Nullable<Text>,
        message_id_header -> Nullable<Text>,
        references_header -> Nullable<Text>,
        has_attachments -> Bool,
    }
}

diesel::table! {
    settings (key) {
        key -> Text,
        value -> Text,
        updated_at -> BigInt,
    }
}

diesel::table! {
    signatures (id) {
        id -> BigInt,
        account_id -> BigInt,
        name -> Text,
        body_json -> Text,
        default_new -> Bool,
        default_reply -> Bool,
        updated_at -> BigInt,
    }
}

diesel::table! {
    sync_state (account_id) {
        account_id -> BigInt,
        history_id -> Nullable<Text>,
        last_full_sync_at -> Nullable<BigInt>,
        last_error -> Nullable<Text>,
        full_sync_history_id -> Nullable<Text>,
    }
}

diesel::table! {
    threads (id) {
        id -> BigInt,
        account_id -> BigInt,
        remote_id -> Text,
        subject -> Text,
        snippet -> Text,
        last_message_at -> BigInt,
        unread -> Bool,
        starred -> Bool,
        sender -> Text,
        recipients -> Text,
        has_attachments -> Bool,
    }
}

diesel::joinable!(bodies -> messages (message_id));
diesel::joinable!(contacts -> accounts (account_id));
diesel::joinable!(draft_attachments -> drafts (draft_id));
diesel::joinable!(drafts -> accounts (account_id));
diesel::joinable!(drafts -> signatures (signature_id));
diesel::joinable!(labels -> accounts (account_id));
diesel::joinable!(message_attachments -> messages (message_id));
diesel::joinable!(message_labels -> labels (label_id));
diesel::joinable!(message_labels -> messages (message_id));
diesel::joinable!(messages -> accounts (account_id));
diesel::joinable!(messages -> threads (thread_id));
diesel::joinable!(signatures -> accounts (account_id));
diesel::joinable!(sync_state -> accounts (account_id));
diesel::joinable!(threads -> accounts (account_id));

diesel::allow_tables_to_appear_in_same_query!(
    accounts,
    bodies,
    contacts,
    draft_attachments,
    drafts,
    labels,
    message_attachments,
    message_labels,
    messages,
    settings,
    signatures,
    sync_state,
    threads,
);
