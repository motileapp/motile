CREATE INDEX readings_by_time ON readings (at);
CREATE INDEX captures_by_time ON captures (at);
CREATE INDEX log_captured ON log (id) WHERE captured = 1;
