-- Failed checks in a row, so one failure (a worker still starting, a
-- network blip) does not mark a component degraded.
ALTER TABLE status_checks ADD COLUMN failures_in_row integer NOT NULL DEFAULT 0;
