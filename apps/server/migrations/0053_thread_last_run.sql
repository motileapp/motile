-- What a thread's last turn ran with, which its settings may no longer say.

ALTER TABLE threads ADD COLUMN last_run TEXT;

UPDATE threads SET last_run = (
    SELECT json_object('agent', turns.agent, 'agent_account', turns.agent_account,
                       'model', NULLIF(turns.model, ''), 'effort', NULLIF(turns.effort, ''))
    FROM turns WHERE turns.thread_id = threads.id
    ORDER BY turns.ended_at DESC, turns.rowid DESC LIMIT 1
)
WHERE EXISTS (SELECT 1 FROM turns WHERE turns.thread_id = threads.id);
