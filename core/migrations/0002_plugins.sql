CREATE TABLE entries (
    id TEXT PRIMARY KEY,
    plugin TEXT NOT NULL,
    title TEXT NOT NULL,
    data BLOB NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE INDEX entries_plugin ON entries (plugin);

CREATE TABLE entry_requests (
    plugin TEXT NOT NULL,
    id TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (plugin, id)
);
