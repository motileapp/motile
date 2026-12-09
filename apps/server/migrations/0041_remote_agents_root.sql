-- A thread an agent of another server started is a root thread here, never a subthread: the agent
-- that started it still hears of it through started_by and started_on.
UPDATE threads
SET started_by = COALESCE(started_by, parent_thread),
    started_on = COALESCE(started_on, parent_server),
    parent_thread = NULL,
    parent_tool = NULL,
    parent_server = NULL
WHERE parent_server IS NOT NULL;
