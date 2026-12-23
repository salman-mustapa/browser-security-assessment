-- Migration 5: Advanced session lifecycle states (active/background/stale/disconnected),
-- camera stream states (live/paused/reconnecting/unavailable/stopped),
-- WebRTC connection tracking, last_seen/last_location snapshots, and disconnect reasons.

-- 1. Rebuild assessment_sessions with expanded lifecycle & monitoring columns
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
                             CHECK (camera_stream_status IN ('idle', 'live', 'paused', 'reconnecting', 'unavailable', 'stopped')),
    webrtc_status            TEXT NOT NULL DEFAULT 'idle'
                             CHECK (webrtc_status IN ('idle', 'connecting', 'connected', 'reconnecting', 'relay_fallback', 'disconnected', 'failed', 'closed')),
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
    s.id,
    s.campaign_id,
    s.participant_id,
    s.access_token,
    s.status,
    CASE s.connection_status
        WHEN 'connected' THEN 'active'
        ELSE s.connection_status
    END,
    CASE s.camera_stream_status
        WHEN 'active' THEN 'live'
        WHEN 'error' THEN 'unavailable'
        ELSE s.camera_stream_status
    END,
    'idle',
    s.live_video_authorized,
    s.live_video_authorized_at,
    COALESCE(
        s.live_video_authorized_at,
        (SELECT created_at FROM assessment_events WHERE session_id = s.id AND event_type = 'consent_accepted' ORDER BY created_at DESC LIMIT 1)
    ),
    s.max_visits,
    s.visit_count,
    s.expires_at,
    s.revoked_at,
    s.revoked_by,
    s.revocation_reason,
    s.first_accessed_at,
    s.last_heartbeat_at,
    COALESCE(s.last_heartbeat_at, s.last_activity_at, s.first_accessed_at),
    s.last_activity_at,
    (SELECT recorded_at FROM geolocation_assessments WHERE session_id = s.id AND outcome = 'granted' AND gps_latitude IS NOT NULL ORDER BY recorded_at DESC LIMIT 1),
    (SELECT gps_latitude FROM geolocation_assessments WHERE session_id = s.id AND outcome = 'granted' AND gps_latitude IS NOT NULL ORDER BY recorded_at DESC LIMIT 1),
    (SELECT gps_longitude FROM geolocation_assessments WHERE session_id = s.id AND outcome = 'granted' AND gps_longitude IS NOT NULL ORDER BY recorded_at DESC LIMIT 1),
    (SELECT gps_accuracy_m FROM geolocation_assessments WHERE session_id = s.id AND outcome = 'granted' AND gps_latitude IS NOT NULL ORDER BY recorded_at DESC LIMIT 1),
    NULL,
    s.disconnected_at,
    NULL,
    s.completed_at,
    s.created_by,
    s.created_at
FROM assessment_sessions s;

DROP TABLE assessment_sessions;
ALTER TABLE assessment_sessions_new RENAME TO assessment_sessions;

CREATE INDEX idx_assessment_sessions_campaign_status ON assessment_sessions(campaign_id, status);
CREATE INDEX idx_assessment_sessions_participant ON assessment_sessions(participant_id);
CREATE INDEX idx_assessment_sessions_expires_at ON assessment_sessions(expires_at);
CREATE INDEX idx_assessment_sessions_conn_hb ON assessment_sessions(connection_status, last_heartbeat_at);

-- 2. Rebuild camera_assessments to support normalized camera lifecycle states
CREATE TABLE camera_assessments_new (
    id                       TEXT PRIMARY KEY NOT NULL,
    session_id               TEXT NOT NULL REFERENCES assessment_sessions(id) ON DELETE CASCADE,
    campaign_id              TEXT NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
    api_supported            INTEGER NOT NULL CHECK (api_supported IN (0, 1)),
    is_secure_context        INTEGER NOT NULL CHECK (is_secure_context IN (0, 1)),
    device_available         INTEGER NULL CHECK (device_available IN (0, 1)),
    camera_device_count      INTEGER NULL,
    initial_permission_state TEXT NOT NULL
                             CHECK (initial_permission_state IN ('granted', 'prompt', 'denied', 'unsupported', 'unknown')),
    outcome                  TEXT NOT NULL
                             CHECK (outcome IN ('granted', 'denied', 'dismissed', 'no_device', 'in_use', 'unsupported', 'skipped')),
    stream_status            TEXT NOT NULL DEFAULT 'idle'
                             CHECK (stream_status IN ('idle', 'live', 'paused', 'reconnecting', 'unavailable', 'stopped')),
    stream_width             INTEGER NULL,
    stream_height            INTEGER NULL,
    response_ms              INTEGER NULL,
    error_name               TEXT NULL,
    recorded_at              TEXT NOT NULL
);

INSERT INTO camera_assessments_new (
    id, session_id, campaign_id, api_supported, is_secure_context,
    device_available, camera_device_count, initial_permission_state,
    outcome, stream_status, stream_width, stream_height,
    response_ms, error_name, recorded_at
)
SELECT
    id, session_id, campaign_id, api_supported, is_secure_context,
    device_available, camera_device_count, initial_permission_state,
    outcome,
    CASE stream_status
        WHEN 'active' THEN 'live'
        WHEN 'error' THEN 'unavailable'
        ELSE stream_status
    END,
    stream_width, stream_height, response_ms, error_name, recorded_at
FROM camera_assessments;

DROP TABLE camera_assessments;
ALTER TABLE camera_assessments_new RENAME TO camera_assessments;

CREATE INDEX idx_camera_assessments_campaign ON camera_assessments(campaign_id, recorded_at DESC);
CREATE INDEX idx_camera_assessments_session ON camera_assessments(session_id);

-- 3. Expand assessment_events CHECK constraint for visibility, stale, WhatsApp, and WebRTC events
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
        'camera_stream_paused',
        'camera_stream_reconnecting',
        'camera_stream_unavailable',
        'camera_stream_stopped',
        'camera_checked',
        'webrtc_state_changed',
        'session_background',
        'session_resumed',
        'session_stale',
        'pagehide_signal',
        'whatsapp_opened',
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
