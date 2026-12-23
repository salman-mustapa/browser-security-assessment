use sqlx::SqlitePool;

use crate::domain::session::{AssessmentSession, SessionListItem, SessionWithResults};
use crate::error::AppResult;

const SESSION_COLUMNS: &str = "id, campaign_id, participant_id, access_token, status, \
    connection_status, camera_stream_status, webrtc_status, \
    live_video_authorized, live_video_authorized_at, consent_accepted_at, \
    max_visits, visit_count, expires_at, revoked_at, revoked_by, revocation_reason, \
    first_accessed_at, last_heartbeat_at, last_seen_at, last_activity_at, \
    last_gps_at, last_latitude, last_longitude, last_accuracy_m, \
    background_since, disconnected_at, disconnect_reason, \
    completed_at, created_by, created_at";

pub async fn create_session(pool: &SqlitePool, session: &AssessmentSession) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO assessment_sessions ( \
            id, campaign_id, participant_id, access_token, status, \
            connection_status, camera_stream_status, webrtc_status, \
            live_video_authorized, live_video_authorized_at, consent_accepted_at, \
            max_visits, visit_count, expires_at, revoked_at, revoked_by, \
            revocation_reason, first_accessed_at, last_heartbeat_at, last_seen_at, \
            last_activity_at, last_gps_at, last_latitude, last_longitude, last_accuracy_m, \
            background_since, disconnected_at, disconnect_reason, \
            completed_at, created_by, created_at \
         ) VALUES ( \
            ?, ?, ?, ?, ?, 'idle', 'idle', 'idle', \
            0, NULL, NULL, ?, ?, ?, NULL, NULL, NULL, \
            NULL, NULL, NULL, ?, NULL, NULL, NULL, NULL, \
            NULL, NULL, NULL, NULL, ?, ? \
         )",
    )
    .bind(&session.id)
    .bind(&session.campaign_id)
    .bind(&session.participant_id)
    .bind(&session.access_token)
    .bind(&session.status)
    .bind(session.max_visits)
    .bind(session.visit_count)
    .bind(&session.expires_at)
    .bind(&session.created_at)
    .bind(&session.created_by)
    .bind(&session.created_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn find_by_token(pool: &SqlitePool, token: &str) -> AppResult<Option<AssessmentSession>> {
    let q = format!("SELECT {SESSION_COLUMNS} FROM assessment_sessions WHERE access_token = ?");
    let row = sqlx::query_as::<_, AssessmentSession>(&q)
        .bind(token)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

pub async fn find_by_id(pool: &SqlitePool, id: &str) -> AppResult<Option<AssessmentSession>> {
    let q = format!("SELECT {SESSION_COLUMNS} FROM assessment_sessions WHERE id = ?");
    let row = sqlx::query_as::<_, AssessmentSession>(&q)
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

pub async fn find_detail_by_id(pool: &SqlitePool, id: &str) -> AppResult<Option<SessionListItem>> {
    let row = sqlx::query_as::<_, SessionListItem>(
        "SELECT \
            s.id, s.campaign_id, c.name AS campaign_name, \
            s.participant_id, p.display_name AS participant_name, p.identifier AS participant_identifier, \
            s.access_token, s.status, s.connection_status, s.camera_stream_status, s.webrtc_status, \
            s.live_video_authorized, s.consent_accepted_at, \
            s.max_visits, s.visit_count, s.expires_at, \
            s.revoked_at, s.revocation_reason, s.first_accessed_at, \
            s.last_heartbeat_at, s.last_seen_at, s.last_activity_at, \
            s.last_gps_at, s.last_latitude, s.last_longitude, s.last_accuracy_m, \
            s.background_since, s.disconnected_at, s.disconnect_reason, \
            s.completed_at, s.created_at \
         FROM assessment_sessions s \
         INNER JOIN campaigns c ON c.id = s.campaign_id \
         LEFT JOIN participants p ON p.id = s.participant_id \
         WHERE s.id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub enum VisitAcquisition {
    /// Returning browser reload within the same distinct visit (counter NOT incremented).
    ReusedExisting { visit_count: i64 },
    /// Brand-new distinct visit atomically claimed within max_visits limit.
    NewVisit { visit_count: i64 },
    /// Session reached max_visits, expired, or became unavailable concurrently.
    LimitExceededOrUnavailable,
}

/// Atomically claims a distinct session visit without incrementing on page reloads
/// and without allowing concurrent requests to exceed `max_visits`.
pub async fn acquire_distinct_visit(
    pool: &SqlitePool,
    session_id: &str,
    existing_visit_key: Option<&str>,
    new_visit_key: &str,
    visit_row_id: &str,
    ip_address: &str,
    user_agent: &str,
    now: &str,
) -> AppResult<VisitAcquisition> {
    let mut tx = pool.begin().await?;

    // 1. Check if this browser already belongs to a recorded distinct visit for this session
    if let Some(key) = existing_visit_key {
        let existing: Option<(String,)> = sqlx::query_as(
            "SELECT id FROM assessment_session_visits WHERE session_id = ? AND visit_key = ?",
        )
        .bind(session_id)
        .bind(key)
        .fetch_optional(&mut *tx)
        .await?;

        if existing.is_some() {
            let res = sqlx::query(
                "UPDATE assessment_sessions \
                 SET last_heartbeat_at = ?, last_seen_at = ?, last_activity_at = ?, \
                     background_since = NULL, disconnected_at = NULL, disconnect_reason = NULL, \
                     connection_status = 'active' \
                 WHERE id = ? \
                   AND status NOT IN ('revoked', 'expired', 'completed') \
                   AND expires_at > ?",
            )
            .bind(now)
            .bind(now)
            .bind(now)
            .bind(session_id)
            .bind(now)
            .execute(&mut *tx)
            .await?;

            if res.rows_affected() == 0 {
                tx.rollback().await?;
                return Ok(VisitAcquisition::LimitExceededOrUnavailable);
            }

            let (count,): (i64,) =
                sqlx::query_as("SELECT visit_count FROM assessment_sessions WHERE id = ?")
                    .bind(session_id)
                    .fetch_one(&mut *tx)
                    .await?;
            tx.commit().await?;
            return Ok(VisitAcquisition::ReusedExisting { visit_count: count });
        }
    }

    // 2. Atomically increment visit_count ONLY if strictly below max_visits and still valid
    let res = sqlx::query(
        "UPDATE assessment_sessions \
         SET visit_count = visit_count + 1, \
             first_accessed_at = COALESCE(first_accessed_at, ?), \
             last_heartbeat_at = ?, \
             last_seen_at = ?, \
             last_activity_at = ?, \
             background_since = NULL, \
             disconnected_at = NULL, \
             disconnect_reason = NULL, \
             connection_status = 'active', \
             status = CASE WHEN status IN ('pending', 'incomplete') THEN 'in_progress' ELSE status END \
         WHERE id = ? \
           AND visit_count < max_visits \
           AND status NOT IN ('revoked', 'expired', 'completed') \
           AND expires_at > ?",
    )
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(session_id)
    .bind(now)
    .execute(&mut *tx)
    .await?;

    if res.rows_affected() == 0 {
        tx.rollback().await?;
        return Ok(VisitAcquisition::LimitExceededOrUnavailable);
    }

    sqlx::query(
        "INSERT INTO assessment_session_visits (id, session_id, visit_key, ip_address, user_agent, created_at) \
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(visit_row_id)
    .bind(session_id)
    .bind(new_visit_key)
    .bind(ip_address)
    .bind(user_agent)
    .bind(now)
    .execute(&mut *tx)
    .await?;

    let (new_count,): (i64,) =
        sqlx::query_as("SELECT visit_count FROM assessment_sessions WHERE id = ?")
            .bind(session_id)
            .fetch_one(&mut *tx)
            .await?;

    tx.commit().await?;
    Ok(VisitAcquisition::NewVisit {
        visit_count: new_count,
    })
}

pub async fn set_consent_and_live_video(
    pool: &SqlitePool,
    session_id: &str,
    authorized: bool,
    now: &str,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE assessment_sessions \
         SET consent_accepted_at = COALESCE(consent_accepted_at, ?), \
             live_video_authorized = ?, \
             live_video_authorized_at = CASE WHEN ? = 1 THEN ? ELSE NULL END, \
             camera_stream_status = CASE WHEN ? = 0 THEN 'disabled' WHEN camera_stream_status = 'disabled' THEN 'idle' ELSE camera_stream_status END, \
             webrtc_status = CASE WHEN ? = 0 THEN 'disabled' WHEN webrtc_status = 'disabled' THEN 'idle' ELSE webrtc_status END, \
             connection_status = 'active', \
             background_since = NULL, \
             last_activity_at = ?, \
             last_seen_at = ?, \
             last_heartbeat_at = ? \
         WHERE id = ? AND status NOT IN ('revoked', 'expired', 'completed')",
    )
    .bind(now)
    .bind(if authorized { 1 } else { 0 })
    .bind(if authorized { 1 } else { 0 })
    .bind(now)
    .bind(if authorized { 1 } else { 0 })
    .bind(if authorized { 1 } else { 0 })
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_camera_disabled(pool: &SqlitePool, session_id: &str, now: &str) -> AppResult<()> {
    sqlx::query(
        "UPDATE assessment_sessions \
         SET live_video_authorized = 0, \
             live_video_authorized_at = NULL, \
             camera_stream_status = 'disabled', \
             webrtc_status = 'disabled', \
             last_activity_at = ? \
         WHERE id = ? AND status NOT IN ('revoked', 'expired', 'completed')",
    )
    .bind(now)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn touch_heartbeat(
    pool: &SqlitePool,
    session_id: &str,
    is_hidden: bool,
    now: &str,
) -> AppResult<()> {
    let target_conn = if is_hidden { "background" } else { "active" };
    sqlx::query(
        "UPDATE assessment_sessions \
         SET connection_status = ?, \
             background_since = CASE WHEN ? = 'background' THEN COALESCE(background_since, ?) ELSE NULL END, \
             last_heartbeat_at = ?, \
             last_seen_at = ?, \
             last_activity_at = ?, \
             disconnected_at = NULL, \
             disconnect_reason = CASE WHEN ? = 'active' THEN NULL ELSE disconnect_reason END \
         WHERE id = ? AND status NOT IN ('revoked', 'expired', 'completed')",
    )
    .bind(target_conn)
    .bind(target_conn)
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(target_conn)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_background(
    pool: &SqlitePool,
    session_id: &str,
    reason: Option<&str>,
    now: &str,
) -> AppResult<u64> {
    let res = sqlx::query(
        "UPDATE assessment_sessions \
         SET connection_status = 'background', \
             background_since = COALESCE(background_since, ?), \
             last_heartbeat_at = ?, \
             last_seen_at = ?, \
             last_activity_at = ?, \
             disconnect_reason = COALESCE(?, disconnect_reason) \
         WHERE id = ? \
           AND status NOT IN ('revoked', 'expired', 'completed') \
           AND connection_status IN ('idle', 'active', 'background', 'stale')",
    )
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(reason)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

pub async fn mark_stale(pool: &SqlitePool, session_id: &str, now: &str) -> AppResult<u64> {
    let res = sqlx::query(
        "UPDATE assessment_sessions \
         SET connection_status = 'stale', \
             last_activity_at = ? \
         WHERE id = ? \
           AND status NOT IN ('revoked', 'expired', 'completed') \
           AND connection_status IN ('active', 'background')",
    )
    .bind(now)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

pub async fn touch_activity(pool: &SqlitePool, session_id: &str, now: &str) -> AppResult<()> {
    sqlx::query(
        "UPDATE assessment_sessions \
         SET last_activity_at = ?, \
             last_seen_at = COALESCE(last_seen_at, ?), \
             last_heartbeat_at = COALESCE(last_heartbeat_at, ?) \
         WHERE id = ?",
    )
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_last_gps(
    pool: &SqlitePool,
    session_id: &str,
    latitude: f64,
    longitude: f64,
    accuracy_m: Option<f64>,
    now: &str,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE assessment_sessions \
         SET last_gps_at = ?, \
             last_latitude = ?, \
             last_longitude = ?, \
             last_accuracy_m = ?, \
             last_seen_at = ?, \
             last_activity_at = ? \
         WHERE id = ? AND status NOT IN ('revoked', 'expired', 'completed')",
    )
    .bind(now)
    .bind(latitude)
    .bind(longitude)
    .bind(accuracy_m)
    .bind(now)
    .bind(now)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_camera_stream_status(
    pool: &SqlitePool,
    session_id: &str,
    stream_status: &str,
    now: &str,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE assessment_sessions \
         SET camera_stream_status = ?, \
             last_activity_at = ?, \
             last_seen_at = ?, \
             last_heartbeat_at = COALESCE(last_heartbeat_at, ?) \
         WHERE id = ?",
    )
    .bind(stream_status)
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_webrtc_status(
    pool: &SqlitePool,
    session_id: &str,
    webrtc_status: &str,
    now: &str,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE assessment_sessions \
         SET webrtc_status = ?, last_activity_at = ?, last_seen_at = ? \
         WHERE id = ?",
    )
    .bind(webrtc_status)
    .bind(now)
    .bind(now)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_incomplete(pool: &SqlitePool, session_id: &str, now: &str) -> AppResult<()> {
    sqlx::query(
        "UPDATE assessment_sessions \
         SET status = 'incomplete', last_activity_at = ? \
         WHERE id = ? AND status IN ('pending', 'in_progress')",
    )
    .bind(now)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_completed(pool: &SqlitePool, session_id: &str, now: &str) -> AppResult<()> {
    sqlx::query(
        "UPDATE assessment_sessions \
         SET status = 'completed', \
             connection_status = 'disconnected', \
             camera_stream_status = CASE WHEN camera_stream_status IN ('live', 'paused', 'reconnecting') THEN 'stopped' ELSE camera_stream_status END, \
             webrtc_status = CASE WHEN webrtc_status NOT IN ('idle', 'closed', 'disabled') THEN 'closed' ELSE webrtc_status END, \
             background_since = NULL, \
             completed_at = COALESCE(completed_at, ?), \
             last_activity_at = ?, \
             disconnected_at = COALESCE(disconnected_at, ?), \
             disconnect_reason = COALESCE(disconnect_reason, 'session_completed') \
         WHERE id = ? AND status IN ('pending', 'in_progress', 'incomplete')",
    )
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_disconnected(
    pool: &SqlitePool,
    session_id: &str,
    reason: &str,
    now: &str,
) -> AppResult<u64> {
    let res = sqlx::query(
        "UPDATE assessment_sessions \
         SET connection_status = 'disconnected', \
             camera_stream_status = CASE WHEN camera_stream_status IN ('live', 'paused', 'reconnecting') THEN 'stopped' ELSE camera_stream_status END, \
             webrtc_status = CASE WHEN webrtc_status NOT IN ('idle', 'closed', 'disabled') THEN 'disconnected' ELSE webrtc_status END, \
             disconnected_at = ?, \
             disconnect_reason = ?, \
             last_activity_at = ? \
         WHERE id = ? AND connection_status IN ('active', 'background', 'stale')",
    )
    .bind(now)
    .bind(reason)
    .bind(now)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

pub async fn list_stale_candidates(
    pool: &SqlitePool,
    cutoff_iso: &str,
) -> AppResult<Vec<AssessmentSession>> {
    let q = format!(
        "SELECT {SESSION_COLUMNS} FROM assessment_sessions \
         WHERE connection_status IN ('active', 'background') \
           AND status NOT IN ('completed', 'expired', 'revoked') \
           AND last_heartbeat_at IS NOT NULL \
           AND last_heartbeat_at <= ?"
    );
    let rows = sqlx::query_as::<_, AssessmentSession>(&q)
        .bind(cutoff_iso)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

pub async fn list_disconnect_candidates(
    pool: &SqlitePool,
    cutoff_iso: &str,
) -> AppResult<Vec<AssessmentSession>> {
    let q = format!(
        "SELECT {SESSION_COLUMNS} FROM assessment_sessions \
         WHERE connection_status IN ('active', 'background', 'stale') \
           AND status NOT IN ('completed', 'expired', 'revoked') \
           AND last_heartbeat_at IS NOT NULL \
           AND last_heartbeat_at <= ?"
    );
    let rows = sqlx::query_as::<_, AssessmentSession>(&q)
        .bind(cutoff_iso)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

pub async fn revoke_session(
    pool: &SqlitePool,
    session_id: &str,
    revoked_by: &str,
    reason: Option<&str>,
    now: &str,
) -> AppResult<u64> {
    let res = sqlx::query(
        "UPDATE assessment_sessions \
         SET status = 'revoked', \
             connection_status = 'disconnected', \
             camera_stream_status = CASE WHEN camera_stream_status IN ('live', 'paused', 'reconnecting') THEN 'stopped' ELSE camera_stream_status END, \
             webrtc_status = CASE WHEN webrtc_status NOT IN ('idle', 'closed', 'disabled') THEN 'closed' ELSE webrtc_status END, \
             live_video_authorized = 0, \
             background_since = NULL, \
             revoked_at = ?, revoked_by = ?, revocation_reason = ?, \
             disconnect_reason = 'session_revoked', \
             last_activity_at = ?, disconnected_at = COALESCE(disconnected_at, ?) \
         WHERE id = ? AND status != 'revoked'",
    )
    .bind(now)
    .bind(revoked_by)
    .bind(reason)
    .bind(now)
    .bind(now)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

const SESSION_WITH_RESULTS_SELECT: &str = "SELECT \
    s.id, s.campaign_id, c.name AS campaign_name, \
    s.participant_id, p.display_name AS participant_name, p.identifier AS participant_identifier, \
    s.access_token, s.status, s.connection_status, s.camera_stream_status, s.webrtc_status, \
    s.live_video_authorized, s.max_visits, s.visit_count, s.expires_at, \
    s.first_accessed_at, s.last_heartbeat_at, s.last_seen_at, s.last_activity_at, \
    s.last_gps_at, s.last_latitude, s.last_longitude, s.last_accuracy_m, \
    s.background_since, s.disconnected_at, s.disconnect_reason, \
    s.completed_at, s.created_at, \
    b.browser_name, b.browser_version, b.os_name, b.device_category, \
    b.screen_width, b.screen_height, b.timezone, \
    b.ip_address, b.ip_network_type, b.ip_country_name, b.ip_city, \
    g.outcome AS geo_outcome, \
    COALESCE(s.last_latitude, g.gps_latitude) AS gps_latitude, \
    COALESCE(s.last_longitude, g.gps_longitude) AS gps_longitude, \
    COALESCE(s.last_accuracy_m, g.gps_accuracy_m) AS gps_accuracy_m, \
    COALESCE(s.last_gps_at, g.recorded_at) AS geo_updated_at, \
    cam.outcome AS camera_outcome, cam.camera_device_count, cam.is_secure_context AS camera_is_secure_context, \
    cam.stream_width AS camera_stream_width, cam.stream_height AS camera_stream_height \
 FROM assessment_sessions s \
 INNER JOIN campaigns c ON c.id = s.campaign_id \
 LEFT JOIN participants p ON p.id = s.participant_id \
 LEFT JOIN browser_assessments b ON b.id = ( \
     SELECT id FROM browser_assessments WHERE session_id = s.id ORDER BY recorded_at DESC LIMIT 1 \
 ) \
 LEFT JOIN geolocation_assessments g ON g.id = ( \
     SELECT id FROM geolocation_assessments WHERE session_id = s.id ORDER BY recorded_at DESC LIMIT 1 \
 ) \
 LEFT JOIN camera_assessments cam ON cam.id = ( \
     SELECT id FROM camera_assessments WHERE session_id = s.id ORDER BY recorded_at DESC LIMIT 1 \
 )";

pub async fn list_with_results_for_campaign(
    pool: &SqlitePool,
    campaign_id: &str,
) -> AppResult<Vec<SessionWithResults>> {
    let q = format!(
        "{SESSION_WITH_RESULTS_SELECT} \
         WHERE s.campaign_id = ? \
         ORDER BY COALESCE(s.last_activity_at, s.created_at) DESC"
    );
    let rows = sqlx::query_as::<_, SessionWithResults>(&q)
        .bind(campaign_id)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

pub async fn list_recent_with_results(
    pool: &SqlitePool,
    limit: i64,
) -> AppResult<Vec<SessionWithResults>> {
    let q = format!(
        "{SESSION_WITH_RESULTS_SELECT} \
         ORDER BY CASE s.connection_status \
                    WHEN 'active' THEN 0 \
                    WHEN 'background' THEN 1 \
                    WHEN 'stale' THEN 2 \
                    ELSE 3 END, \
                  COALESCE(s.last_activity_at, s.created_at) DESC \
         LIMIT ?"
    );
    let rows = sqlx::query_as::<_, SessionWithResults>(&q)
        .bind(limit)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

pub async fn expire_overdue_sessions(pool: &SqlitePool, now: &str) -> AppResult<u64> {
    let res = sqlx::query(
        "UPDATE assessment_sessions \
         SET status = 'expired', \
             connection_status = 'disconnected', \
             camera_stream_status = CASE WHEN camera_stream_status IN ('live', 'paused', 'reconnecting') THEN 'stopped' ELSE camera_stream_status END, \
             webrtc_status = CASE WHEN webrtc_status NOT IN ('idle', 'closed', 'disabled') THEN 'closed' ELSE webrtc_status END, \
             background_since = NULL, \
             disconnected_at = COALESCE(disconnected_at, ?), \
             disconnect_reason = COALESCE(disconnect_reason, 'session_expired') \
         WHERE status IN ('pending', 'in_progress', 'incomplete') AND expires_at <= ?",
    )
    .bind(now)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}
