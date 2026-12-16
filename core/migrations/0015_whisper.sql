CREATE TABLE whisper (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    origin TEXT NOT NULL,
    ip TEXT NOT NULL
);
