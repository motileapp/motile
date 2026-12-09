-- The tool calls that started agents, which every opening of a thread looks up before its last page.
CREATE INDEX items_starting_agents ON items(thread_id, seq) WHERE json_extract(payload, '$.call.agent') IS NOT NULL;
