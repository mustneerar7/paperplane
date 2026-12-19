-- The files on drafts, and the list of files in each received message.

CREATE TABLE draft_attachments (
    id        INTEGER PRIMARY KEY NOT NULL,
    draft_id  BIGINT NOT NULL REFERENCES drafts (id) ON DELETE CASCADE,
    -- Grows with each file added to the draft, and may have gaps.
    position  BIGINT NOT NULL,
    name      TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    size      BIGINT NOT NULL,
    -- The name of the file in the `attachments` folder that has the content.
    file      TEXT NOT NULL
);

CREATE UNIQUE INDEX draft_attachments_by_draft ON draft_attachments (draft_id, position);

-- Without the content, which the provider still has.
CREATE TABLE message_attachments (
    message_id BIGINT NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    -- Which of the message's attachment parts this is, from 0.
    position   BIGINT NOT NULL,
    name       TEXT NOT NULL,
    mime_type  TEXT NOT NULL,
    size       BIGINT NOT NULL,
    inline     BOOLEAN NOT NULL,
    PRIMARY KEY (message_id, position)
) WITHOUT ROWID;

-- 0 for a body stored before its message was searched for files.
ALTER TABLE bodies ADD COLUMN attachments_known BOOLEAN NOT NULL DEFAULT 0;
