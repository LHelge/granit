-- API keys and backups belong to a user (the GitHub account that signed in
-- to the web UI). Every unrevoked key of a user reaches all of that user's
-- backups; a backup still records the key that created it, for display.
--
-- No catalog with keys or backups was deployed before this migration, so the
-- two tables are recreated rather than altered: a key without an owner has
-- nowhere to go.

DROP TABLE backups;
DROP TABLE api_keys;

CREATE TABLE api_keys (
    id           BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    user_id      INTEGER NOT NULL REFERENCES users (github_id),
    name         TEXT NOT NULL,
    -- sha256 of the full bearer token; the token itself is never stored
    key_hash     BLOB NOT NULL UNIQUE CHECK (length(key_hash) = 32),
    created_at   TEXT NOT NULL,
    -- refreshed by API requests, at most once every few minutes
    last_used_at TEXT,
    revoked_at   TEXT
) STRICT;

CREATE INDEX api_keys_user_created ON api_keys (user_id, created_at DESC);

CREATE TABLE backups (
    id           BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
    user_id      INTEGER NOT NULL REFERENCES users (github_id),
    -- the key that created the backup; any key of the user reaches it
    api_key_id   BLOB NOT NULL REFERENCES api_keys (id),
    cave_name    TEXT NOT NULL,
    size_bytes   INTEGER NOT NULL,
    sha256_hex   TEXT NOT NULL,
    state        TEXT NOT NULL DEFAULT 'pending',
    created_at   TEXT NOT NULL,
    completed_at TEXT
) STRICT;

CREATE INDEX backups_user_created ON backups (user_id, created_at DESC);
