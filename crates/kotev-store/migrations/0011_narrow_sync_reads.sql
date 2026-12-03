-- A sync runs on every Work Pack every few minutes. These indexes let it read only what each
-- step needs: the names held (the unique key already covers them), the events of one type or
-- one device, the next events of a device's own history, and the events first held since a
-- time, without reading every event's row.

CREATE INDEX sync_event_by_type ON sync_event (workpack_id, event_type);
CREATE INDEX sync_event_by_device ON sync_event (workpack_id, device_id);
CREATE INDEX sync_event_by_own_prev ON sync_event (workpack_id, json_extract(event, '$.payload.own_prev'));
CREATE INDEX sync_event_by_first_held ON sync_event (workpack_id, first_held_at, event_id);
