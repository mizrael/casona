ALTER TABLE users ADD COLUMN lang TEXT CHECK (lang IN ('en', 'it'));
