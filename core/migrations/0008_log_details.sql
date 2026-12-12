ALTER TABLE logs ADD COLUMN version TEXT;
ALTER TABLE logs ADD COLUMN entry_name TEXT;
ALTER TABLE logs ADD COLUMN device TEXT;
ALTER TABLE logs ADD COLUMN device_name TEXT;
ALTER TABLE logs ADD COLUMN reason TEXT;
ALTER TABLE logs ADD COLUMN code TEXT;
ALTER TABLE logs ADD COLUMN correlation TEXT;
ALTER TABLE logs ADD COLUMN details TEXT;

CREATE INDEX logs_correlation ON logs (correlation, id) WHERE correlation IS NOT NULL;
CREATE INDEX logs_device_time ON logs (device, time) WHERE device IS NOT NULL;
CREATE INDEX logs_entry_time ON logs (entry, time) WHERE entry IS NOT NULL;
CREATE INDEX logs_plugin_time ON logs (plugin, time);

CREATE TABLE plugin_status (
    plugin TEXT PRIMARY KEY,
    status TEXT NOT NULL,
    run TEXT NOT NULL,
    since INTEGER NOT NULL
);
