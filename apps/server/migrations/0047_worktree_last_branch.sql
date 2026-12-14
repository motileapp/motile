-- The branch a thread's worktree was last seen on, which its agent may have renamed or switched to,
-- kept while the worktree is on a detached HEAD.
ALTER TABLE threads ADD COLUMN worktree_last_branch TEXT;
