ALTER TABLE rooms ADD COLUMN new_icon TEXT NOT NULL DEFAULT 'other' CHECK (new_icon IN (
    'living', 'kitchen', 'dining', 'bedroom', 'bathroom', 'entrance', 'office', 'basement',
    'garage', 'garden', 'front_yard', 'back_yard', 'laundry', 'kids', 'attic', 'storage',
    'balcony', 'workshop', 'gym', 'other'
));

UPDATE rooms SET new_icon = icon;
ALTER TABLE rooms DROP COLUMN icon;
ALTER TABLE rooms RENAME COLUMN new_icon TO icon;
