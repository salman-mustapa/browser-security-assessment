-- Browser Security Assessment Platform (BSAP)
-- Initial SQLite Schema Migration

-- 1. Platform Users (RBAC: admin, assessor, viewer)
CREATE TABLE users (
    id                 TEXT PRIMARY KEY NOT NULL,
    email              TEXT NOT NULL UNIQUE,
    display_name       TEXT NOT NULL,
    password_hash      TEXT NOT NULL,
    role               TEXT NOT NULL CHECK (role IN ('admin', 'assessor', 'viewer')),
    is_active          INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    failed_login_count INTEGER NOT NULL DEFAULT 0,
    locked_until       TEXT NULL,
    last_login_at      TEXT NULL,
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL
);

-- 2. Authenticated Admin/Staff Sessions (cookie token stored as SHA-256 hash)
CREATE TABLE auth_sessions (
    id           TEXT PRIMARY KEY NOT NULL,
    user_id      TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash   TEXT NOT NULL UNIQUE,
    csrf_token   TEXT NOT NULL,
    ip_address   TEXT NULL,
    user_agent   TEXT NULL,
    expires_at   TEXT NOT NULL,
    revoked_at   TEXT NULL,
    created_at   TEXT NOT NULL,
    last_seen_at TEXT NOT NULL
);

-- 3. Registered Assessment Participants
CREATE TABLE participants (
    id           TEXT PRIMARY KEY NOT NULL,
    identifier   TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    department   TEXT NULL,
    notes        TEXT NULL,
    created_by   TEXT NULL REFERENCES users(id) ON DELETE SET NULL,
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL
);

-- 4. Security Assessment Campaigns
CREATE TABLE campaigns (
    id                        TEXT PRIMARY KEY NOT NULL,
    name                      TEXT NOT NULL,
    slug                      TEXT NOT NULL UNIQUE,
    description               TEXT NULL,
    status                    TEXT NOT NULL DEFAULT 'draft'
                              CHECK (status IN ('draft', 'active', 'paused', 'completed', 'archived')),
    authorization_notice      TEXT NOT NULL,
    collect_geolocation       INTEGER NOT NULL DEFAULT 1 CHECK (collect_geolocation IN (0, 1)),
    collect_camera_permission INTEGER NOT NULL DEFAULT 1 CHECK (collect_camera_permission IN (0, 1)),
    default_session_ttl_hours INTEGER NOT NULL DEFAULT 72 CHECK (default_session_ttl_hours > 0),
    default_max_visits        INTEGER NOT NULL DEFAULT 3 CHECK (default_max_visits > 0),
    retention_days            INTEGER NULL CHECK (retention_days IS NULL OR retention_days > 0),
    starts_at                 TEXT NULL,
    ends_at                   TEXT NULL,
    created_by                TEXT NULL REFERENCES users(id) ON DELETE SET NULL,
    created_at                TEXT NOT NULL,
    updated_at                TEXT NOT NULL
);

-- 5. Unique Cryptographic Assessment Sessions
CREATE TABLE assessment_sessions (
    id                TEXT PRIMARY KEY NOT NULL,
    campaign_id       TEXT NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
    participant_id    TEXT NULL REFERENCES participants(id) ON DELETE SET NULL,
    access_token      TEXT NOT NULL UNIQUE,
    status            TEXT NOT NULL DEFAULT 'pending'
                      CHECK (status IN ('pending', 'in_progress', 'completed', 'expired', 'revoked')),
    max_visits        INTEGER NOT NULL DEFAULT 3 CHECK (max_visits > 0),
    visit_count       INTEGER NOT NULL DEFAULT 0 CHECK (visit_count >= 0),
    expires_at        TEXT NOT NULL,
    revoked_at        TEXT NULL,
    revoked_by        TEXT NULL REFERENCES users(id) ON DELETE SET NULL,
    revocation_reason TEXT NULL,
    first_accessed_at TEXT NULL,
    completed_at      TEXT NULL,
    created_by        TEXT NULL REFERENCES users(id) ON DELETE SET NULL,
    created_at        TEXT NOT NULL
);

