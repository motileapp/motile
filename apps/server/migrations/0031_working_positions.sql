-- Where the sidebar lists a thread among the working ones, the highest first, as the user moved it.
-- Until then it is 0, read as when the thread was created. Finishing a turn never changes it.
ALTER TABLE threads ADD COLUMN working_position REAL NOT NULL DEFAULT 0;
