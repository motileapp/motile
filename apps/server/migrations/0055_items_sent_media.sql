-- Counts the images and videos the agent sent the user with send_to_user as the thread's own, marked, as clients
-- before protocol 67 don't know of them.
ALTER TABLE items ADD COLUMN media_sent INTEGER NOT NULL DEFAULT 0;

UPDATE items SET
    media_count = (
        SELECT count(*) FROM json_each(items.payload, '$.media') m
        WHERE coalesce(json_extract(m.value, '$.file'), 0) = 0
    ),
    video_count = (
        SELECT count(*) FROM json_each(items.payload, '$.media') m
        WHERE coalesce(json_extract(m.value, '$.file'), 0) = 0 AND coalesce(json_extract(m.value, '$.video'), 0) = 1
    ),
    media_sent = 1
WHERE instr(payload, 'mcp__motile__send_to_user') > 0
    AND json_extract(payload, '$.type') = 'tool' AND json_extract(payload, '$.parent') IS NULL
    AND json_extract(payload, '$.call.name') = 'mcp__motile__send_to_user'
    AND json_extract(payload, '$.call.status') <> 'failed'
    AND json_array_length(payload, '$.media') > 0
    AND CASE WHEN json_valid(json_extract(payload, '$.call.input'))
        THEN json_type(json_extract(payload, '$.call.input'), '$.message') = 'text' ELSE 0 END;

DROP INDEX items_media;
CREATE INDEX items_media ON items(thread_id, seq, id, media_count, video_count, media_sent) WHERE media_count > 0;
