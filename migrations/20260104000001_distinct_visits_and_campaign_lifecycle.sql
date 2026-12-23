-- Migration 4: Distinct session visit tracking & campaign archival metadata

CREATE TABLE assessment_session_visits (
    id         TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL REFERENCES assessment_sessions(id) ON DELETE CASCADE,
    visit_key  TEXT NOT NULL,
    ip_address TEXT NULL,
    user_agent TEXT NULL,
    created_at TEXT NOT NULL,
    UNIQUE(session_id, visit_key)
);

CREATE INDEX idx_assessment_session_visits_session ON assessment_session_visits(session_id);

ALTER TABLE campaigns ADD COLUMN archived_at TEXT NULL;
