-- The files each item has, so that every file shown is found without reading the items. The triggers keep
-- them whatever writes the items, a server gone back to an older version too. The items from before are
-- filled in behind, in `shown_media.rs`, and nothing reads these tables until all of them are.
CREATE TABLE item_media (
    thread_id TEXT NOT NULL,
    id TEXT NOT NULL,
    media TEXT NOT NULL,
    PRIMARY KEY (thread_id, id)
) WITHOUT ROWID;

CREATE TRIGGER item_media_insert AFTER INSERT ON items WHEN json_extract(NEW.payload, '$.media') IS NOT NULL BEGIN
    DELETE FROM item_media WHERE thread_id = NEW.thread_id AND id = NEW.id;
    INSERT INTO item_media (thread_id, id, media)
    VALUES (NEW.thread_id, NEW.id, json_extract(NEW.payload, '$.media'));
END;
CREATE TRIGGER item_media_update AFTER UPDATE OF thread_id, id, payload ON items
WHEN json_extract(NEW.payload, '$.media') IS NOT json_extract(OLD.payload, '$.media')
  OR json_extract(NEW.payload, '$.media') IS NOT NULL
     AND NOT EXISTS (SELECT 1 FROM item_media WHERE thread_id = NEW.thread_id AND id = NEW.id)
BEGIN
    DELETE FROM item_media WHERE thread_id = OLD.thread_id AND id = OLD.id;
    DELETE FROM item_media WHERE thread_id = NEW.thread_id AND id = NEW.id;
    INSERT INTO item_media (thread_id, id, media)
    SELECT NEW.thread_id, NEW.id, json_extract(NEW.payload, '$.media') WHERE json_extract(NEW.payload, '$.media') IS NOT NULL;
END;
CREATE TRIGGER item_media_delete AFTER DELETE ON items BEGIN
    DELETE FROM item_media WHERE thread_id = OLD.thread_id AND id = OLD.id;
END;

CREATE TABLE copied_item_media (
    origin TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    id TEXT NOT NULL,
    media TEXT NOT NULL,
    PRIMARY KEY (origin, thread_id, id)
) WITHOUT ROWID;

CREATE TRIGGER copied_item_media_insert AFTER INSERT ON copied_items WHEN json_extract(NEW.payload, '$.media') IS NOT NULL BEGIN
    DELETE FROM copied_item_media WHERE origin = NEW.origin AND thread_id = NEW.thread_id AND id = NEW.id;
    INSERT INTO copied_item_media (origin, thread_id, id, media)
    VALUES (NEW.origin, NEW.thread_id, NEW.id, json_extract(NEW.payload, '$.media'));
END;
CREATE TRIGGER copied_item_media_update AFTER UPDATE OF origin, thread_id, id, payload ON copied_items
WHEN json_extract(NEW.payload, '$.media') IS NOT json_extract(OLD.payload, '$.media')
  OR json_extract(NEW.payload, '$.media') IS NOT NULL
     AND NOT EXISTS (SELECT 1 FROM copied_item_media WHERE origin = NEW.origin AND thread_id = NEW.thread_id AND id = NEW.id)
BEGIN
    DELETE FROM copied_item_media WHERE origin = OLD.origin AND thread_id = OLD.thread_id AND id = OLD.id;
    DELETE FROM copied_item_media WHERE origin = NEW.origin AND thread_id = NEW.thread_id AND id = NEW.id;
    INSERT INTO copied_item_media (origin, thread_id, id, media)
    SELECT NEW.origin, NEW.thread_id, NEW.id, json_extract(NEW.payload, '$.media') WHERE json_extract(NEW.payload, '$.media') IS NOT NULL;
END;
CREATE TRIGGER copied_item_media_delete AFTER DELETE ON copied_items BEGIN
    DELETE FROM copied_item_media WHERE origin = OLD.origin AND thread_id = OLD.thread_id AND id = OLD.id;
END;
