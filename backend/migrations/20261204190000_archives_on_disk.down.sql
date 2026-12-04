-- The column comes back holding the path each archive has on disk, relative
-- to the data directory.
ALTER TABLE backups ADD COLUMN object_key TEXT NOT NULL DEFAULT '';
UPDATE backups
SET object_key = 'archives/'
    || lower(substr(hex(id), 1, 8)) || '-' || lower(substr(hex(id), 9, 4)) || '-'
    || lower(substr(hex(id), 13, 4)) || '-' || lower(substr(hex(id), 17, 4)) || '-'
    || lower(substr(hex(id), 21, 12)) || '.grnt';
