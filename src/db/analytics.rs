use sqlx::{FromRow, SqlitePool};

use crate::domain::assessment::{CountBucket, DashboardOverview, ExportRecord, GeoMapPoint};
use crate::error::AppResult;

pub async fn dashboard_overview(
    pool: &SqlitePool,
    campaign_id: Option<&str>,
) -> AppResult<DashboardOverview> {
    let (total_campaigns, active_campaigns): (i64, i64) = sqlx::query_as(
        "SELECT COUNT(*), COALESCE(SUM(CASE WHEN status = 'active' THEN 1 ELSE 0 END), 0) FROM campaigns",
    )
    .fetch_one(pool)
    .await?;

    let (total_participants,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM participants")
        .fetch_one(pool)
        .await?;

    let (connected_sessions, active_sessions, completed_sessions, camera_streams_active): (
        i64,
        i64,
        i64,
        i64,
    ) = if let Some(cid) = campaign_id {
        sqlx::query_as(
                "SELECT \
                    COALESCE(SUM(CASE WHEN connection_status IN ('active', 'background') THEN 1 ELSE 0 END), 0), \
                    COALESCE(SUM(CASE WHEN status IN ('pending', 'in_progress') THEN 1 ELSE 0 END), 0), \
                    COALESCE(SUM(CASE WHEN status = 'completed' THEN 1 ELSE 0 END), 0), \
                    COALESCE(SUM(CASE WHEN camera_stream_status = 'live' THEN 1 ELSE 0 END), 0) \
                 FROM assessment_sessions WHERE campaign_id = ?",
            )
            .bind(cid)
            .fetch_one(pool)
            .await?
    } else {
        sqlx::query_as(
                "SELECT \
                    COALESCE(SUM(CASE WHEN connection_status IN ('active', 'background') THEN 1 ELSE 0 END), 0), \
                    COALESCE(SUM(CASE WHEN status IN ('pending', 'in_progress') THEN 1 ELSE 0 END), 0), \
                    COALESCE(SUM(CASE WHEN status = 'completed' THEN 1 ELSE 0 END), 0), \
                    COALESCE(SUM(CASE WHEN camera_stream_status = 'live' THEN 1 ELSE 0 END), 0) \
                 FROM assessment_sessions",
            )
            .fetch_one(pool)
            .await?
    };

    let (total_assessments,): (i64,) = if let Some(cid) = campaign_id {
        sqlx::query_as("SELECT COUNT(*) FROM browser_assessments WHERE campaign_id = ?")
            .bind(cid)
            .fetch_one(pool)
            .await?
    } else {
        sqlx::query_as("SELECT COUNT(*) FROM browser_assessments")
            .fetch_one(pool)
            .await?
    };

    // Count distinct sessions for latest geo/camera outcomes so live watchPosition updates don't inflate KPI counts
    let (geo_granted, geo_denied_or_dismissed): (i64, i64) = if let Some(cid) = campaign_id {
        sqlx::query_as(
            "SELECT \
                COALESCE(SUM(CASE WHEN outcome = 'granted' THEN 1 ELSE 0 END), 0), \
                COALESCE(SUM(CASE WHEN outcome IN ('denied', 'dismissed') THEN 1 ELSE 0 END), 0) \
             FROM geolocation_assessments g \
             WHERE g.campaign_id = ? \
               AND g.id = (SELECT id FROM geolocation_assessments WHERE session_id = g.session_id ORDER BY recorded_at DESC LIMIT 1)",
        )
        .bind(cid)
        .fetch_one(pool)
        .await?
    } else {
        sqlx::query_as(
            "SELECT \
                COALESCE(SUM(CASE WHEN outcome = 'granted' THEN 1 ELSE 0 END), 0), \
                COALESCE(SUM(CASE WHEN outcome IN ('denied', 'dismissed') THEN 1 ELSE 0 END), 0) \
             FROM geolocation_assessments g \
             WHERE g.id = (SELECT id FROM geolocation_assessments WHERE session_id = g.session_id ORDER BY recorded_at DESC LIMIT 1)",
        )
        .fetch_one(pool)
        .await?
    };

    let (camera_granted, camera_denied_or_dismissed): (i64, i64) = if let Some(cid) = campaign_id {
        sqlx::query_as(
            "SELECT \
                COALESCE(SUM(CASE WHEN outcome = 'granted' THEN 1 ELSE 0 END), 0), \
                COALESCE(SUM(CASE WHEN outcome IN ('denied', 'dismissed') THEN 1 ELSE 0 END), 0) \
             FROM camera_assessments c \
             WHERE c.campaign_id = ? \
               AND c.id = (SELECT id FROM camera_assessments WHERE session_id = c.session_id ORDER BY recorded_at DESC LIMIT 1)",
        )
        .bind(cid)
        .fetch_one(pool)
        .await?
    } else {
        sqlx::query_as(
            "SELECT \
                COALESCE(SUM(CASE WHEN outcome = 'granted' THEN 1 ELSE 0 END), 0), \
                COALESCE(SUM(CASE WHEN outcome IN ('denied', 'dismissed') THEN 1 ELSE 0 END), 0) \
             FROM camera_assessments c \
             WHERE c.id = (SELECT id FROM camera_assessments WHERE session_id = c.session_id ORDER BY recorded_at DESC LIMIT 1)",
        )
        .fetch_one(pool)
        .await?
    };

    let browsers = count_grouped(pool, "browser_assessments", "browser_name", campaign_id).await?;
    let operating_systems =
        count_grouped(pool, "browser_assessments", "os_name", campaign_id).await?;
    let device_categories =
        count_grouped(pool, "browser_assessments", "device_category", campaign_id).await?;
    let geo_outcomes =
        count_grouped(pool, "geolocation_assessments", "outcome", campaign_id).await?;
    let camera_outcomes = count_grouped(pool, "camera_assessments", "outcome", campaign_id).await?;

    Ok(DashboardOverview {
        total_campaigns,
        active_campaigns,
        total_participants,
        connected_sessions,
        active_sessions,
        completed_sessions,
        total_assessments,
        geo_granted,
        geo_denied_or_dismissed,
        camera_granted,
        camera_denied_or_dismissed,
        camera_streams_active,
        browsers,
        operating_systems,
        device_categories,
        geo_outcomes,
        camera_outcomes,
    })
}

async fn count_grouped(
    pool: &SqlitePool,
    table: &str,
    column: &str,
    campaign_id: Option<&str>,
) -> AppResult<Vec<CountBucket>> {
    // Allowlist static table/column identifiers only
    let query = match (table, column, campaign_id.is_some()) {
        ("browser_assessments", "browser_name", false) => {
            "SELECT browser_name AS label, COUNT(*) AS count FROM browser_assessments GROUP BY browser_name ORDER BY count DESC LIMIT 8"
        }
        ("browser_assessments", "browser_name", true) => {
            "SELECT browser_name AS label, COUNT(*) AS count FROM browser_assessments WHERE campaign_id = ? GROUP BY browser_name ORDER BY count DESC LIMIT 8"
        }
        ("browser_assessments", "os_name", false) => {
            "SELECT os_name AS label, COUNT(*) AS count FROM browser_assessments GROUP BY os_name ORDER BY count DESC LIMIT 8"
        }
        ("browser_assessments", "os_name", true) => {
            "SELECT os_name AS label, COUNT(*) AS count FROM browser_assessments WHERE campaign_id = ? GROUP BY os_name ORDER BY count DESC LIMIT 8"
        }
        ("browser_assessments", "device_category", false) => {
            "SELECT device_category AS label, COUNT(*) AS count FROM browser_assessments GROUP BY device_category ORDER BY count DESC LIMIT 8"
        }
        ("browser_assessments", "device_category", true) => {
            "SELECT device_category AS label, COUNT(*) AS count FROM browser_assessments WHERE campaign_id = ? GROUP BY device_category ORDER BY count DESC LIMIT 8"
        }
        ("geolocation_assessments", "outcome", false) => {
            "SELECT outcome AS label, COUNT(*) AS count FROM geolocation_assessments GROUP BY outcome ORDER BY count DESC"
        }
        ("geolocation_assessments", "outcome", true) => {
            "SELECT outcome AS label, COUNT(*) AS count FROM geolocation_assessments WHERE campaign_id = ? GROUP BY outcome ORDER BY count DESC"
        }
        ("camera_assessments", "outcome", false) => {
            "SELECT outcome AS label, COUNT(*) AS count FROM camera_assessments GROUP BY outcome ORDER BY count DESC"
        }
        ("camera_assessments", "outcome", true) => {
            "SELECT outcome AS label, COUNT(*) AS count FROM camera_assessments WHERE campaign_id = ? GROUP BY outcome ORDER BY count DESC"
        }
        _ => return Ok(Vec::new()),
    };

    let rows = if let Some(cid) = campaign_id {
        sqlx::query_as::<_, CountBucket>(query)
            .bind(cid)
            .fetch_all(pool)
            .await?
    } else {
        sqlx::query_as::<_, CountBucket>(query)
            .fetch_all(pool)
            .await?
    };

    Ok(rows)
}

#[derive(FromRow)]
struct IpGeoRow {
    session_id: String,
    campaign_id: String,
    campaign_name: String,
    participant_name: Option<String>,
    ip_latitude: f64,
    ip_longitude: f64,
    ip_city: Option<String>,
    ip_country_name: Option<String>,
    ip_address: String,
    recorded_at: String,
}

#[derive(FromRow)]
struct GpsGeoRow {
    session_id: String,
    campaign_id: String,
    campaign_name: String,
    participant_name: Option<String>,
    connection_status: String,
    session_status: String,
    gps_latitude: f64,
    gps_longitude: f64,
    gps_accuracy_m: Option<f64>,
    recorded_at: String,
}

pub async fn geo_map_points(
    pool: &SqlitePool,
    campaign_id: Option<&str>,
    session_id: Option<&str>,
    include_history: bool,
) -> AppResult<Vec<GeoMapPoint>> {
    let ip_rows = sqlx::query_as::<_, IpGeoRow>(
        "SELECT b.session_id, b.campaign_id, c.name AS campaign_name, \
                p.display_name AS participant_name, \
                b.ip_latitude, b.ip_longitude, b.ip_city, b.ip_country_name, \
                b.ip_address, b.recorded_at \
         FROM browser_assessments b \
         INNER JOIN campaigns c ON c.id = b.campaign_id \
         INNER JOIN assessment_sessions s ON s.id = b.session_id \
         LEFT JOIN participants p ON p.id = s.participant_id \
         WHERE (? IS NULL OR b.campaign_id = ?) \
           AND (? IS NULL OR b.session_id = ?) \
           AND b.ip_latitude IS NOT NULL AND b.ip_longitude IS NOT NULL \
         ORDER BY b.recorded_at DESC LIMIT 500",
    )
    .bind(campaign_id)
    .bind(campaign_id)
    .bind(session_id)
    .bind(session_id)
    .fetch_all(pool)
    .await?;

    // Return ONLY the latest GPS position per session so live watchPosition() moves the pin cleanly
    let gps_rows = sqlx::query_as::<_, GpsGeoRow>(
        "SELECT g.session_id, g.campaign_id, c.name AS campaign_name, \
                p.display_name AS participant_name, \
                s.connection_status, s.status AS session_status, \
                g.gps_latitude, g.gps_longitude, g.gps_accuracy_m, g.recorded_at \
         FROM geolocation_assessments g \
         INNER JOIN campaigns c ON c.id = g.campaign_id \
         INNER JOIN assessment_sessions s ON s.id = g.session_id \
         LEFT JOIN participants p ON p.id = s.participant_id \
         WHERE (? IS NULL OR g.campaign_id = ?) \
           AND (? IS NULL OR g.session_id = ?) \
           AND g.outcome = 'granted' \
           AND g.gps_latitude IS NOT NULL AND g.gps_longitude IS NOT NULL \
           AND g.id = (SELECT id FROM geolocation_assessments WHERE session_id = g.session_id AND outcome = 'granted' ORDER BY recorded_at DESC LIMIT 1) \
         ORDER BY g.recorded_at DESC LIMIT 500",
    )
    .bind(campaign_id)
    .bind(campaign_id)
    .bind(session_id)
    .bind(session_id)
    .fetch_all(pool)
    .await?;

    let history_rows = if include_history && session_id.is_some() {
        sqlx::query_as::<_, GpsGeoRow>(
            "SELECT g.session_id, g.campaign_id, c.name AS campaign_name, \
                    p.display_name AS participant_name, \
                    s.connection_status, s.status AS session_status, \
                    g.gps_latitude, g.gps_longitude, g.gps_accuracy_m, g.recorded_at \
             FROM geolocation_assessments g \
             INNER JOIN campaigns c ON c.id = g.campaign_id \
             INNER JOIN assessment_sessions s ON s.id = g.session_id \
             LEFT JOIN participants p ON p.id = s.participant_id \
             WHERE g.session_id = ? \
               AND g.outcome = 'granted' \
               AND g.gps_latitude IS NOT NULL AND g.gps_longitude IS NOT NULL \
             ORDER BY g.recorded_at ASC LIMIT 200",
        )
        .bind(session_id)
        .fetch_all(pool)
        .await?
    } else {
        Vec::new()
    };

    let mut points = Vec::with_capacity(ip_rows.len() + gps_rows.len() + history_rows.len());

    for r in ip_rows {
        let city = r.ip_city.unwrap_or_else(|| "Unknown city".to_string());
        let country = r.ip_country_name.unwrap_or_else(|| "Unknown".to_string());
        points.push(GeoMapPoint {
            session_id: r.session_id,
            campaign_id: r.campaign_id,
            campaign_name: r.campaign_name,
            participant_name: r.participant_name,
            source: "ip_approximate".to_string(),
            latitude: r.ip_latitude,
            longitude: r.ip_longitude,
            accuracy_m: None,
            label: format!("IP approx: {city}, {country} ({})", r.ip_address),
            recorded_at: r.recorded_at,
        });
    }

    for r in history_rows {
        let acc_text = r
            .gps_accuracy_m
            .map(|a| format!(" (±{:.0}m)", a))
            .unwrap_or_default();
        points.push(GeoMapPoint {
            session_id: r.session_id,
            campaign_id: r.campaign_id,
            campaign_name: r.campaign_name,
            participant_name: r.participant_name,
            source: "browser_gps_history".to_string(),
            latitude: r.gps_latitude,
            longitude: r.gps_longitude,
            accuracy_m: r.gps_accuracy_m,
            label: format!("Location history point{acc_text}"),
            recorded_at: r.recorded_at,
        });
    }

    let now_utc = chrono::Utc::now();
    for r in gps_rows {
        let acc_text = r
            .gps_accuracy_m
            .map(|a| format!(" (±{:.0}m)", a))
            .unwrap_or_default();
        let is_live = r.connection_status == "active"
            && !matches!(
                r.session_status.as_str(),
                "completed" | "expired" | "revoked"
            )
            && chrono::DateTime::parse_from_rfc3339(&r.recorded_at)
                .map(|dt| {
                    now_utc.signed_duration_since(dt.with_timezone(&chrono::Utc))
                        <= chrono::Duration::seconds(60)
                })
                .unwrap_or(false);
        let prefix = if is_live {
            "LIVE Browser GPS"
        } else {
            "Last Known Browser GPS"
        };
        points.push(GeoMapPoint {
            session_id: r.session_id,
            campaign_id: r.campaign_id,
            campaign_name: r.campaign_name,
            participant_name: r.participant_name,
            source: "browser_gps".to_string(),
            latitude: r.gps_latitude,
            longitude: r.gps_longitude,
            accuracy_m: r.gps_accuracy_m,
            label: format!("{prefix}{acc_text}"),
            recorded_at: r.recorded_at,
        });
    }

    Ok(points)
}

pub async fn export_records(
    pool: &SqlitePool,
    campaign_id: Option<&str>,
) -> AppResult<Vec<ExportRecord>> {
    let base_select = "SELECT \
        s.id AS session_id, \
        c.name AS campaign_name, \
        p.identifier AS participant_identifier, \
        p.display_name AS participant_name, \
        p.department AS department, \
        s.status AS session_status, \
        b.browser_name, b.browser_version, b.os_name, b.os_version, b.device_category, \
        b.screen_width, b.screen_height, b.language, b.timezone, \
        b.ip_address, b.ip_network_type, b.ip_org, b.ip_country_name AS ip_country, \
        b.ip_city, b.ip_latitude, b.ip_longitude, \
        g.api_supported AS geo_api_supported, g.initial_permission_state AS geo_initial_state, \
        g.outcome AS geo_outcome, g.source_type AS geo_source_type, \
        g.gps_latitude, g.gps_longitude, g.gps_accuracy_m, \
        cam.api_supported AS camera_api_supported, cam.device_available AS camera_device_available, \
        cam.camera_device_count, cam.initial_permission_state AS camera_initial_state, \
        cam.outcome AS camera_outcome, \
        s.completed_at, s.created_at \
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

    let rows = if let Some(cid) = campaign_id {
        let q = format!("{base_select} WHERE s.campaign_id = ? ORDER BY s.created_at DESC");
        sqlx::query_as::<_, ExportRecord>(&q)
            .bind(cid)
            .fetch_all(pool)
            .await?
    } else {
        let q = format!("{base_select} ORDER BY s.created_at DESC");
        sqlx::query_as::<_, ExportRecord>(&q)
            .fetch_all(pool)
            .await?
    };

    Ok(rows)
}

pub async fn purge_assessments_before(
    pool: &SqlitePool,
    campaign_id: Option<&str>,
    cutoff_iso: &str,
) -> AppResult<u64> {
    let mut total = 0u64;
    if let Some(cid) = campaign_id {
        total += sqlx::query(
            "DELETE FROM browser_assessments WHERE campaign_id = ? AND recorded_at < ?",
        )
        .bind(cid)
        .bind(cutoff_iso)
        .execute(pool)
        .await?
        .rows_affected();
        total += sqlx::query(
            "DELETE FROM geolocation_assessments WHERE campaign_id = ? AND recorded_at < ?",
        )
        .bind(cid)
        .bind(cutoff_iso)
        .execute(pool)
        .await?
        .rows_affected();
        total +=
            sqlx::query("DELETE FROM camera_assessments WHERE campaign_id = ? AND recorded_at < ?")
                .bind(cid)
                .bind(cutoff_iso)
                .execute(pool)
                .await?
                .rows_affected();
        total +=
            sqlx::query("DELETE FROM assessment_events WHERE campaign_id = ? AND created_at < ?")
                .bind(cid)
                .bind(cutoff_iso)
                .execute(pool)
                .await?
                .rows_affected();
    } else {
        total += sqlx::query("DELETE FROM browser_assessments WHERE recorded_at < ?")
            .bind(cutoff_iso)
            .execute(pool)
            .await?
            .rows_affected();
        total += sqlx::query("DELETE FROM geolocation_assessments WHERE recorded_at < ?")
            .bind(cutoff_iso)
            .execute(pool)
            .await?
            .rows_affected();
        total += sqlx::query("DELETE FROM camera_assessments WHERE recorded_at < ?")
            .bind(cutoff_iso)
            .execute(pool)
            .await?
            .rows_affected();
        total += sqlx::query("DELETE FROM assessment_events WHERE created_at < ?")
            .bind(cutoff_iso)
            .execute(pool)
            .await?
            .rows_affected();
    }
    Ok(total)
}
