-- Gmail's outline of a message tells whether it has files, before its body is downloaded.
ALTER TABLE messages ADD COLUMN has_attachments BOOLEAN NOT NULL DEFAULT 0;
-- Kept up to date like `unread`: whether any message has files, by its stored attachments once
-- its body is downloaded and by `messages.has_attachments` before that.
ALTER TABLE threads ADD COLUMN has_attachments BOOLEAN NOT NULL DEFAULT 0;

UPDATE threads SET has_attachments = EXISTS (
    SELECT 1 FROM messages m
    JOIN message_attachments a ON a.message_id = m.id AND NOT a.inline
    WHERE m.thread_id = threads.id
);
