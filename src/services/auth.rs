use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::config::AppConfig;
use crate::db;
use crate::domain::user::{AuthSession, AuthenticatedUser, UserRole};
use crate::error::{AppError, AppResult};
use crate::security::password::{hash_password, validate_password_strength, verify_password};
use crate::security::tokens::{generate_hex_token, sha256_hex};
use crate::services::audit::{record_audit, AuditInput};

pub struct LoginSuccess {
    pub raw_session_token: String,
    pub csrf_token: String,
    pub user_id: String,
    pub email: String,
    pub role: UserRole,
}

pub async fn bootstrap_initial_admin(pool: &SqlitePool, config: &AppConfig) -> AppResult<()> {
    let count = db::users::count_users(pool).await?;
    if count > 0 {
        return Ok(());
    }

    let password_hash =
        hash_password(&config.bootstrap_admin_password).map_err(AppError::Internal)?;
    let now = Utc::now().to_rfc3339();
    let user_id = Uuid::new_v4().to_string();

    db::users::create_user(
        pool,
        &user_id,
        &config.bootstrap_admin_email,
        &config.bootstrap_admin_name,
        &password_hash,
        UserRole::Admin,
        &now,
    )
    .await?;

    record_audit(
        pool,
        AuditInput {
            actor: None,
            actor_email_override: Some(&config.bootstrap_admin_email),
            action: "system.bootstrap_admin",
            target_type: Some("user"),
            target_id: Some(&user_id),
            outcome: "success",
            ip_address: None,
            user_agent: None,
            details: Some(json!({ "role": "admin" })),
        },
    )
    .await;

    tracing::info!(
        email = %config.bootstrap_admin_email,
        "Bootstrapped initial administrator account"
    );
    Ok(())
}

pub async fn login(
    pool: &SqlitePool,
    config: &AppConfig,
    email: &str,
    password: &str,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<LoginSuccess> {
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let normalized_email = email.trim().to_ascii_lowercase();

    let Some(user) = db::users::find_by_email(pool, &normalized_email).await? else {
        record_audit(
            pool,
            AuditInput {
                actor: None,
                actor_email_override: Some(&normalized_email),
                action: "auth.login",
                target_type: Some("user"),
                target_id: None,
                outcome: "failure",
                ip_address,
                user_agent,
                details: Some(json!({ "reason": "unknown_email" })),
            },
        )
        .await;
        return Err(AppError::Unauthorized);
    };

    if !user.active() {
        record_audit(
            pool,
            AuditInput {
                actor: None,
                actor_email_override: Some(&user.email),
                action: "auth.login",
                target_type: Some("user"),
                target_id: Some(&user.id),
                outcome: "denied",
                ip_address,
                user_agent,
                details: Some(json!({ "reason": "account_disabled" })),
            },
        )
        .await;
        return Err(AppError::Unauthorized);
    }

    if let Some(locked_until_str) = &user.locked_until {
        if let Ok(locked_until) = DateTime::parse_from_rfc3339(locked_until_str) {
            if locked_until.with_timezone(&Utc) > now_dt {
                record_audit(
                    pool,
                    AuditInput {
                        actor: None,
                        actor_email_override: Some(&user.email),
                        action: "auth.login",
                        target_type: Some("user"),
                        target_id: Some(&user.id),
                        outcome: "denied",
                        ip_address,
                        user_agent,
                        details: Some(json!({ "reason": "account_locked" })),
                    },
                )
                .await;
                return Err(AppError::TooManyRequests);
            }
        }
    }

    if !verify_password(password, &user.password_hash) {
        let new_count = user.failed_login_count + 1;
        let locked_until = if new_count >= config.max_failed_logins {
            Some((now_dt + Duration::minutes(config.lockout_minutes)).to_rfc3339())
        } else {
            None
        };

        db::users::record_login_failure(pool, &user.id, new_count, locked_until.as_deref(), &now)
            .await?;

        record_audit(
            pool,
            AuditInput {
                actor: None,
                actor_email_override: Some(&user.email),
                action: "auth.login",
                target_type: Some("user"),
                target_id: Some(&user.id),
                outcome: "failure",
                ip_address,
                user_agent,
                details: Some(json!({
                    "reason": "invalid_password",
                    "failed_count": new_count,
                    "locked": locked_until.is_some()
                })),
            },
        )
        .await;

        return Err(AppError::Unauthorized);
    }

    db::users::record_login_success(pool, &user.id, &now).await?;

    let raw_token = generate_hex_token();
    let token_hash = sha256_hex(&raw_token);
    let csrf_token = generate_hex_token();
    let expires_at = (now_dt + Duration::hours(config.session_ttl_hours)).to_rfc3339();
    let session_id = Uuid::new_v4().to_string();

    let session = AuthSession {
        id: session_id.clone(),
        user_id: user.id.clone(),
        token_hash,
        csrf_token: csrf_token.clone(),
        ip_address: ip_address.map(ToString::to_string),
        user_agent: user_agent.map(|ua| ua.chars().take(256).collect()),
        expires_at,
        revoked_at: None,
        created_at: now.clone(),
        last_seen_at: now,
    };

    db::users::create_auth_session(pool, &session).await?;

    record_audit(
        pool,
        AuditInput {
            actor: None,
            actor_email_override: Some(&user.email),
            action: "auth.login",
            target_type: Some("auth_session"),
            target_id: Some(&session_id),
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({ "role": user.role })),
        },
    )
    .await;

    Ok(LoginSuccess {
        raw_session_token: raw_token,
        csrf_token,
        user_id: user.id.clone(),
        email: user.email.clone(),
        role: user.parsed_role(),
    })
}

