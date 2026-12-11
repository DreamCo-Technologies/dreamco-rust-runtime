//! Deterministic job runtime with in-memory and durable SQLite queues, leases, retries, and HMAC Buddy envelopes.

pub mod sqlite_queue;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::BTreeMap;

pub use sqlite_queue::{QueueError, SqliteJobQueue};

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuddyEnvelope {
    pub schema: String,
    pub task_id: String,
    pub target_repository: String,
    pub objective: String,
    pub issued_at: String,
    pub inputs: serde_json::Value,
    pub signature: String,
}

#[derive(Serialize)]
struct Canonical<'a> {
    inputs: &'a serde_json::Value,
    issued_at: &'a str,
    objective: &'a str,
    schema: &'a str,
    target_repository: &'a str,
    task_id: &'a str,
}

pub fn sign_envelope(envelope: &BuddyEnvelope, key: &[u8]) -> Result<String, &'static str> {
    if key.is_empty() {
        return Err("HMAC key required");
    }
    let payload = serde_json::to_vec(&Canonical {
        inputs: &envelope.inputs,
        issued_at: &envelope.issued_at,
        objective: &envelope.objective,
        schema: &envelope.schema,
        target_repository: &envelope.target_repository,
        task_id: &envelope.task_id,
    })
    .map_err(|_| "canonical serialization failed")?;
    let mut mac = HmacSha256::new_from_slice(key).map_err(|_| "invalid HMAC key")?;
    mac.update(&payload);
    Ok(hex(&mac.finalize().into_bytes()))
}

