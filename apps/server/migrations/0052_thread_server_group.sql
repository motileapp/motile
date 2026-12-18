-- The server group a thread was started from, by its id.

ALTER TABLE threads ADD COLUMN server_group TEXT;
