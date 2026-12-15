-- The account's profile picture, as the provider served it. NULL when there is none.
ALTER TABLE accounts ADD COLUMN avatar BLOB;
