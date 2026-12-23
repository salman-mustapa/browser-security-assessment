use sqlx::SqlitePool;

use crate::domain::campaign::{Campaign, CampaignWithStats, Participant, ParticipantWithStats};
use crate::error::AppResult;

#[derive(Debug, Clone)]
pub struct CampaignDeletionStats {
    pub session_ids: Vec<String>,
    pub deleted_sessions: u64,
    pub deleted_browser_rows: u64,
    pub deleted_geo_rows: u64,
    pub deleted_camera_rows: u64,
    pub deleted_event_rows: u64,
}

pub async fn list_campaigns_with_stats(pool: &SqlitePool) -> AppResult<Vec<CampaignWithStats>> {
    list_campaigns_filtered(pool, None, None).await
}

pub async fn list_campaigns_filtered(
    pool: &SqlitePool,
    search_query: Option<&str>,
    status_filter: Option<&str>,
) -> AppResult<Vec<CampaignWithStats>> {
    let search_pattern = search_query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", s.to_ascii_lowercase()));
    let status = status_filter
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all");

    let rows = sqlx::query_as::<_, CampaignWithStats>(
        "SELECT \
            c.id, c.name, c.slug, c.description, c.status, \
            c.collect_geolocation, c.collect_camera_permission, \
            c.default_session_ttl_hours, c.default_max_visits, c.retention_days, c.created_at, \
            COUNT(s.id) AS total_sessions, \
            COALESCE(SUM(CASE WHEN s.status IN ('pending', 'in_progress') THEN 1 ELSE 0 END), 0) AS active_sessions, \
            COALESCE(SUM(CASE WHEN s.status = 'completed' THEN 1 ELSE 0 END), 0) AS completed_sessions, \
            COALESCE(SUM(CASE WHEN s.status = 'revoked' THEN 1 ELSE 0 END), 0) AS revoked_sessions, \
            COUNT(DISTINCT s.participant_id) AS distinct_participants \
         FROM campaigns c \
         LEFT JOIN assessment_sessions s ON s.campaign_id = c.id \
         WHERE (?1 IS NULL OR lower(c.name) LIKE ?1 OR lower(c.slug) LIKE ?1 OR lower(COALESCE(c.description, '')) LIKE ?1) \
           AND (?2 IS NULL OR c.status = ?2) \
         GROUP BY c.id \
         ORDER BY c.created_at DESC",
    )
    .bind(&search_pattern)
    .bind(status)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn find_campaign_by_id(pool: &SqlitePool, id: &str) -> AppResult<Option<Campaign>> {
    let row = sqlx::query_as::<_, Campaign>(
        "SELECT id, name, slug, description, status, authorization_notice, \
         collect_geolocation, collect_camera_permission, default_session_ttl_hours, \
         default_max_visits, retention_days, whatsapp_number, whatsapp_message, \
         archived_at, starts_at, ends_at, created_by, created_at, updated_at \
         FROM campaigns WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn create_campaign(pool: &SqlitePool, campaign: &Campaign) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO campaigns (id, name, slug, description, status, authorization_notice, \
         collect_geolocation, collect_camera_permission, default_session_ttl_hours, \
         default_max_visits, retention_days, whatsapp_number, whatsapp_message, \
         archived_at, starts_at, ends_at, created_by, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&campaign.id)
    .bind(&campaign.name)
    .bind(&campaign.slug)
    .bind(&campaign.description)
    .bind(&campaign.status)
    .bind(&campaign.authorization_notice)
    .bind(campaign.collect_geolocation)
    .bind(campaign.collect_camera_permission)
    .bind(campaign.default_session_ttl_hours)
    .bind(campaign.default_max_visits)
    .bind(campaign.retention_days)
    .bind(&campaign.whatsapp_number)
    .bind(&campaign.whatsapp_message)
    .bind(&campaign.archived_at)
    .bind(&campaign.starts_at)
    .bind(&campaign.ends_at)
    .bind(&campaign.created_by)
    .bind(&campaign.created_at)
    .bind(&campaign.updated_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_campaign(pool: &SqlitePool, campaign: &Campaign) -> AppResult<u64> {
    let res = sqlx::query(
        "UPDATE campaigns SET \
            name = ?, description = ?, status = ?, authorization_notice = ?, \
            collect_geolocation = ?, collect_camera_permission = ?, \
            default_session_ttl_hours = ?, default_max_visits = ?, retention_days = ?, \
            whatsapp_number = ?, whatsapp_message = ?, archived_at = ?, updated_at = ? \
         WHERE id = ?",
    )
    .bind(&campaign.name)
    .bind(&campaign.description)
    .bind(&campaign.status)
    .bind(&campaign.authorization_notice)
    .bind(campaign.collect_geolocation)
    .bind(campaign.collect_camera_permission)
    .bind(campaign.default_session_ttl_hours)
    .bind(campaign.default_max_visits)
    .bind(campaign.retention_days)
    .bind(&campaign.whatsapp_number)
    .bind(&campaign.whatsapp_message)
    .bind(&campaign.archived_at)
    .bind(&campaign.updated_at)
    .bind(&campaign.id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

pub async fn update_campaign_status(
    pool: &SqlitePool,
    campaign_id: &str,
    status: &str,
    now: &str,
) -> AppResult<u64> {
    let archived_at = if status == "archived" { Some(now) } else { None };
    let res = sqlx::query(
        "UPDATE campaigns SET status = ?, archived_at = COALESCE(?, archived_at), updated_at = ? WHERE id = ?",
    )
    .bind(status)
    .bind(archived_at)
    .bind(now)
    .bind(campaign_id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

/// Permanently deletes a campaign and all associated child records atomically inside a transaction,
/// ensuring zero orphaned rows across sessions, visits, assessments, and timeline events.
pub async fn delete_campaign_transactional(
    pool: &SqlitePool,
    campaign_id: &str,
) -> AppResult<Option<CampaignDeletionStats>> {
    let mut tx = pool.begin().await?;

    let exists: Option<(String,)> = sqlx::query_as("SELECT id FROM campaigns WHERE id = ?")
        .bind(campaign_id)
        .fetch_optional(&mut *tx)
        .await?;
    if exists.is_none() {
        tx.rollback().await?;
        return Ok(None);
    }

    let session_rows: Vec<(String,)> =
        sqlx::query_as("SELECT id FROM assessment_sessions WHERE campaign_id = ?")
            .bind(campaign_id)
            .fetch_all(&mut *tx)
            .await?;
    let session_ids: Vec<String> = session_rows.into_iter().map(|(id,)| id).collect();

    let deleted_event_rows =
        sqlx::query("DELETE FROM assessment_events WHERE campaign_id = ?")
            .bind(campaign_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();

    let deleted_camera_rows =
        sqlx::query("DELETE FROM camera_assessments WHERE campaign_id = ?")
            .bind(campaign_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();

    let deleted_geo_rows =
        sqlx::query("DELETE FROM geolocation_assessments WHERE campaign_id = ?")
            .bind(campaign_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();

    let deleted_browser_rows =
        sqlx::query("DELETE FROM browser_assessments WHERE campaign_id = ?")
            .bind(campaign_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();

    sqlx::query(
        "DELETE FROM assessment_session_visits \
         WHERE session_id IN (SELECT id FROM assessment_sessions WHERE campaign_id = ?)",
    )
    .bind(campaign_id)
    .execute(&mut *tx)
    .await?;

    let deleted_sessions =
        sqlx::query("DELETE FROM assessment_sessions WHERE campaign_id = ?")
            .bind(campaign_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();

    sqlx::query("DELETE FROM campaigns WHERE id = ?")
        .bind(campaign_id)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;

    Ok(Some(CampaignDeletionStats {
        session_ids,
        deleted_sessions,
        deleted_browser_rows,
        deleted_geo_rows,
        deleted_camera_rows,
        deleted_event_rows,
    }))
}

pub async fn list_participants(pool: &SqlitePool) -> AppResult<Vec<Participant>> {
    let rows = sqlx::query_as::<_, Participant>(
        "SELECT id, identifier, display_name, department, notes, created_by, created_at, updated_at \
         FROM participants ORDER BY display_name ASC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn list_participants_with_stats(pool: &SqlitePool) -> AppResult<Vec<ParticipantWithStats>> {
    let rows = sqlx::query_as::<_, ParticipantWithStats>(
        "SELECT \
            p.id, p.identifier, p.display_name, p.department, p.notes, p.created_at, \
            COUNT(s.id) AS session_count, \
            COALESCE(SUM(CASE WHEN s.status = 'completed' THEN 1 ELSE 0 END), 0) AS completed_count \
         FROM participants p \
         LEFT JOIN assessment_sessions s ON s.participant_id = p.id \
         GROUP BY p.id \
         ORDER BY p.created_at DESC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn find_participant_by_id(pool: &SqlitePool, id: &str) -> AppResult<Option<Participant>> {
    let row = sqlx::query_as::<_, Participant>(
        "SELECT id, identifier, display_name, department, notes, created_by, created_at, updated_at \
         FROM participants WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn create_participant(pool: &SqlitePool, p: &Participant) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO participants (id, identifier, display_name, department, notes, created_by, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&p.id)
    .bind(&p.identifier)
    .bind(&p.display_name)
    .bind(&p.department)
    .bind(&p.notes)
    .bind(&p.created_by)
    .bind(&p.created_at)
    .bind(&p.updated_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_participant(pool: &SqlitePool, id: &str) -> AppResult<u64> {
    let res = sqlx::query("DELETE FROM participants WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}
