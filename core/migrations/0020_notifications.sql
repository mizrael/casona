CREATE TABLE notifications (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    key TEXT NOT NULL,
    entry TEXT,
    device TEXT,
    level INTEGER NOT NULL CHECK (level IN (0, 1, 2)),
    audience INTEGER NOT NULL CHECK (audience IN (0, 1)),
    code TEXT,
    args TEXT,
    title_en TEXT,
    title_it TEXT,
    link TEXT,
    changed INTEGER NOT NULL,
    seen INTEGER NOT NULL,
    dismissed INTEGER,
    UNIQUE (source, key)
);
CREATE INDEX notifications_entry ON notifications (entry) WHERE entry IS NOT NULL;
