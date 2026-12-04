-- People who sign in to the web UI with GitHub, and their browser sessions.
--
-- A user is identified by the GitHub account's numeric id, which never
-- changes; the login and display name are refreshed at every sign-in. A
-- GitHub login that passes to another owner therefore makes a new user.

CREATE TABLE users (
    github_id  INTEGER PRIMARY KEY NOT NULL,
    login      TEXT NOT NULL,
    name       TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;

CREATE TABLE sessions (
    -- sha256 of the random token in the session cookie; the token itself is
    -- never stored
    token_hash BLOB PRIMARY KEY NOT NULL CHECK (length(token_hash) = 32),
    user_id    INTEGER NOT NULL REFERENCES users (github_id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL
) STRICT;

CREATE INDEX sessions_expires ON sessions (expires_at);
