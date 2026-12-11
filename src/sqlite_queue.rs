//! Durable SQLite-backed job queue with atomic worker leases and bounded retries.
use crate::{Job, JobStatus};
use rusqlite::{
    params, Connection, Error as SqlError, OptionalExtension, Row, TransactionBehavior,
};
use std::convert::TryFrom;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

const MAX_JOB_ID_BYTES: usize = 256;
const MAX_PAYLOAD_BYTES: usize = 1_048_576;

#[derive(Debug)]
pub enum QueueError {
    Storage(SqlError),
    InvalidJobContract,
    DuplicateJobId,
    JobNotFound,
    LeaseOwnerMismatch,
    InvalidTimestamp,
    LockPoisoned,
}

impl std::fmt::Display for QueueError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "queue storage error: {error}"),
            Self::InvalidJobContract => write!(formatter, "invalid job contract"),
            Self::DuplicateJobId => write!(formatter, "duplicate job id"),
            Self::JobNotFound => write!(formatter, "job not found"),
            Self::LeaseOwnerMismatch => write!(formatter, "lease owner mismatch"),
            Self::InvalidTimestamp => write!(formatter, "timestamp is outside the supported range"),
            Self::LockPoisoned => write!(formatter, "queue connection lock was poisoned"),
        }
    }
}

impl std::error::Error for QueueError {}

impl From<SqlError> for QueueError {
    fn from(error: SqlError) -> Self {
        Self::Storage(error)
    }
}

/// A single-process durable queue. SQLite transactions serialize claims safely;
/// this is not a multi-host distributed queue or a substitute for backup/restore.
pub struct SqliteJobQueue {
    connection: Mutex<Connection>,
}

impl SqliteJobQueue {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, QueueError> {
        let connection = Connection::open(path)?;
        Self::from_connection(connection)
    }

    pub fn open_in_memory() -> Result<Self, QueueError> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(connection: Connection) -> Result<Self, QueueError> {
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             CREATE TABLE IF NOT EXISTS jobs (
                 id TEXT PRIMARY KEY NOT NULL,
                 payload TEXT NOT NULL,
                 status TEXT NOT NULL CHECK (status IN ('queued','leased','completed','dead_letter')),
                 attempts INTEGER NOT NULL CHECK (attempts >= 0),
                 max_attempts INTEGER NOT NULL CHECK (max_attempts > 0),
                 lease_owner TEXT,
                 lease_expires_at_ms INTEGER,
                 CHECK (
                     (status = 'leased' AND lease_owner IS NOT NULL AND lease_expires_at_ms IS NOT NULL)
                     OR
                     (status != 'leased' AND lease_owner IS NULL AND lease_expires_at_ms IS NULL)
                 )
             );
             CREATE INDEX IF NOT EXISTS jobs_claim_idx
                 ON jobs(status, lease_expires_at_ms, id);",
        )?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    pub fn enqueue(&self, id: &str, payload: &str, max_attempts: u32) -> Result<(), QueueError> {
        if id.trim().is_empty()
            || id.len() > MAX_JOB_ID_BYTES
            || payload.len() > MAX_PAYLOAD_BYTES
            || max_attempts == 0
        {
            return Err(QueueError::InvalidJobContract);
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| QueueError::LockPoisoned)?;
        match connection.execute(
            "INSERT INTO jobs (id, payload, status, attempts, max_attempts, lease_owner, lease_expires_at_ms)
             VALUES (?1, ?2, 'queued', 0, ?3, NULL, NULL)",
            params![id, payload, i64::from(max_attempts)],
        ) {
            Ok(_) => Ok(()),
            Err(SqlError::SqliteFailure(error, _))
                if error.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Err(QueueError::DuplicateJobId)
            }
            Err(error) => Err(QueueError::Storage(error)),
        }
    }

    pub fn claim_next(
        &self,
        worker: &str,
        now_ms: u64,
        lease_ms: u64,
    ) -> Result<Option<Job>, QueueError> {
        if worker.trim().is_empty() || lease_ms == 0 {
            return Ok(None);
        }
        let now = i64::try_from(now_ms).map_err(|_| QueueError::InvalidTimestamp)?;
        let expires = now_ms
            .checked_add(lease_ms)
            .and_then(|value| i64::try_from(value).ok())
            .ok_or(QueueError::InvalidTimestamp)?;

        let mut connection = self
            .connection
            .lock()
            .map_err(|_| QueueError::LockPoisoned)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let candidate: Option<String> = transaction
            .query_row(
                "SELECT id FROM jobs
                 WHERE status = 'queued'
                    OR (status = 'leased' AND lease_expires_at_ms <= ?1)
                 ORDER BY rowid
                 LIMIT 1",
                params![now],
                |row| row.get(0),
            )
            .optional()?;

        let Some(id) = candidate else {
            transaction.commit()?;
            return Ok(None);
        };

        let changed = transaction.execute(
            "UPDATE jobs
             SET status = 'leased', attempts = attempts + 1, lease_owner = ?2, lease_expires_at_ms = ?3
             WHERE id = ?1
               AND (status = 'queued' OR (status = 'leased' AND lease_expires_at_ms <= ?4))",
            params![id, worker, expires, now],
        )?;
        if changed != 1 {
            transaction.commit()?;
            return Ok(None);
        }

        let job = transaction.query_row(
            "SELECT id, payload, status, attempts, max_attempts, lease_owner, lease_expires_at_ms
             FROM jobs WHERE id = ?1",
            params![id],
            row_to_job,
        )?;
        transaction.commit()?;
        Ok(Some(job))
    }

    pub fn ack(&self, id: &str, worker: &str) -> Result<(), QueueError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| QueueError::LockPoisoned)?;
        let changed = connection.execute(
            "UPDATE jobs
             SET status = 'completed', lease_owner = NULL, lease_expires_at_ms = NULL
             WHERE id = ?1 AND status = 'leased' AND lease_owner = ?2",
            params![id, worker],
        )?;
        self.check_lease_update(&connection, id, changed)
    }

    pub fn fail(&self, id: &str, worker: &str) -> Result<(), QueueError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| QueueError::LockPoisoned)?;
        let changed = connection.execute(
            "UPDATE jobs
             SET status = CASE WHEN attempts >= max_attempts THEN 'dead_letter' ELSE 'queued' END,
                 lease_owner = NULL, lease_expires_at_ms = NULL
             WHERE id = ?1 AND status = 'leased' AND lease_owner = ?2",
            params![id, worker],
        )?;
        self.check_lease_update(&connection, id, changed)
    }

    fn check_lease_update(
        &self,
        connection: &Connection,
        id: &str,
        changed: usize,
    ) -> Result<(), QueueError> {
        if changed == 1 {
            return Ok(());
        }
        let exists: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE id = ?1)",
            params![id],
            |row| row.get(0),
        )?;
        if exists {
            Err(QueueError::LeaseOwnerMismatch)
        } else {
            Err(QueueError::JobNotFound)
        }
    }

    pub fn get(&self, id: &str) -> Result<Option<Job>, QueueError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| QueueError::LockPoisoned)?;
        Ok(connection
            .query_row(
                "SELECT id, payload, status, attempts, max_attempts, lease_owner, lease_expires_at_ms
                 FROM jobs WHERE id = ?1",
                params![id],
                row_to_job,
            )
            .optional()?)
    }
}

