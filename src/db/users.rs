use sqlx::{FromRow, SqlitePool};

use crate::domain::user::{AuthSession, AuthenticatedUser, User, UserRole};
use crate::error::AppResult;

pub async fn count_users(pool: &SqlitePool) -> AppResult<i64> {
    let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await?;
    Ok(count)
}

pub async fn list_users(pool: &SqlitePool) -> AppResult<Vec<User>> {
    let users = sqlx::query_as::<_, User>(
        "SELECT id, email, display_name, password_hash, role, is_active, \
         failed_login_count, locked_until, last_login_at, created_at, updated_at \
         FROM users ORDER BY created_at ASC",
    )
    .fetch_all(pool)
    .await?;
    Ok(users)
}

pub async fn find_by_email(pool: &SqlitePool, email: &str) -> AppResult<Option<User>> {
    let user = sqlx::query_as::<_, User>(
        "SELECT id, email, display_name, password_hash, role, is_active, \
         failed_login_count, locked_until, last_login_at, created_at, updated_at \
         FROM users WHERE lower(email) = lower(?)",
    )
    .bind(email.trim())
    .fetch_optional(pool)
    .await?;
    Ok(user)
}

pub async fn find_by_id(pool: &SqlitePool, id: &str) -> AppResult<Option<User>> {
    let user = sqlx::query_as::<_, User>(
        "SELECT id, email, display_name, password_hash, role, is_active, \
         failed_login_count, locked_until, last_login_at, created_at, updated_at \
         FROM users WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(user)
}

pub async fn create_user(
    pool: &SqlitePool,
    id: &str,
    email: &str,
    display_name: &str,
    password_hash: &str,
    role: UserRole,
    now: &str,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO users (id, email, display_name, password_hash, role, is_active, \
         failed_login_count, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, 1, 0, ?, ?)",
    )
    .bind(id)
    .bind(email.trim().to_ascii_lowercase())
    .bind(display_name.trim())
    .bind(password_hash)
    .bind(role.as_str())
    .bind(now)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn record_login_success(pool: &SqlitePool, user_id: &str, now: &str) -> AppResult<()> {
    sqlx::query(
        "UPDATE users SET failed_login_count = 0, locked_until = NULL, \
         last_login_at = ?, updated_at = ? WHERE id = ?",
    )
    .bind(now)
    .bind(now)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn record_login_failure(
    pool: &SqlitePool,
    user_id: &str,
    new_count: i64,
    locked_until: Option<&str>,
    now: &str,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE users SET failed_login_count = ?, locked_until = ?, updated_at = ? WHERE id = ?",
    )
    .bind(new_count)
    .bind(locked_until)
    .bind(now)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_user_status(
    pool: &SqlitePool,
    user_id: &str,
    is_active: bool,
    role: UserRole,
    now: &str,
) -> AppResult<u64> {
    let res = sqlx::query("UPDATE users SET is_active = ?, role = ?, updated_at = ? WHERE id = ?")
        .bind(if is_active { 1 } else { 0 })
        .bind(role.as_str())
        .bind(now)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}

pub async fn update_user_profile(
    pool: &SqlitePool,
    user_id: &str,
    email: &str,
    display_name: &str,
    now: &str,
) -> AppResult<u64> {
    let res =
        sqlx::query("UPDATE users SET email = ?, display_name = ?, updated_at = ? WHERE id = ?")
            .bind(email.trim().to_ascii_lowercase())
            .bind(display_name.trim())
            .bind(now)
            .bind(user_id)
            .execute(pool)
            .await?;
    Ok(res.rows_affected())
}

pub async fn update_user_password(
    pool: &SqlitePool,
    user_id: &str,
    password_hash: &str,
    now: &str,
) -> AppResult<u64> {
    let res = sqlx::query("UPDATE users SET password_hash = ?, updated_at = ? WHERE id = ?")
        .bind(password_hash)
        .bind(now)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}

pub async fn revoke_other_sessions(
    pool: &SqlitePool,
    user_id: &str,
    keep_session_id: &str,
    now: &str,
) -> AppResult<u64> {
    let res = sqlx::query(
        "UPDATE auth_sessions SET revoked_at = ? \
         WHERE user_id = ? AND id != ? AND revoked_at IS NULL",
    )
    .bind(now)
    .bind(user_id)
    .bind(keep_session_id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

pub async fn create_auth_session(pool: &SqlitePool, session: &AuthSession) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO auth_sessions (id, user_id, token_hash, csrf_token, ip_address, \
         user_agent, expires_at, revoked_at, created_at, last_seen_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, NULL, ?, ?)",
    )
    .bind(&session.id)
    .bind(&session.user_id)
    .bind(&session.token_hash)
    .bind(&session.csrf_token)
    .bind(&session.ip_address)
    .bind(&session.user_agent)
    .bind(&session.expires_at)
    .bind(&session.created_at)
    .bind(&session.last_seen_at)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(FromRow)]
struct AuthSessionUserRow {
    session_id: String,
    user_id: String,
    email: String,
    display_name: String,
    role: String,
    csrf_token: String,
}

pub async fn find_active_authenticated_user(
    pool: &SqlitePool,
    token_hash: &str,
    now: &str,
) -> AppResult<Option<AuthenticatedUser>> {
    let row = sqlx::query_as::<_, AuthSessionUserRow>(
        "SELECT s.id AS session_id, u.id AS user_id, u.email, u.display_name, \
         u.role, s.csrf_token \
         FROM auth_sessions s \
         INNER JOIN users u ON u.id = s.user_id \
         WHERE s.token_hash = ? \
           AND s.revoked_at IS NULL \
           AND s.expires_at > ? \
           AND u.is_active = 1",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|r| AuthenticatedUser {
        session_id: r.session_id,
        user_id: r.user_id,
        email: r.email,
        display_name: r.display_name,
        role: UserRole::parse(&r.role).unwrap_or(UserRole::Viewer),
        csrf_token: r.csrf_token,
    }))
}

pub async fn touch_auth_session(pool: &SqlitePool, session_id: &str, now: &str) -> AppResult<()> {
    sqlx::query("UPDATE auth_sessions SET last_seen_at = ? WHERE id = ?")
        .bind(now)
        .bind(session_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn revoke_auth_session(pool: &SqlitePool, session_id: &str, now: &str) -> AppResult<()> {
    sqlx::query("UPDATE auth_sessions SET revoked_at = ? WHERE id = ?")
        .bind(now)
        .bind(session_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn revoke_user_sessions(pool: &SqlitePool, user_id: &str, now: &str) -> AppResult<()> {
    sqlx::query("UPDATE auth_sessions SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL")
        .bind(now)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn purge_expired_auth_sessions(pool: &SqlitePool, now: &str) -> AppResult<u64> {
    let res =
        sqlx::query("DELETE FROM auth_sessions WHERE expires_at <= ? OR revoked_at IS NOT NULL")
            .bind(now)
            .execute(pool)
            .await?;
    Ok(res.rows_affected())
}
