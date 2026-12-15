-- A thread's own messages from the user, so that they are counted from the index alone.
CREATE INDEX items_user_messages
    ON items(thread_id, json_extract(payload, '$.type'), json_extract(payload, '$.parent'))
    WHERE json_extract(payload, '$.type') = 'user' AND json_extract(payload, '$.parent') IS NULL;
