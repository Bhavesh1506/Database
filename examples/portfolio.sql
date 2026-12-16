BEGIN;
CREATE TABLE teams(id INTEGER, name TEXT);
CREATE TABLE scores(id INTEGER, team INTEGER, points INTEGER);
INSERT INTO teams VALUES (1,'Red'),(2,'Blue');
INSERT INTO scores VALUES (1,1,20),(2,2,35),(3,1,25),(4,2,NULL);
CREATE UNIQUE INDEX by_id ON scores(id);
COMMIT;
EXPLAIN SELECT points FROM scores WHERE id=2;
EXPLAIN SELECT scores.id FROM scores JOIN teams ON scores.team=teams.id;
SELECT teams.name, SUM(scores.points) FROM scores JOIN teams ON scores.team=teams.id
GROUP BY teams.name ORDER BY SUM(scores.points) DESC LIMIT 2;
BEGIN;
UPDATE scores SET points=99 WHERE id=2;
DELETE FROM scores WHERE id=1;
SELECT id,points FROM scores ORDER BY id;
ROLLBACK;
SELECT id,points FROM scores ORDER BY id;
