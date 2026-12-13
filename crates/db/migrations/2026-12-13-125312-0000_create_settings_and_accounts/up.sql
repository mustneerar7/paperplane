-- Schema v1: settings for M0, accounts ready for M1.
-- Times are unix milliseconds. They are BIGINT so Diesel maps them to i64: INTEGER would
-- become i32, which overflows. SQLite stores both the same way.
-- No tokens or secrets are stored in any table: they live in the Keychain.

CREATE TABLE settings (
    key        TEXT PRIMARY KEY NOT NULL,
    value      TEXT NOT NULL,
    updated_at BIGINT NOT NULL
);

CREATE TABLE accounts (
    -- Exactly "INTEGER PRIMARY KEY" so SQLite makes it the rowid alias.
    id           INTEGER PRIMARY KEY NOT NULL,
    provider     TEXT NOT NULL,
    email        TEXT NOT NULL,
    display_name TEXT,
    -- Granted OAuth scopes, separated by spaces.
    scopes       TEXT NOT NULL,
    status       TEXT NOT NULL DEFAULT 'active',
    created_at   BIGINT NOT NULL,
    updated_at   BIGINT NOT NULL,
    UNIQUE (provider, email)
);
