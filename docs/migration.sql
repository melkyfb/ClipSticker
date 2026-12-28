-- Migração inicial. Executar uma vez em banco vazio.
BEGIN;
CREATE TABLE clipboard_items (
 id INTEGER PRIMARY KEY AUTOINCREMENT,
 content_type TEXT NOT NULL CHECK(content_type IN ('text','image')),
 text_content TEXT,
 image_path TEXT UNIQUE,
 content_hash TEXT NOT NULL UNIQUE CHECK(length(content_hash)=64 AND
content_hash NOT GLOB '*[^0-9a-f]*'),
 is_pinned INTEGER NOT NULL DEFAULT 0 CHECK(is_pinned IN (0,1)),
 created_at INTEGER NOT NULL,
 last_used_at INTEGER NOT NULL,
 use_seq INTEGER NOT NULL UNIQUE CHECK(use_seq>0),
 CHECK((content_type='text' AND text_content IS NOT NULL AND
 length(CAST(text_content AS BLOB))>0 AND image_path IS NULL)
 OR (content_type='image' AND text_content IS NULL AND image_path IS NOT NULL
 AND image_path='images/'||content_hash||'.png'))
);
CREATE INDEX idx_pinned_recent ON clipboard_items(is_pinned DESC,use_seq DESC);
CREATE TABLE pending_delete (image_path TEXT PRIMARY KEY NOT NULL);
PRAGMA user_version=1;
COMMIT;