-- 6. Browser & IP-Based Network Assessment Results
CREATE TABLE browser_assessments (
    id              TEXT PRIMARY KEY NOT NULL,
    session_id      TEXT NOT NULL REFERENCES assessment_sessions(id) ON DELETE CASCADE,
    campaign_id     TEXT NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
    user_agent      TEXT NOT NULL,
    browser_name    TEXT NOT NULL,
    browser_version TEXT NULL,
    os_name         TEXT NOT NULL,
    os_version      TEXT NULL,
    device_category TEXT NOT NULL
                    CHECK (device_category IN ('desktop', 'mobile', 'tablet', 'bot', 'unknown')),
    screen_width    INTEGER NULL,
    screen_height   INTEGER NULL,
    viewport_width  INTEGER NULL,
    viewport_height INTEGER NULL,
    pixel_ratio     REAL NULL,
    language        TEXT NULL,
    languages_json  TEXT NULL,
    timezone        TEXT NULL,
    platform        TEXT NULL,
    cookies_enabled INTEGER NULL CHECK (cookies_enabled IN (0, 1)),
    do_not_track    TEXT NULL,
    ip_address      TEXT NOT NULL,
    ip_network_type TEXT NOT NULL DEFAULT 'unknown'
                    CHECK (ip_network_type IN ('public', 'private', 'loopback', 'unknown')),
    ip_asn          INTEGER NULL,
    ip_org          TEXT NULL,
    ip_country_code TEXT NULL,
    ip_country_name TEXT NULL,
    ip_region       TEXT NULL,
    ip_city         TEXT NULL,
    ip_latitude     REAL NULL,
    ip_longitude    REAL NULL,
    recorded_at     TEXT NOT NULL
);

-- 7. Geolocation Permission & Explicit GPS Assessment Results
CREATE TABLE geolocation_assessments (
    id                       TEXT PRIMARY KEY NOT NULL,
    session_id               TEXT NOT NULL REFERENCES assessment_sessions(id) ON DELETE CASCADE,
    campaign_id              TEXT NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
    api_supported            INTEGER NOT NULL CHECK (api_supported IN (0, 1)),
    initial_permission_state TEXT NOT NULL
                             CHECK (initial_permission_state IN ('granted', 'prompt', 'denied', 'unsupported', 'unknown')),
    outcome                  TEXT NOT NULL
                             CHECK (outcome IN ('granted', 'denied', 'dismissed', 'position_unavailable', 'timeout', 'unsupported', 'skipped')),
    source_type              TEXT NOT NULL DEFAULT 'none'
                             CHECK (source_type IN ('browser_gps', 'none')),
    gps_latitude             REAL NULL,
    gps_longitude            REAL NULL,
    gps_accuracy_m           REAL NULL,
    response_ms              INTEGER NULL,
    error_code               INTEGER NULL,
    recorded_at              TEXT NOT NULL,
    CHECK (
        (outcome = 'granted' AND source_type = 'browser_gps' AND gps_latitude IS NOT NULL AND gps_longitude IS NOT NULL)
        OR (outcome != 'granted' AND source_type = 'none' AND gps_latitude IS NULL AND gps_longitude IS NULL)
    )
);

-- 8. Camera Permission Assessment Results (Metadata Only — Zero Media Stored)
CREATE TABLE camera_assessments (
    id                       TEXT PRIMARY KEY NOT NULL,
    session_id               TEXT NOT NULL REFERENCES assessment_sessions(id) ON DELETE CASCADE,
    campaign_id              TEXT NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
    api_supported            INTEGER NOT NULL CHECK (api_supported IN (0, 1)),
    is_secure_context        INTEGER NOT NULL CHECK (is_secure_context IN (0, 1)),
    device_available         INTEGER NULL CHECK (device_available IN (0, 1)),
    camera_device_count      INTEGER NULL CHECK (camera_device_count >= 0),
    initial_permission_state TEXT NOT NULL
                             CHECK (initial_permission_state IN ('granted', 'prompt', 'denied', 'unsupported', 'unknown')),
    outcome                  TEXT NOT NULL
                             CHECK (outcome IN ('granted', 'denied', 'dismissed', 'no_device', 'in_use', 'unsupported', 'skipped')),
    response_ms              INTEGER NULL,
    error_name               TEXT NULL,
    recorded_at              TEXT NOT NULL
);

