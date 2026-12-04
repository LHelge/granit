-- Archives are files named after their backup's id (<DATA_DIR>/archives/<id>.grnt),
-- so the catalog no longer records where each one is stored.
ALTER TABLE backups DROP COLUMN object_key;
