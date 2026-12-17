ALTER TABLE device_labels ADD COLUMN always_on INTEGER NOT NULL DEFAULT 0 CHECK (always_on IN (0, 1));
ALTER TABLE device_labels ADD COLUMN snapshot_minutes INTEGER CHECK (snapshot_minutes IN (15, 60, 180));
