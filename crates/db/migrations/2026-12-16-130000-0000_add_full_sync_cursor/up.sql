-- The cursor taken when a full sync began, kept until that sync finishes. A resumed sync
-- skips messages it already stored, so it must end on the cursor from before they were
-- fetched: a newer one would miss what changed in between.
ALTER TABLE sync_state ADD COLUMN full_sync_history_id TEXT;
