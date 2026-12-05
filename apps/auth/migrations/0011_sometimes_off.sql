-- A server that is off some of the time, as a machine that sleeps: out of reach, it is shown as off
-- instead of failing.
ALTER TABLE devices ADD COLUMN sometimes_off BOOLEAN NOT NULL DEFAULT false;
