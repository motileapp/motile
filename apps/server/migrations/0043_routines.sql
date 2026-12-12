-- What a bot does by itself, on a schedule or when a check's result changes. A built-in routine
-- with an empty prompt is told the server's own prompt for it.
CREATE TABLE routines (
    id TEXT PRIMARY KEY,
    bot_id TEXT NOT NULL,
    name TEXT NOT NULL,
    prompt TEXT NOT NULL,
    trigger TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    time_zone TEXT NOT NULL,
    missed TEXT NOT NULL DEFAULT 'run_once',
    failures INTEGER NOT NULL DEFAULT 0,
    next_run_at REAL,
    last_run TEXT,
    built_in INTEGER NOT NULL DEFAULT 0,
    created_at REAL NOT NULL,
    -- A digest of what a watch's check last returned.
    watched TEXT,
    -- When it fell due and waits behind the turn that runs.
    due_at REAL
);

CREATE INDEX routines_of_bots ON routines(bot_id);

-- The bots made before routines get the one every bot is made with.
INSERT INTO routines (id, bot_id, name, prompt, trigger, missed, time_zone, built_in, created_at)
SELECT lower(hex(randomblob(16))), id, 'Tidy memory', '', '{"kind":"daily","at":"03:00"}', 'skip', time_zone, 1,
       created_at
FROM bots;
