CREATE TABLE home (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    dashboard INTEGER REFERENCES dashboards(id) ON DELETE SET NULL
);

INSERT INTO home (id, dashboard)
    SELECT 1, CASE WHEN EXISTS (SELECT 1 FROM widgets WHERE dashboard = 1) THEN 1 END;

DELETE FROM dashboards WHERE id = 1 AND NOT EXISTS (SELECT 1 FROM widgets WHERE dashboard = 1);
