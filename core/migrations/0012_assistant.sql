CREATE TABLE assistant (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    origin TEXT NOT NULL,
    ip TEXT NOT NULL,
    language TEXT CHECK (language IN ('en', 'it')),
    approved INTEGER NOT NULL CHECK (approved IN (0, 1))
);

INSERT INTO assistant (id, origin, ip, approved) VALUES (1, '', '', 0);
