-- Which of an account's servers may command which: the agents of `from_key` use `to_key`. Two ways
-- are two rows. A link goes with either server.
CREATE TABLE server_links (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    from_key TEXT NOT NULL REFERENCES devices(public_key) ON DELETE CASCADE,
    to_key TEXT NOT NULL REFERENCES devices(public_key) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (from_key, to_key),
    CHECK (from_key <> to_key)
);

CREATE INDEX server_links_user ON server_links (user_id);
CREATE INDEX server_links_to ON server_links (to_key);
