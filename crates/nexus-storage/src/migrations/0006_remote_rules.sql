-- Phase 6: durable deterministic-rule audit records.
-- Rule definitions remain in the versioned UserSettings JSON document. This
-- additive table stores only IDs and action metadata, never source URLs or
-- credentials. The database ID provides durable ordering; evaluation_sequence
-- is the deterministic sequence within one rule evaluation.

CREATE TABLE remote_rule_audit (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    evaluation_sequence INTEGER NOT NULL CHECK (evaluation_sequence >= 0),
    -- Deliberately no cascading foreign key: deleting a download must not
    -- erase the security/audit history associated with its former task ID.
    task_id TEXT NOT NULL,
    rule_id TEXT NOT NULL,
    action_index INTEGER NOT NULL CHECK (action_index >= 0),
    action TEXT NOT NULL CHECK (length(action) > 0 AND length(action) <= 64),
    conflict INTEGER NOT NULL CHECK (conflict IN (0, 1)),
    recorded_at INTEGER NOT NULL
);

CREATE INDEX remote_rule_audit_task_idx ON remote_rule_audit(task_id, id);
CREATE INDEX remote_rule_audit_recorded_idx ON remote_rule_audit(recorded_at, id);

-- Optional per-task notification overrides produced by deterministic rules.
-- Unset rows inherit the user's global Phase 4 preferences.
CREATE TABLE remote_task_notifications (
    task_id TEXT NOT NULL REFERENCES download_tasks(id) ON DELETE CASCADE,
    category TEXT NOT NULL CHECK (category IN (
        'download_completed', 'download_failed', 'queue_completed',
        'scheduled_download_started', 'integrity_verification_failed'
    )),
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (task_id, category)
);