fn row_to_job(row: &Row<'_>) -> Result<Job, SqlError> {
    let status: String = row.get(2)?;
    let status = match status.as_str() {
        "queued" => JobStatus::Queued,
        "leased" => JobStatus::Leased,
        "completed" => JobStatus::Completed,
        "dead_letter" => JobStatus::DeadLetter,
        _ => return Err(SqlError::InvalidQuery),
    };
    let expires: Option<i64> = row.get(6)?;
    Ok(Job {
        id: row.get(0)?,
        payload: row.get(1)?,
        status,
        attempts: row.get(3)?,
        max_attempts: row.get(4)?,
        lease_owner: row.get(5)?,
        lease_expires_at_ms: expires.map(|value| u64::try_from(value).unwrap_or(0)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_FILE: AtomicU64 = AtomicU64::new(1);

    fn temp_path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "dreamco-rust-runtime-{}-{}.sqlite",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn jobs_persist_across_reopen_and_complete() {
        let path = temp_path();
        {
            let queue = SqliteJobQueue::open(&path).unwrap();
            queue
                .enqueue("job-1", "{\"task\":\"compile\"}", 3)
                .unwrap();
        }
        {
            let queue = SqliteJobQueue::open(&path).unwrap();
            let queued = queue.get("job-1").unwrap().unwrap();
            assert_eq!(queued.status, JobStatus::Queued);
            let leased = queue.claim_next("worker-a", 100, 50).unwrap().unwrap();
            assert_eq!(leased.lease_owner.as_deref(), Some("worker-a"));
            queue.ack("job-1", "worker-a").unwrap();
            assert_eq!(
                queue.get("job-1").unwrap().unwrap().status,
                JobStatus::Completed
            );
        }
        let _ = fs::remove_file(path);
    }

    #[test]
    fn expired_leases_reclaim_and_retry_to_dead_letter() {
        let queue = SqliteJobQueue::open_in_memory().unwrap();
        queue.enqueue("job-2", "payload", 2).unwrap();
        queue.claim_next("worker-a", 0, 10).unwrap().unwrap();
        let reclaimed = queue.claim_next("worker-b", 11, 10).unwrap().unwrap();
        assert_eq!(reclaimed.attempts, 2);
        queue.fail("job-2", "worker-b").unwrap();
        assert_eq!(
            queue.get("job-2").unwrap().unwrap().status,
            JobStatus::DeadLetter
        );
    }

    #[test]
    fn duplicate_ids_and_wrong_owners_are_rejected() {
        let queue = SqliteJobQueue::open_in_memory().unwrap();
        queue.enqueue("job-3", "payload", 1).unwrap();
        assert!(matches!(
            queue.enqueue("job-3", "payload", 1),
            Err(QueueError::DuplicateJobId)
        ));
        queue.claim_next("worker-a", 0, 10).unwrap().unwrap();
        assert!(matches!(
            queue.ack("job-3", "worker-b"),
            Err(QueueError::LeaseOwnerMismatch)
        ));
    }

    #[test]
    fn payload_and_timestamp_bounds_are_enforced() {
        let queue = SqliteJobQueue::open_in_memory().unwrap();
        assert!(matches!(
            queue.enqueue(" ", "payload", 1),
            Err(QueueError::InvalidJobContract)
        ));
        assert!(matches!(
            queue.enqueue("job-4", &"x".repeat(MAX_PAYLOAD_BYTES + 1), 1),
            Err(QueueError::InvalidJobContract)
        ));
        assert!(matches!(
            queue.claim_next("worker", u64::MAX, 1),
            Err(QueueError::InvalidTimestamp)
        ));
    }
}
