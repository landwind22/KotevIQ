-- Every open item is due on the client's submission deadline, which the tender row holds (ADR-0073).
ALTER TABLE missing_item DROP COLUMN due_date;
