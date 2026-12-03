-- A worktree whose build files were cleared after its pull request merged, set up again before its
-- next turn.
ALTER TABLE threads ADD COLUMN worktree_setup_due INTEGER NOT NULL DEFAULT 0;
