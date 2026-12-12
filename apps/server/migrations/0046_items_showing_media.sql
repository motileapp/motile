-- How many images and videos each of a thread's own messages and replies shows, not counting plain files, so
-- that a thread's media is counted and found without reading the items.
ALTER TABLE items ADD COLUMN media_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN video_count INTEGER NOT NULL DEFAULT 0;

UPDATE items SET
    media_count = (
        SELECT count(*) FROM json_each(items.payload, '$.media') m
        WHERE coalesce(json_extract(m.value, '$.file'), 0) = 0
    ),
    video_count = (
        SELECT count(*) FROM json_each(items.payload, '$.media') m
        WHERE coalesce(json_extract(m.value, '$.file'), 0) = 0 AND coalesce(json_extract(m.value, '$.video'), 0) = 1
    )
WHERE json_array_length(payload, '$.media') > 0 AND json_extract(payload, '$.parent') IS NULL
    AND json_extract(payload, '$.type') IN ('user', 'assistant');

CREATE INDEX items_media ON items(thread_id, seq, id, media_count, video_count) WHERE media_count > 0;
