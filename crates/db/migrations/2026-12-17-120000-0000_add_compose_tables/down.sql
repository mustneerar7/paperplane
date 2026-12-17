DROP TABLE contacts;
DROP TABLE drafts;
ALTER TABLE messages DROP COLUMN references_header;
ALTER TABLE messages DROP COLUMN message_id_header;
ALTER TABLE messages DROP COLUMN reply_to;
ALTER TABLE messages DROP COLUMN cc_addrs;
