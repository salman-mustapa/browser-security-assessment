pub mod analytics;
pub mod assessments;
pub mod audit;
pub mod campaigns;
pub mod sessions;
pub mod users;

use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context, Result};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;

pub async fn init_pool(database_url: &str) -> Result<SqlitePool> {
    let connect_options = SqliteConnectOptions::from_str(database_url)
        .with_context(|| format!("Invalid SQLite DATABASE_URL: {database_url}"))?
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));

    let max_conns = if database_url.contains(":memory:") {
        1
    } else {
        8
    };

    let pool = SqlitePoolOptions::new()
        .max_connections(max_conns)
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(connect_options)
        .await
        .context("Failed to connect to SQLite database")?;

    // Pause foreign_keys on the dedicated migration connection so SQLite table-rebuild
    // migrations run atomically inside SQLx's transaction without triggering ON DELETE CASCADE.
    {
        let mut conn = pool
            .acquire()
            .await
            .context("Failed to acquire SQLite connection for migrations")?;
        sqlx::query("PRAGMA foreign_keys = OFF")
            .execute(&mut *conn)
            .await
            .context("Failed to disable foreign_keys prior to migration")?;
        let mig_res = sqlx::migrate!("./migrations").run(&mut *conn).await;
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&mut *conn)
            .await
            .context("Failed to re-enable foreign_keys after migration")?;
        mig_res.context("Failed to execute SQLx database migrations")?;
    }

    Ok(pool)
}

pub async fn checkpoint_and_close(pool: &SqlitePool) {
    if let Err(err) = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(pool)
        .await
    {
        tracing::warn!(error = %err, "Failed to checkpoint SQLite WAL on shutdown");
    }
    pool.close().await;
}
