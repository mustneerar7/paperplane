-- Mail storage: labels, threads, messages, bodies, sync cursors and the search index.
-- `remote_id` is the provider's own id. Missing headers are stored as empty strings.

CREATE TABLE labels (
    id           INTEGER PRIMARY KEY NOT NULL,
    account_id   BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    remote_id    TEXT NOT NULL,
    name         TEXT NOT NULL,
    -- 'system' or 'user'.
    kind         TEXT NOT NULL,
    unread_count BIGINT NOT NULL DEFAULT 0,
    UNIQUE (account_id, remote_id)
);

CREATE TABLE threads (
    id              INTEGER PRIMARY KEY NOT NULL,
    account_id      BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    remote_id       TEXT NOT NULL,
    subject         TEXT NOT NULL,
    snippet         TEXT NOT NULL,
    last_message_at BIGINT NOT NULL,
    unread          BOOLEAN NOT NULL DEFAULT 0,
    UNIQUE (account_id, remote_id)
);

CREATE INDEX threads_by_newest ON threads (account_id, last_message_at DESC);

CREATE TABLE messages (
    id         INTEGER PRIMARY KEY NOT NULL,
    account_id BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    thread_id  BIGINT NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
    remote_id  TEXT NOT NULL,
    from_addr  TEXT NOT NULL,
    to_addrs   TEXT NOT NULL,
    subject    TEXT NOT NULL,
    date       BIGINT NOT NULL,
    snippet    TEXT NOT NULL,
    size       BIGINT NOT NULL,
    has_body   BOOLEAN NOT NULL DEFAULT 0,
    UNIQUE (account_id, remote_id)
);

CREATE INDEX messages_by_thread ON messages (thread_id, date);

CREATE TABLE message_labels (
    message_id BIGINT NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    label_id   BIGINT NOT NULL REFERENCES labels (id) ON DELETE CASCADE,
    PRIMARY KEY (message_id, label_id)
) WITHOUT ROWID;

CREATE INDEX message_labels_by_label ON message_labels (label_id);

-- Kept apart from `messages` so listing mail never reads past large bodies.
CREATE TABLE bodies (
    message_id INTEGER PRIMARY KEY NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    text       TEXT,
    html       TEXT,
    raw_size   BIGINT NOT NULL
);

CREATE TABLE sync_state (
    account_id        INTEGER PRIMARY KEY NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- The provider's opaque cursor. NULL until the first full sync finishes.
    history_id        TEXT,
    last_full_sync_at BIGINT,
    last_error        TEXT
);

-- The rowid is `messages.id`. Cascades do not reach this table, and SQLite reuses ids, so
-- whatever deletes messages or accounts must delete their rows here in the same transaction.
-- contentless_delete: without it a contentless table refuses DELETE.
CREATE VIRTUAL TABLE messages_fts USING fts5 (
    subject,
    from_addr,
    snippet,
    body,
    content = '',
    contentless_delete = 1
);