pub async fn authenticate_cookie(
    pool: &SqlitePool,
    raw_token: &str,
) -> AppResult<Option<AuthenticatedUser>> {
    if raw_token.len() < 32 {
        return Ok(None);
    }
    let now = Utc::now().to_rfc3339();
    let token_hash = sha256_hex(raw_token);
    let user = db::users::find_active_authenticated_user(pool, &token_hash, &now).await?;
    if let Some(ref u) = user {
        let _ = db::users::touch_auth_session(pool, &u.session_id, &now).await;
    }
    Ok(user)
}

pub async fn logout(
    pool: &SqlitePool,
    actor: &AuthenticatedUser,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<()> {
    let now = Utc::now().to_rfc3339();
    db::users::revoke_auth_session(pool, &actor.session_id, &now).await?;
    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "auth.logout",
            target_type: Some("auth_session"),
            target_id: Some(&actor.session_id),
            outcome: "success",
            ip_address,
            user_agent,
            details: None,
        },
    )
    .await;
    Ok(())
}

pub async fn create_staff_user(
    pool: &SqlitePool,
    actor: &AuthenticatedUser,
    email: &str,
    display_name: &str,
    password: &str,
    role: UserRole,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<String> {
    if !actor.role.is_admin() {
        return Err(AppError::Forbidden);
    }

    let email = email.trim().to_ascii_lowercase();
    if !email.contains('@') || email.len() < 5 || email.len() > 160 {
        return Err(AppError::Validation(
            "Please provide a valid email address.".into(),
        ));
    }
    if display_name.trim().len() < 2 || display_name.trim().len() > 100 {
        return Err(AppError::Validation(
            "Display name must be between 2 and 100 characters.".into(),
        ));
    }
    validate_password_strength(password).map_err(AppError::Validation)?;

    if db::users::find_by_email(pool, &email).await?.is_some() {
        return Err(AppError::Conflict(
            "A user with this email already exists.".into(),
        ));
    }

    let hash = hash_password(password).map_err(AppError::Internal)?;
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();

    db::users::create_user(pool, &id, &email, display_name, &hash, role, &now).await?;

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "admin.user.created",
            target_type: Some("user"),
            target_id: Some(&id),
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({ "email": email, "role": role.as_str() })),
        },
    )
    .await;

    Ok(id)
}

