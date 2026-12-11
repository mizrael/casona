CREATE TABLE rooms (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    icon TEXT NOT NULL CHECK (icon IN ('living', 'kitchen', 'bedroom', 'bathroom', 'entrance', 'office',
        'basement', 'garage', 'garden', 'laundry', 'kids', 'other')),
    position INTEGER NOT NULL
);

CREATE UNIQUE INDEX rooms_name ON rooms (name COLLATE NOCASE);

INSERT INTO rooms (name, icon, position)
SELECT name, 'other', ROW_NUMBER() OVER (ORDER BY name COLLATE NOCASE) - 1
FROM (
    SELECT MIN(trim(room)) AS name
    FROM device_labels
    WHERE room IS NOT NULL AND trim(room) <> ''
    GROUP BY lower(trim(room))
);

CREATE TABLE device_labels_new (
    id TEXT PRIMARY KEY,
    name TEXT,
    room INTEGER REFERENCES rooms(id) ON DELETE SET NULL
);

INSERT INTO device_labels_new (id, name, room)
SELECT l.id, l.name, r.id
FROM device_labels l
LEFT JOIN rooms r ON lower(r.name) = lower(trim(l.room));

DROP TABLE device_labels;

ALTER TABLE device_labels_new RENAME TO device_labels;

CREATE INDEX device_labels_room ON device_labels (room);

CREATE TABLE dashboards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL
);

INSERT INTO dashboards (id, name) VALUES (1, 'Home');

CREATE TABLE widgets (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    dashboard INTEGER NOT NULL REFERENCES dashboards(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    type TEXT NOT NULL CHECK (type IN ('value', 'control', 'chart', 'camera', 'group')),
    sources TEXT NOT NULL,
    title TEXT
);

CREATE INDEX widgets_dashboard ON widgets (dashboard, position);
