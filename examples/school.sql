-- Run once on a fresh file.
CREATE TABLE departments (id INTEGER NOT NULL, name TEXT NOT NULL);
CREATE TABLE students (id INTEGER NOT NULL, name TEXT, dept INTEGER, score INTEGER, active BOOLEAN);
INSERT INTO departments VALUES (1,'Systems'),(2,'Languages');
INSERT INTO students (id, name, dept, score, active) VALUES
 (1,'Ada',1,97,TRUE),(2,'Lin',1,94,TRUE),
 (3,'O''Neil; Sam',2,88,FALSE),(4,'雪',2,NULL,TRUE);
CREATE UNIQUE INDEX student_id ON students(id);
CREATE INDEX by_score ON students(score);
EXPLAIN SELECT name FROM students WHERE score >= 90 AND active ORDER BY name;
SELECT name, score FROM students WHERE score >= 90 AND active ORDER BY score DESC;
UPDATE students SET score = score + 2 WHERE id = 3;
SELECT d.name AS department, COUNT(*) AS enrolled, COUNT(s.score) AS graded,
 SUM(s.score) AS total, AVG(s.score) AS mean
 FROM students s INNER JOIN departments d ON s.dept = d.id
 GROUP BY d.name HAVING COUNT(*) > 0 ORDER BY d.name;
DELETE FROM students WHERE active = FALSE;
SELECT * FROM students ORDER BY id;
.sync
.tables
.schema
.indexes
.stats
.exit
