-- The score without the mandatory gates, and how many gates were open. Points from before this have neither.
ALTER TABLE tender_readiness_snapshot ADD COLUMN others_bp INTEGER CHECK (others_bp BETWEEN 0 AND 10000);
ALTER TABLE tender_readiness_snapshot ADD COLUMN open_gates INTEGER CHECK (open_gates >= 0);
