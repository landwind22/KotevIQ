-- The fold reads no clock value and no sequence number, so an event row keeps none (ADR-0024
-- rules A, B and D are replaced by the spine). Stores written before this version hold events
-- in the old statement shape, which this build cannot read.

ALTER TABLE sync_event DROP COLUMN hlc;
