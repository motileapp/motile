-- The files of the threads that moved here which haven't come yet from the server each was on.
CREATE TABLE due_media (
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    id TEXT NOT NULL,
    server TEXT NOT NULL,
    large INTEGER NOT NULL,
    at REAL NOT NULL,
    PRIMARY KEY (thread_id, id)
);
CREATE INDEX due_media_by_id ON due_media(id);
CREATE INDEX due_media_in_order ON due_media(large);

-- The files of the threads that moved from here, kept until the server each moved to has them.
CREATE TABLE owed_media (
    server TEXT NOT NULL,
    id TEXT NOT NULL,
    at REAL NOT NULL,
    PRIMARY KEY (server, id)
);
CREATE INDEX owed_media_by_id ON owed_media(id);

-- The threads that moved here before came without theirs.
CREATE TEMP TABLE moved_files AS
    SELECT t.id AS thread_id, json_extract(t.moved_from, '$.server') AS server, i.seq AS seq, m.value AS file
    FROM threads t JOIN items i ON i.thread_id = t.id, json_each(i.payload, '$.media') m
    WHERE t.moved_from IS NOT NULL AND instr(i.payload, '"media":[') > 0;

INSERT OR IGNORE INTO due_media (thread_id, id, server, large, at)
    SELECT thread_id, json_extract(file, '$.poster'), server, 0, unixepoch() FROM moved_files
    WHERE json_extract(file, '$.poster') IS NOT NULL ORDER BY seq DESC;
INSERT OR IGNORE INTO due_media (thread_id, id, server, large, at)
    SELECT thread_id, json_extract(file, '$.id'), server, json_extract(file, '$.size') > 5000000, unixepoch()
    FROM moved_files ORDER BY seq DESC;
INSERT OR IGNORE INTO media (thread_id, id) SELECT thread_id, id FROM due_media;

DROP TABLE moved_files;
