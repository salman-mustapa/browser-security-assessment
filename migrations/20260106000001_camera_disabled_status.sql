-- Migration 6: Allow 'disabled' state for camera_stream_status and webrtc_status
-- so minimal participant configurations accurately report camera monitoring as disabled.

CREATE TABLE assessment_sessions_new (
    id                       TEXT PRIMARY KEY NOT NULL,
    campaign_id              TEXT NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
    participant_id           TEXT NULL REFERENCES participants(id) ON DELETE SET NULL,
    access_token             TEXT NOT NULL UNIQUE,
    status                   TEXT NOT NULL DEFAULT 'pending'
                             CHECK (status IN ('pending', 'in_progress', 'incomplete', 'completed', 'expired', 'revoked')),
    connection_status        TEXT NOT NULL DEFAULT 'idle'
                             CHECK (connection_status IN ('idle', 'active', 'background', 'stale', 'disconnected')),
    camera_stream_status     TEXT NOT NULL DEFAULT 'idle'
                             CHECK (camera_stream_status IN ('idle', 'disabled', 'live', 'paused', 'reconnecting', 'unavailable', 'stopped')),
    webrtc_status            TEXT NOT NULL DEFAULT 'idle'
                             CHECK (webrtc_status IN ('idle', 'disabled', 'connecting', 'connected', 'reconnecting', 'relay_fallback', 'disconnected', 'failed', 'closed')),
    live_video_authorized    INTEGER NOT NULL DEFAULT 0 CHECK (live_video_authorized IN (0, 1)),
    live_video_authorized_at TEXT NULL,
    consent_accepted_at      TEXT NULL,
    max_visits               INTEGER NOT NULL DEFAULT 3 CHECK (max_visits > 0),
    visit_count              INTEGER NOT NULL DEFAULT 0 CHECK (visit_count >= 0),
    expires_at               TEXT NOT NULL,
    revoked_at               TEXT NULL,
    revoked_by               TEXT NULL REFERENCES users(id) ON DELETE SET NULL,
    revocation_reason        TEXT NULL,
    first_accessed_at        TEXT NULL,
    last_heartbeat_at        TEXT NULL,
    last_seen_at             TEXT NULL,
    last_activity_at         TEXT NULL,
    last_gps_at              TEXT NULL,
    last_latitude            REAL NULL,
    last_longitude           REAL NULL,
    last_accuracy_m          REAL NULL,
    background_since         TEXT NULL,
    disconnected_at          TEXT NULL,
    disconnect_reason        TEXT NULL,
    completed_at             TEXT NULL,
    created_by               TEXT NULL REFERENCES users(id) ON DELETE SET NULL,
    created_at               TEXT NOT NULL
);

INSERT INTO assessment_sessions_new (
    id, campaign_id, participant_id, access_token, status,
    connection_status, camera_stream_status, webrtc_status,
    live_video_authorized, live_video_authorized_at, consent_accepted_at,
    max_visits, visit_count, expires_at, revoked_at, revoked_by,
    revocation_reason, first_accessed_at, last_heartbeat_at, last_seen_at,
    last_activity_at, last_gps_at, last_latitude, last_longitude, last_accuracy_m,
    background_since, disconnected_at, disconnect_reason, completed_at,
    created_by, created_at
)
SELECT
    id, campaign_id, participant_id, access_token, status,
    connection_status, camera_stream_status, webrtc_status,
    live_video_authorized, live_video_authorized_at, consent_accepted_at,
    max_visits, visit_count, expires_at, revoked_at, revoked_by,
    revocation_reason, first_accessed_at, last_heartbeat_at, last_seen_at,
    last_activity_at, last_gps_at, last_latitude, last_longitude, last_accuracy_m,
    background_since, disconnected_at, disconnect_reason, completed_at,
    created_by, created_at
FROM assessment_sessions;

DROP TABLE assessment_sessions;
ALTER TABLE assessment_sessions_new RENAME TO assessment_sessions;

CREATE INDEX idx_assessment_sessions_campaign_status ON assessment_sessions(campaign_id, status);
CREATE INDEX idx_assessment_sessions_participant ON assessment_sessions(participant_id);
CREATE INDEX idx_assessment_sessions_expires_at ON assessment_sessions(expires_at);
CREATE INDEX idx_assessment_sessions_conn_hb ON assessment_sessions(connection_status, last_heartbeat_at);
