-- Who to name beside a thread's subject, kept up to date like `snippet`: the From of the newest
-- message the account did not write, empty when it wrote them all, and the To of the newest.
ALTER TABLE threads ADD COLUMN sender TEXT NOT NULL DEFAULT '';
ALTER TABLE threads ADD COLUMN recipients TEXT NOT NULL DEFAULT '';

UPDATE threads SET
    sender = coalesce((
        SELECT m.from_addr FROM messages m
        WHERE m.thread_id = threads.id AND NOT EXISTS (
            SELECT 1 FROM message_labels ml
            JOIN labels l ON l.id = ml.label_id AND l.remote_id IN ('SENT', 'DRAFT')
            WHERE ml.message_id = m.id
        )
        ORDER BY m.date DESC, m.id DESC LIMIT 1
    ), ''),
    recipients = coalesce((
        SELECT m.to_addrs FROM messages m
        WHERE m.thread_id = threads.id
        ORDER BY m.date DESC, m.id DESC LIMIT 1
    ), '');
