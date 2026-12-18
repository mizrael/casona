CREATE TABLE installed_plugins (
    id TEXT PRIMARY KEY,
    url TEXT NOT NULL,
    repository TEXT NOT NULL,
    author TEXT NOT NULL,
    publisher TEXT NOT NULL,
    trusted_by INTEGER NOT NULL,
    trusted_at INTEGER NOT NULL,
    etag TEXT,
    last_modified TEXT,
    checked_at INTEGER,
    pending BLOB
);
