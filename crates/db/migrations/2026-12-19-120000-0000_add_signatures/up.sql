CREATE TABLE signatures (
    id            INTEGER PRIMARY KEY NOT NULL,
    account_id    BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    -- The same JSON as a draft's body.
    body_json     TEXT NOT NULL,
    default_new   BOOLEAN NOT NULL DEFAULT 0,
    default_reply BOOLEAN NOT NULL DEFAULT 0,
    updated_at    BIGINT NOT NULL
);

CREATE INDEX signatures_by_account ON signatures (account_id);

-- An account has at most one default for each kind of message.
CREATE UNIQUE INDEX signatures_default_new ON signatures (account_id) WHERE default_new;
CREATE UNIQUE INDEX signatures_default_reply ON signatures (account_id) WHERE default_reply;

ALTER TABLE drafts ADD COLUMN signature_id BIGINT REFERENCES signatures (id) ON DELETE SET NULL;
