ALTER TABLE device_labels ADD COLUMN display_type TEXT CHECK (display_type IN ('lamp', 'plug'));
ALTER TABLE device_labels ADD COLUMN icon TEXT CHECK (icon IN ('bulb', 'plug', 'moon', 'sun', 'desk', 'star', 'leaf'));
