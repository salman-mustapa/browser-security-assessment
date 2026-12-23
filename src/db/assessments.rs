use sqlx::SqlitePool;

use crate::domain::assessment::{
    AssessmentEvent, BrowserAssessment, CameraAssessment, GeolocationAssessment, RecentActivityRow,
};
use crate::error::AppResult;

pub async fn insert_browser_assessment(
    pool: &SqlitePool,
    row: &BrowserAssessment,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO browser_assessments ( \
            id, session_id, campaign_id, user_agent, browser_name, browser_version, \
            os_name, os_version, device_category, screen_width, screen_height, \
            viewport_width, viewport_height, pixel_ratio, language, languages_json, \
            timezone, platform, cookies_enabled, do_not_track, \
            ip_address, ip_network_type, ip_asn, ip_org, ip_country_code, \
            ip_country_name, ip_region, ip_city, ip_latitude, ip_longitude, recorded_at \
         ) VALUES ( \
            ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, \
            ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ? \
         )",
    )
    .bind(&row.id)
    .bind(&row.session_id)
    .bind(&row.campaign_id)
    .bind(&row.user_agent)
    .bind(&row.browser_name)
    .bind(&row.browser_version)
    .bind(&row.os_name)
    .bind(&row.os_version)
    .bind(&row.device_category)
    .bind(row.screen_width)
    .bind(row.screen_height)
    .bind(row.viewport_width)
    .bind(row.viewport_height)
    .bind(row.pixel_ratio)
    .bind(&row.language)
    .bind(&row.languages_json)
    .bind(&row.timezone)
    .bind(&row.platform)
    .bind(row.cookies_enabled)
    .bind(&row.do_not_track)
    .bind(&row.ip_address)
    .bind(&row.ip_network_type)
    .bind(row.ip_asn)
    .bind(&row.ip_org)
    .bind(&row.ip_country_code)
    .bind(&row.ip_country_name)
    .bind(&row.ip_region)
    .bind(&row.ip_city)
    .bind(row.ip_latitude)
    .bind(row.ip_longitude)
    .bind(&row.recorded_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn insert_geolocation_assessment(
    pool: &SqlitePool,
    row: &GeolocationAssessment,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO geolocation_assessments ( \
            id, session_id, campaign_id, api_supported, initial_permission_state, \
            outcome, source_type, gps_latitude, gps_longitude, gps_accuracy_m, \
            response_ms, error_code, recorded_at \
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&row.id)
    .bind(&row.session_id)
    .bind(&row.campaign_id)
    .bind(row.api_supported)
    .bind(&row.initial_permission_state)
    .bind(&row.outcome)
    .bind(&row.source_type)
    .bind(row.gps_latitude)
    .bind(row.gps_longitude)
    .bind(row.gps_accuracy_m)
    .bind(row.response_ms)
    .bind(row.error_code)
    .bind(&row.recorded_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn insert_camera_assessment(pool: &SqlitePool, row: &CameraAssessment) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO camera_assessments ( \
            id, session_id, campaign_id, api_supported, is_secure_context, \
            device_available, camera_device_count, initial_permission_state, \
            outcome, stream_status, stream_width, stream_height, \
            response_ms, error_name, recorded_at \
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&row.id)
    .bind(&row.session_id)
    .bind(&row.campaign_id)
    .bind(row.api_supported)
    .bind(row.is_secure_context)
    .bind(row.device_available)
    .bind(row.camera_device_count)
    .bind(&row.initial_permission_state)
    .bind(&row.outcome)
    .bind(&row.stream_status)
    .bind(row.stream_width)
    .bind(row.stream_height)
    .bind(row.response_ms)
    .bind(&row.error_name)
    .bind(&row.recorded_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_latest_camera_stream(
    pool: &SqlitePool,
    session_id: &str,
    stream_status: &str,
    stream_width: Option<i64>,
    stream_height: Option<i64>,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE camera_assessments \
         SET stream_status = ?, \
             stream_width = COALESCE(?, stream_width), \
             stream_height = COALESCE(?, stream_height) \
         WHERE id = (SELECT id FROM camera_assessments WHERE session_id = ? ORDER BY recorded_at DESC LIMIT 1)",
    )
    .bind(stream_status)
    .bind(stream_width)
    .bind(stream_height)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn insert_event(pool: &SqlitePool, event: &AssessmentEvent) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO assessment_events (id, session_id, campaign_id, event_type, summary, \
         metadata_json, ip_address, created_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&event.id)
    .bind(&event.session_id)
    .bind(&event.campaign_id)
    .bind(&event.event_type)
    .bind(&event.summary)
    .bind(&event.metadata_json)
    .bind(&event.ip_address)
    .bind(&event.created_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_session_events(
    pool: &SqlitePool,
    session_id: &str,
) -> AppResult<Vec<AssessmentEvent>> {
    let rows = sqlx::query_as::<_, AssessmentEvent>(
        "SELECT id, session_id, campaign_id, event_type, summary, metadata_json, ip_address, created_at \
         FROM assessment_events WHERE session_id = ? ORDER BY created_at ASC",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn latest_browser_for_session(
    pool: &SqlitePool,
    session_id: &str,
) -> AppResult<Option<BrowserAssessment>> {
    let row = sqlx::query_as::<_, BrowserAssessment>(
        "SELECT id, session_id, campaign_id, user_agent, browser_name, browser_version, \
         os_name, os_version, device_category, screen_width, screen_height, viewport_width, \
         viewport_height, pixel_ratio, language, languages_json, timezone, platform, \
         cookies_enabled, do_not_track, ip_address, ip_network_type, ip_asn, ip_org, \
         ip_country_code, ip_country_name, ip_region, ip_city, ip_latitude, ip_longitude, recorded_at \
         FROM browser_assessments WHERE session_id = ? ORDER BY recorded_at DESC LIMIT 1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn latest_geo_for_session(
    pool: &SqlitePool,
    session_id: &str,
) -> AppResult<Option<GeolocationAssessment>> {
    let row = sqlx::query_as::<_, GeolocationAssessment>(
        "SELECT id, session_id, campaign_id, api_supported, initial_permission_state, \
         outcome, source_type, gps_latitude, gps_longitude, gps_accuracy_m, \
         response_ms, error_code, recorded_at \
         FROM geolocation_assessments WHERE session_id = ? ORDER BY recorded_at DESC LIMIT 1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn list_geo_history_for_session(
    pool: &SqlitePool,
    session_id: &str,
    limit: i64,
) -> AppResult<Vec<GeolocationAssessment>> {
    let rows = sqlx::query_as::<_, GeolocationAssessment>(
        "SELECT id, session_id, campaign_id, api_supported, initial_permission_state, \
         outcome, source_type, gps_latitude, gps_longitude, gps_accuracy_m, \
         response_ms, error_code, recorded_at \
         FROM geolocation_assessments \
         WHERE session_id = ? AND outcome = 'granted' AND gps_latitude IS NOT NULL AND gps_longitude IS NOT NULL \
         ORDER BY recorded_at DESC LIMIT ?",
    )
    .bind(session_id)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn latest_camera_for_session(
    pool: &SqlitePool,
    session_id: &str,
) -> AppResult<Option<CameraAssessment>> {
    let row = sqlx::query_as::<_, CameraAssessment>(
        "SELECT id, session_id, campaign_id, api_supported, is_secure_context, \
         device_available, camera_device_count, initial_permission_state, \
         outcome, stream_status, stream_width, stream_height, \
         response_ms, error_name, recorded_at \
         FROM camera_assessments WHERE session_id = ? ORDER BY recorded_at DESC LIMIT 1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn list_recent_activity(
    pool: &SqlitePool,
    campaign_id: Option<&str>,
    limit: i64,
) -> AppResult<Vec<RecentActivityRow>> {
    let rows = if let Some(cid) = campaign_id {
        sqlx::query_as::<_, RecentActivityRow>(
            "SELECT \
                e.id, e.session_id, e.campaign_id, c.name AS campaign_name, \
                p.display_name AS participant_name, e.event_type, e.summary, \
                e.ip_address, e.created_at \
             FROM assessment_events e \
             INNER JOIN campaigns c ON c.id = e.campaign_id \
             INNER JOIN assessment_sessions s ON s.id = e.session_id \
             LEFT JOIN participants p ON p.id = s.participant_id \
             WHERE e.campaign_id = ? \
             ORDER BY e.created_at DESC \
             LIMIT ?",
        )
        .bind(cid)
        .bind(limit)
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query_as::<_, RecentActivityRow>(
            "SELECT \
                e.id, e.session_id, e.campaign_id, c.name AS campaign_name, \
                p.display_name AS participant_name, e.event_type, e.summary, \
                e.ip_address, e.created_at \
             FROM assessment_events e \
             INNER JOIN campaigns c ON c.id = e.campaign_id \
             INNER JOIN assessment_sessions s ON s.id = e.session_id \
             LEFT JOIN participants p ON p.id = s.participant_id \
             ORDER BY e.created_at DESC \
             LIMIT ?",
        )
        .bind(limit)
        .fetch_all(pool)
        .await?
    };

    Ok(rows)
}