pub async fn update_staff_user(
    pool: &SqlitePool,
    actor: &AuthenticatedUser,
    target_user_id: &str,
    is_active: bool,
    role: UserRole,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<()> {
    if !actor.role.is_admin() {
        return Err(AppError::Forbidden);
    }
    if actor.user_id == target_user_id && (!is_active || role != UserRole::Admin) {
        return Err(AppError::BadRequest(
            "You cannot disable or demote your own active administrator account.".into(),
        ));
    }

    let now = Utc::now().to_rfc3339();
    let affected =
        db::users::update_user_status(pool, target_user_id, is_active, role, &now).await?;
    if affected == 0 {
        return Err(AppError::NotFound("User not found.".into()));
    }

    if !is_active {
        db::users::revoke_user_sessions(pool, target_user_id, &now).await?;
    }

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "admin.user.updated",
            target_type: Some("user"),
            target_id: Some(target_user_id),
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({ "is_active": is_active, "role": role.as_str() })),
        },
    )
    .await;

    Ok(())
}

pub async fn update_own_profile(
    pool: &SqlitePool,
    actor: &AuthenticatedUser,
    new_email: &str,
    new_display_name: &str,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<()> {
    let email = new_email.trim().to_ascii_lowercase();
    let display_name = new_display_name.trim();

    if email.len() < 3 || email.len() > 160 || email.contains(char::is_whitespace) {
        return Err(AppError::Validation(
            "Login email/username must be 3 to 160 characters without spaces.".into(),
        ));
    }
    if display_name.len() < 2 || display_name.len() > 100 {
        return Err(AppError::Validation(
            "Display name must be between 2 and 100 characters.".into(),
        ));
    }

    if let Some(existing) = db::users::find_by_email(pool, &email).await? {
        if existing.id != actor.user_id {
            return Err(AppError::Conflict(
                "Another account already uses this login email/username.".into(),
            ));
        }
    }

    let now = Utc::now().to_rfc3339();
    db::users::update_user_profile(pool, &actor.user_id, &email, display_name, &now).await?;

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: Some(&email),
            action: "profile.updated",
            target_type: Some("user"),
            target_id: Some(&actor.user_id),
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({ "email": email, "display_name": display_name })),
        },
    )
    .await;

    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn change_own_password(
    pool: &SqlitePool,
    actor: &AuthenticatedUser,
    current_password: &str,
    new_password: &str,
    confirm_password: &str,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<u64> {
    if new_password != confirm_password {
        return Err(AppError::Validation(
            "New password and confirmation do not match.".into(),
        ));
    }
    validate_password_strength(new_password).map_err(AppError::Validation)?;

    let user = db::users::find_by_id(pool, &actor.user_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Account not found.".into()))?;

    if !verify_password(current_password, &user.password_hash) {
        record_audit(
            pool,
            AuditInput {
                actor: Some(actor),
                actor_email_override: None,
                action: "profile.password_changed",
                target_type: Some("user"),
                target_id: Some(&actor.user_id),
                outcome: "failure",
                ip_address,
                user_agent,
                details: Some(json!({ "reason": "invalid_current_password" })),
            },
        )
        .await;
        return Err(AppError::Validation(
            "Current password is incorrect.".into(),
        ));
    }

    let new_hash = hash_password(new_password).map_err(AppError::Internal)?;
    let now = Utc::now().to_rfc3339();
    db::users::update_user_password(pool, &actor.user_id, &new_hash, &now).await?;
    let revoked_others =
        db::users::revoke_other_sessions(pool, &actor.user_id, &actor.session_id, &now).await?;

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "profile.password_changed",
            target_type: Some("user"),
            target_id: Some(&actor.user_id),
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({ "revoked_other_sessions": revoked_others })),
        },
    )
    .await;

    Ok(revoked_others)
}
