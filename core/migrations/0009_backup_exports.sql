CREATE TABLE backup_exports (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    at INTEGER NOT NULL,
    version TEXT NOT NULL
);
