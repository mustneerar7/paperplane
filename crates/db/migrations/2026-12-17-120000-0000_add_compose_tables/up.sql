-- Compose: the headers a reply needs, drafts, and the contacts autocomplete suggests.

-- NULL on messages stored before these were synced; empty when the message has none.
ALTER TABLE messages ADD COLUMN cc_addrs TEXT;
ALTER TABLE messages ADD COLUMN reply_to TEXT;
ALTER TABLE messages ADD COLUMN message_id_header TEXT;
ALTER TABLE messages ADD COLUMN references_header TEXT;

CREATE TABLE drafts (
    id                INTEGER PRIMARY KEY NOT NULL,
    account_id        BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- Address lists as header text, such as `"Ruiz, Ana" <ana@example.com>, bo@example.com`.
    to_addrs          TEXT NOT NULL,
    cc_addrs          TEXT NOT NULL,
    bcc_addrs         TEXT NOT NULL,
    subject           TEXT NOT NULL,
    -- The formatted body as JSON, in the format `repo/compose.rs` defines.
    body_json         TEXT NOT NULL,
    -- All three NULL unless the draft is a reply or forward.
    reply_thread      TEXT,
    in_reply_to       TEXT,
    references_header TEXT,
    updated_at        BIGINT NOT NULL
);

CREATE INDEX drafts_by_account ON drafts (account_id, updated_at DESC);

CREATE TABLE contacts (
    account_id   BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- The address in lowercase, so one mailbox written two ways is one contact.
    email_key    TEXT NOT NULL,
    email        TEXT NOT NULL,
    name         TEXT,
    use_count    BIGINT NOT NULL DEFAULT 0,
    sent_count   BIGINT NOT NULL DEFAULT 0,
    last_used_at BIGINT NOT NULL,
    PRIMARY KEY (account_id, email_key)
) WITHOUT ROWID;
