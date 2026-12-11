CREATE TABLE found (
    id INTEGER PRIMARY KEY,
    plugin TEXT NOT NULL,
    ident TEXT NOT NULL,
    address TEXT NOT NULL,
    name TEXT NOT NULL,
    model TEXT,
    state TEXT NOT NULL DEFAULT 'new',
    last_seen INTEGER NOT NULL,
    UNIQUE (plugin, ident)
);

CREATE INDEX found_state ON found (state, last_seen);
