-- Whether the item has highlights, so that a thread's are found without reading all its items.
ALTER TABLE items ADD COLUMN highlighted INTEGER NOT NULL DEFAULT 0;
CREATE INDEX items_highlighted ON items(thread_id, seq) WHERE highlighted;

-- A thread's own messages, so that a passage is looked for in them alone.
CREATE INDEX items_messages ON items(thread_id, seq)
    WHERE json_extract(payload, '$.parent') IS NULL
        AND (json_extract(payload, '$.type') IN ('user', 'assistant')
             OR json_extract(payload, '$.call.name') IN ('mcp__motile__send_to_user', 'ExitPlanMode'));
