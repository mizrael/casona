CREATE TABLE address (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    name TEXT NOT NULL,
    ip TEXT NOT NULL,
    token BLOB NOT NULL
);
