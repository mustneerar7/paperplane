-- Whether any message of the thread is starred, kept up to date like `unread`.
ALTER TABLE threads ADD COLUMN starred BOOLEAN NOT NULL DEFAULT 0;

UPDATE threads SET starred = 1 WHERE id IN (
    SELECT m.thread_id FROM messages m
    JOIN message_labels ml ON ml.message_id = m.id
    JOIN labels l ON l.id = ml.label_id AND l.remote_id = 'STARRED'
);
