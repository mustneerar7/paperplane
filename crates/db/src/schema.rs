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
    }
}

diesel::joinable!(bodies -> messages (message_id));
diesel::joinable!(labels -> accounts (account_id));
diesel::joinable!(message_labels -> labels (label_id));
diesel::joinable!(message_labels -> messages (message_id));
diesel::joinable!(messages -> accounts (account_id));
diesel::joinable!(messages -> threads (thread_id));
diesel::joinable!(sync_state -> accounts (account_id));
diesel::joinable!(threads -> accounts (account_id));

diesel::allow_tables_to_appear_in_same_query!(
    accounts,
    bodies,
    labels,
    message_labels,
    messages,
    settings,
    sync_state,
    threads,
);
