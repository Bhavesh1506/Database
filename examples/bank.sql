-- Run once on a new database.
CREATE TABLE accounts (id INTEGER NOT NULL, balance INTEGER NOT NULL);
CREATE UNIQUE INDEX ids ON accounts(id);
INSERT INTO accounts VALUES (1,50),(2,50);
BEGIN TRANSACTION;
UPDATE accounts SET balance=balance-10 WHERE id=1;
UPDATE accounts SET balance=balance+10 WHERE id=2;
.stats
COMMIT;
BEGIN;
UPDATE accounts SET id=3 WHERE id=1;
SELECT * FROM accounts WHERE id=3;
ROLLBACK;
SELECT * FROM accounts WHERE id=1;
SELECT SUM(balance) FROM accounts;
.sync
.exit
