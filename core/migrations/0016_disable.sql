ALTER TABLE device_labels ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1));
CREATE TABLE disabled_plugins (plugin TEXT PRIMARY KEY);