-- 9. Unified Assessment Session Timeline & Real-Time Activity Log
CREATE TABLE assessment_events (
    id            TEXT PRIMARY KEY NOT NULL,
    session_id    TEXT NOT NULL REFERENCES assessment_sessions(id) ON DELETE CASCADE,
    campaign_id   TEXT NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
    event_type    TEXT NOT NULL CHECK (event_type IN (
        'session_opened',
        'consent_accepted',
        'browser_collected',
        'geolocation_checked',
        'camera_checked',
        'session_completed',
        'session_revoked',
        'session_expired'
    )),
    summary       TEXT NOT NULL,
    metadata_json TEXT NULL,
    ip_address    TEXT NULL,
    created_at    TEXT NOT NULL
);

-- 10. Immutable Security & Administrative Audit Logs
CREATE TABLE audit_logs (
    id            TEXT PRIMARY KEY NOT NULL,
    actor_user_id TEXT NULL REFERENCES users(id) ON DELETE SET NULL,
    actor_email   TEXT NULL,
    actor_role    TEXT NULL,
    action        TEXT NOT NULL,
    target_type   TEXT NULL,
    target_id     TEXT NULL,
    outcome       TEXT NOT NULL CHECK (outcome IN ('success', 'failure', 'denied')),
    ip_address    TEXT NULL,
    user_agent    TEXT NULL,
    details_json  TEXT NULL,
    created_at    TEXT NOT NULL
);

-- 11. Runtime Application Settings
CREATE TABLE app_settings (
    key        TEXT PRIMARY KEY NOT NULL,
    value      TEXT NOT NULL,
    updated_by TEXT NULL REFERENCES users(id) ON DELETE SET NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_auth_sessions_user_id ON auth_sessions(user_id);
CREATE INDEX idx_auth_sessions_expires_at ON auth_sessions(expires_at);

CREATE INDEX idx_campaigns_status ON campaigns(status);

CREATE INDEX idx_assessment_sessions_campaign_status ON assessment_sessions(campaign_id, status);
CREATE INDEX idx_assessment_sessions_participant ON assessment_sessions(participant_id);
CREATE INDEX idx_assessment_sessions_expires_at ON assessment_sessions(expires_at);

CREATE INDEX idx_browser_assessments_campaign_recorded ON browser_assessments(campaign_id, recorded_at DESC);
CREATE INDEX idx_browser_assessments_session ON browser_assessments(session_id);

CREATE INDEX idx_geolocation_assessments_campaign_outcome ON geolocation_assessments(campaign_id, outcome);
CREATE INDEX idx_geolocation_assessments_session ON geolocation_assessments(session_id);

CREATE INDEX idx_camera_assessments_campaign_outcome ON camera_assessments(campaign_id, outcome);
CREATE INDEX idx_camera_assessments_session ON camera_assessments(session_id);

CREATE INDEX idx_assessment_events_campaign_created ON assessment_events(campaign_id, created_at DESC);
CREATE INDEX idx_assessment_events_session_created ON assessment_events(session_id, created_at ASC);

CREATE INDEX idx_audit_logs_created ON audit_logs(created_at DESC);
CREATE INDEX idx_audit_logs_actor_action ON audit_logs(actor_user_id, action);

INSERT INTO app_settings (key, value, updated_at)
VALUES ('default_retention_days', '90', '2026-01-01T00:00:00Z');
