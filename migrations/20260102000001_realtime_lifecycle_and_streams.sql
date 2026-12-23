-- Migration 2: Real-time session lifecycle, heartbeat disconnect tracking,
-- live geolocation updates, and camera stream state metadata (zero media stored).

-- 1. Upgrade assessment_sessions with connection state, heartbeat, activity, and camera stream state
CREATE TABLE assessment_sessions_new (
    id                   TEXT PRIMARY KEY NOT NULL,
    campaign_id          TEXT NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
    participant_id       TEXT NULL REFERENCES participants(id) ON DELETE SET NULL,
    access_token         TEXT NOT NULL UNIQUE,
    status               TEXT NOT NULL DEFAULT 'pending'
                         CHECK (status IN ('pending', 'in_progress', 'incomplete', 'completed', 'expired', 'revoked')),
    connection_status    TEXT NOT NULL DEFAULT 'idle'
                         CHECK (connection_status IN ('idle', 'connected', 'disconnected')),
    camera_stream_status TEXT NOT NULL DEFAULT 'idle'
                         CHECK (camera_stream_status IN ('idle', 'active', 'stopped', 'error')),
    max_visits           INTEGER NOT NULL DEFAULT 3 CHECK (max_visits > 0),
    visit_count          INTEGER NOT NULL DEFAULT 0 CHECK (visit_count >= 0),
    expires_at           TEXT NOT NULL,
    revoked_at           TEXT NULL,
    revoked_by           TEXT NULL REFERENCES users(id) ON DELETE SET NULL,
    revocation_reason    TEXT NULL,
    first_accessed_at    TEXT NULL,
    last_heartbeat_at    TEXT NULL,
    last_activity_at     TEXT NULL,
    disconnected_at      TEXT NULL,
    completed_at         TEXT NULL,
    created_by           TEXT NULL REFERENCES users(id) ON DELETE SET NULL,
    created_at           TEXT NOT NULL
);

INSERT INTO assessment_sessions_new (
    id, campaign_id, participant_id, access_token, status,
    connection_status, camera_stream_status,
    max_visits, visit_count, expires_at, revoked_at, revoked_by,
    revocation_reason, first_accessed_at, last_heartbeat_at, last_activity_at,
    disconnected_at, completed_at, created_by, created_at
)
SELECT
    id, campaign_id, participant_id, access_token, status,
    'idle', 'idle',
    max_visits, visit_count, expires_at, revoked_at, revoked_by,
    revocation_reason, first_accessed_at, first_accessed_at, COALESCE(completed_at, first_accessed_at, created_at),
    NULL, completed_at, created_by, created_at
FROM assessment_sessions;

DROP TABLE assessment_sessions;
ALTER TABLE assessment_sessions_new RENAME TO assessment_sessions;

CREATE INDEX idx_assessment_sessions_campaign_status ON assessment_sessions(campaign_id, status);
CREATE INDEX idx_assessment_sessions_participant ON assessment_sessions(participant_id);
CREATE INDEX idx_assessment_sessions_expires_at ON assessment_sessions(expires_at);
CREATE INDEX idx_assessment_sessions_conn_hb ON assessment_sessions(connection_status, last_heartbeat_at);

-- 2. Add stream metadata columns to camera_assessments (metadata only — never images/video)
ALTER TABLE camera_assessments ADD COLUMN stream_status TEXT NOT NULL DEFAULT 'idle'
    CHECK (stream_status IN ('idle', 'active', 'stopped', 'error'));
ALTER TABLE camera_assessments ADD COLUMN stream_width INTEGER NULL;
ALTER TABLE camera_assessments ADD COLUMN stream_height INTEGER NULL;

-- 3. Expand assessment_events CHECK constraint for full session lifecycle tracking
CREATE TABLE assessment_events_new (
    id            TEXT PRIMARY KEY NOT NULL,
    session_id    TEXT NOT NULL REFERENCES assessment_sessions(id) ON DELETE CASCADE,
    campaign_id   TEXT NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
    event_type    TEXT NOT NULL CHECK (event_type IN (
        'session_opened',
        'consent_accepted',
        'browser_collected',
        'geolocation_permission_result',
        'geolocation_updated',
        'geolocation_checked',
        'camera_permission_result',
        'camera_stream_started',
        'camera_stream_stopped',
        'camera_checked',
        'session_completed',
        'session_incomplete',
        'session_disconnected',
        'session_revoked',
        'session_expired'
    )),
    summary       TEXT NOT NULL,
    metadata_json TEXT NULL,
    ip_address    TEXT NULL,
    created_at    TEXT NOT NULL
);

INSERT INTO assessment_events_new (
    id, session_id, campaign_id, event_type, summary, metadata_json, ip_address, created_at
)
SELECT
    id, session_id, campaign_id, event_type, summary, metadata_json, ip_address, created_at
FROM assessment_events;

DROP TABLE assessment_events;
ALTER TABLE assessment_events_new RENAME TO assessment_events;

CREATE INDEX idx_assessment_events_campaign_created ON assessment_events(campaign_id, created_at DESC);
CREATE INDEX idx_assessment_events_session_created ON assessment_events(session_id, created_at ASC);
