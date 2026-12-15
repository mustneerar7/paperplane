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
    settings (key) {
        key -> Text,
        value -> Text,
        updated_at -> BigInt,
    }
}

diesel::allow_tables_to_appear_in_same_query!(accounts, settings,);
