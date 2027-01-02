-- What finding in a thread reads besides its messages: the lines across it, its errors, the files its turns
-- changed, its plans and what was sent to the user. They are kept by thread, in order, as the items' own rows
-- lie among gigabytes of tool calls. The triggers keep them whatever writes the items, a server gone back to
-- an older version too. The items from before are filled in behind, in `find.rs`, and nothing reads this table
-- until all of them are.
CREATE TABLE item_lines (
    thread_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    id TEXT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (thread_id, seq, id)
) WITHOUT ROWID;

CREATE TRIGGER item_lines_insert AFTER INSERT ON items
WHEN json_extract(NEW.payload, '$.parent') IS NULL
    AND (json_extract(NEW.payload, '$.type') IN ('error', 'handoff', 'compaction', 'memory_saved', 'forked', 'merged_back')
         OR json_extract(NEW.payload, '$.summary.changes.files[0]') IS NOT NULL
         OR json_extract(NEW.payload, '$.by.type') = 'server'
         OR json_extract(NEW.payload, '$.call.name') IN (
             'mcp__motile__send_to_user', 'ExitPlanMode', 'mcp__motile__create_routine', 'mcp__motile__update_routine',
             'mcp__motile__delete_routine', 'mcp__motile__delete_page', 'mcp__motile__update_bot'))
BEGIN
    INSERT OR REPLACE INTO item_lines (thread_id, seq, id, payload) VALUES (NEW.thread_id, NEW.seq, NEW.id, NEW.payload);
END;
CREATE TRIGGER item_lines_update AFTER UPDATE OF thread_id, id, seq, payload ON items
WHEN json_extract(NEW.payload, '$.parent') IS NULL
    AND (json_extract(NEW.payload, '$.type') IN ('error', 'handoff', 'compaction', 'memory_saved', 'forked', 'merged_back')
         OR json_extract(NEW.payload, '$.summary.changes.files[0]') IS NOT NULL
         OR json_extract(NEW.payload, '$.by.type') = 'server'
         OR json_extract(NEW.payload, '$.call.name') IN (
             'mcp__motile__send_to_user', 'ExitPlanMode', 'mcp__motile__create_routine', 'mcp__motile__update_routine',
             'mcp__motile__delete_routine', 'mcp__motile__delete_page', 'mcp__motile__update_bot'))
    OR EXISTS (SELECT 1 FROM item_lines WHERE thread_id = OLD.thread_id AND seq = OLD.seq AND id = OLD.id)
BEGIN
    DELETE FROM item_lines WHERE thread_id = OLD.thread_id AND seq = OLD.seq AND id = OLD.id;
    INSERT OR REPLACE INTO item_lines (thread_id, seq, id, payload)
    SELECT NEW.thread_id, NEW.seq, NEW.id, NEW.payload
    WHERE json_extract(NEW.payload, '$.parent') IS NULL
        AND (json_extract(NEW.payload, '$.type') IN ('error', 'handoff', 'compaction', 'memory_saved', 'forked', 'merged_back')
             OR json_extract(NEW.payload, '$.summary.changes.files[0]') IS NOT NULL
             OR json_extract(NEW.payload, '$.by.type') = 'server'
             OR json_extract(NEW.payload, '$.call.name') IN (
                 'mcp__motile__send_to_user', 'ExitPlanMode', 'mcp__motile__create_routine', 'mcp__motile__update_routine',
                 'mcp__motile__delete_routine', 'mcp__motile__delete_page', 'mcp__motile__update_bot'));
END;
CREATE TRIGGER item_lines_delete AFTER DELETE ON items BEGIN
    DELETE FROM item_lines WHERE thread_id = OLD.thread_id AND seq = OLD.seq AND id = OLD.id;
END;
