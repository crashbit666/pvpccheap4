-- Two syncs at the same moment could store the same plug twice
CREATE UNIQUE INDEX IF NOT EXISTS devices_integration_external_key
    ON devices (integration_id, external_id);
