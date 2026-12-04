-- Back to keys and backups without an owner, each backup reached by the key
-- that created it. Keys and backups are dropped with the tables.

DROP TABLE backups;
DROP TABLE api_keys;

CREATE TABLE api_keys (
    id         BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    name       TEXT NOT NULL,
    -- sha256 of the full bearer token; the token itself is never stored
    key_hash   BLOB NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    revoked_at TEXT
) STRICT;

CREATE TABLE backups (
    id           BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    api_key_id   BLOB NOT NULL REFERENCES api_keys (id),
    cave_name    TEXT NOT NULL,
    size_bytes   INTEGER NOT NULL,
    sha256_hex   TEXT NOT NULL,
    state        TEXT NOT NULL DEFAULT 'pending',
    created_at   TEXT NOT NULL,
    completed_at TEXT
) STRICT;

CREATE INDEX backups_key_created ON backups (api_key_id, created_at DESC);
