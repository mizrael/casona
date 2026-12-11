CREATE TABLE logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    time INTEGER NOT NULL,
    plugin TEXT NOT NULL,
    entry TEXT,
    source TEXT NOT NULL CHECK (source IN ('core', 'plugin')),
    level INTEGER NOT NULL CHECK (level IN (0, 1, 2)),
    message TEXT NOT NULL
);

CREATE INDEX logs_plugin ON logs (plugin, id);
CREATE INDEX logs_time ON logs (time);