pub fn verify_envelope(envelope: &BuddyEnvelope, key: &[u8], repository: &str) -> bool {
    if key.is_empty()
        || envelope.schema != "dreamco.buddy_envelope.v1"
        || envelope.target_repository != repository
        || envelope.task_id.trim().is_empty()
        || envelope.objective.trim().is_empty()
        || envelope.objective.len() > 8000
    {
        return false;
    }
    sign_envelope(envelope, key)
        .map(|expected| constant_time_hex_eq(&expected, &envelope.signature))
        .unwrap_or(false)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn constant_time_hex_eq(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0u8;
    for (a, b) in left.bytes().zip(right.bytes()) {
        difference |= a ^ b;
    }
    difference == 0
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobStatus {
    Queued,
    Leased,
    Completed,
    DeadLetter,
}

#[derive(Clone, Debug)]
pub struct Job {
    pub id: String,
    pub payload: String,
    pub status: JobStatus,
    pub attempts: u32,
    pub max_attempts: u32,
    pub lease_owner: Option<String>,
    pub lease_expires_at_ms: Option<u64>,
}

#[derive(Default)]
pub struct JobQueue {
    jobs: BTreeMap<String, Job>,
}

impl JobQueue {
    pub fn enqueue(
        &mut self,
        id: String,
        payload: String,
        max_attempts: u32,
    ) -> Result<(), &'static str> {
        if id.trim().is_empty() || max_attempts == 0 {
            return Err("invalid job contract");
        }
        if self.jobs.contains_key(&id) {
            return Err("duplicate job id");
        }
        self.jobs.insert(
            id.clone(),
            Job {
                id,
                payload,
                status: JobStatus::Queued,
                attempts: 0,
                max_attempts,
                lease_owner: None,
                lease_expires_at_ms: None,
            },
        );
        Ok(())
    }

    pub fn claim_next(&mut self, worker: &str, now_ms: u64, lease_ms: u64) -> Option<Job> {
        if worker.trim().is_empty() || lease_ms == 0 {
            return None;
        }
        let id = self
            .jobs
            .iter()
            .find(|(_, job)| {
                job.status == JobStatus::Queued
                    || (job.status == JobStatus::Leased
                        && job.lease_expires_at_ms.unwrap_or(u64::MAX) <= now_ms)
            })
            .map(|(id, _)| id.clone())?;
        let job = self.jobs.get_mut(&id)?;
        job.status = JobStatus::Leased;
        job.attempts += 1;
        job.lease_owner = Some(worker.to_string());
        job.lease_expires_at_ms = Some(now_ms.saturating_add(lease_ms));
        Some(job.clone())
    }

    pub fn ack(&mut self, id: &str, worker: &str) -> Result<(), &'static str> {
        let job = self.jobs.get_mut(id).ok_or("job not found")?;
        if job.status != JobStatus::Leased || job.lease_owner.as_deref() != Some(worker) {
            return Err("lease owner mismatch");
        }
        job.status = JobStatus::Completed;
        job.lease_owner = None;
        job.lease_expires_at_ms = None;
        Ok(())
    }

    pub fn fail(&mut self, id: &str, worker: &str) -> Result<(), &'static str> {
        let job = self.jobs.get_mut(id).ok_or("job not found")?;
        if job.status != JobStatus::Leased || job.lease_owner.as_deref() != Some(worker) {
            return Err("lease owner mismatch");
        }
        job.status = if job.attempts >= job.max_attempts {
            JobStatus::DeadLetter
        } else {
            JobStatus::Queued
        };
        job.lease_owner = None;
        job.lease_expires_at_ms = None;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Job> {
        self.jobs.get(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope() -> BuddyEnvelope {
        BuddyEnvelope {
            schema: "dreamco.buddy_envelope.v1".into(),
            task_id: "t1".into(),
            target_repository: "DreamCo-Technologies/Dreamcobots".into(),
            objective: "cross-language-vector".into(),
            issued_at: "2026-12-03T00:00:00Z".into(),
            inputs: serde_json::json!({}),
            signature: String::new(),
        }
    }

    #[test]
    fn envelope_signature_matches_cross_language_vector() {
        let mut value = envelope();
        value.signature = sign_envelope(&value, b"test-key").unwrap();
        assert_eq!(
            value.signature,
            "383b57f271466bfb5540ddafce9916c103792209d8d7c9c2053673c0455d6a9c"
        );
        assert!(verify_envelope(
            &value,
            b"test-key",
            "DreamCo-Technologies/Dreamcobots"
        ));
        assert!(!verify_envelope(
            &value,
            b"wrong",
            "DreamCo-Technologies/Dreamcobots"
        ));
        assert!(!verify_envelope(
            &value,
            b"test-key",
            "DreamCo-Technologies/dreamco-rust-runtime"
        ));
    }

    #[test]
    fn rejects_objectives_over_8000_utf8_bytes() {
        let mut value = envelope();
        value.objective = "é".repeat(4001);
        value.signature = sign_envelope(&value, b"test-key").unwrap();
        assert!(!verify_envelope(
            &value,
            b"test-key",
            "DreamCo-Technologies/Dreamcobots"
        ));
    }

    #[test]
    fn queue_claim_ack_and_owner_guard() {
        let mut queue = JobQueue::default();
        queue.enqueue("a".into(), "payload".into(), 2).unwrap();
        let job = queue.claim_next("worker-1", 0, 100).unwrap();
        assert_eq!(job.status, JobStatus::Leased);
        assert!(queue.ack("a", "worker-2").is_err());
        queue.ack("a", "worker-1").unwrap();
        assert_eq!(queue.get("a").unwrap().status, JobStatus::Completed);
    }

    #[test]
    fn expired_lease_is_reclaimed_and_retries_dead_letter() {
        let mut queue = JobQueue::default();
        queue.enqueue("a".into(), "payload".into(), 2).unwrap();
        queue.claim_next("worker-1", 0, 10).unwrap();
        let reclaimed = queue.claim_next("worker-2", 11, 10).unwrap();
        assert_eq!(reclaimed.attempts, 2);
        queue.fail("a", "worker-2").unwrap();
        assert_eq!(queue.get("a").unwrap().status, JobStatus::DeadLetter);
    }
}
