-- Live cluster: apply once after deploying the 12h retention change.
-- New installs already get this TTL from init/01_schema.sql.
ALTER TABLE sui_indexer.package_events
  MODIFY TTL coalesce(
    toDateTime(intDiv(timestamp_ms, 1000)),
    toDateTime(inserted_at)
  ) + INTERVAL 12 HOUR DELETE;
