-- Whether the sign-in ends on a page that opens the client, for a client whose browser would stay on
-- Google's otherwise.
ALTER TABLE sign_ins ADD COLUMN page BOOLEAN NOT NULL DEFAULT false;
