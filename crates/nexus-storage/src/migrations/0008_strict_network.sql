-- Preserve the trust boundary for browser and management-API downloads across
-- restarts. Existing desktop/local records retain the compatibility policy.
ALTER TABLE download_tasks ADD COLUMN strict_network INTEGER NOT NULL DEFAULT 0
    CHECK (strict_network IN (0, 1));
