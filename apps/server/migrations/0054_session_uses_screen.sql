-- Whether an OpenCode session has asked for the computer use driver's tools.

ALTER TABLE thread_sessions ADD COLUMN uses_screen INTEGER NOT NULL DEFAULT 0;
