-- A side chat: a thread the user started beside its parent, to ask about it without adding to it.
ALTER TABLE threads ADD COLUMN parent_side INTEGER NOT NULL DEFAULT 0;
