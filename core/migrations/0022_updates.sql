CREATE TABLE updates (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    checked INTEGER,
    attempted INTEGER,
    check_failed INTEGER NOT NULL DEFAULT 0,
    etag TEXT,
    latest TEXT,
    auto INTEGER NOT NULL DEFAULT 0,
    tried TEXT,
    reported TEXT
);
INSERT INTO updates (id) VALUES (1);
