//! Deterministic job runtime with in-memory and durable SQLite queues, leases, retries, and HMAC Buddy envelopes.

pub mod ngram_markov;
pub mod sqlite_queue;
pub mod training_strategy;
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

fn canonical_payload(envelope: &BuddyEnvelope) -> Result<Vec<u8>, &'static str> {
    if envelope.schema != "dreamco.buddy_envelope.v1"
        || envelope.task_id.trim().is_empty()
        || envelope.task_id.len() > 128
        || envelope.target_repository.trim().is_empty()
        || envelope.target_repository.len() > 256
        || envelope.objective.trim().is_empty()
        || envelope.objective.len() > 8_000
        || envelope.issued_at.trim().is_empty()
        || envelope.issued_at.len() > 64
    {
        return Err("invalid BuddyEnvelope field bounds");
    }

    let inputs = envelope
        .inputs
        .as_object()
        .ok_or("inputs must be a string map")?;
    if inputs.len() > 64
        || inputs.iter().any(|(key, value)| {
            key.is_empty()
                || key.len() > 128
                || value.as_str().is_none_or(|text| text.len() > 4_096)
        })
    {
        return Err("invalid BuddyEnvelope inputs");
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
    if payload.len() > 65_536 {
        return Err("canonical BuddyEnvelope payload exceeds 65536 bytes");
    }
    Ok(payload)
}

pub fn sign_envelope(envelope: &BuddyEnvelope, key: &[u8]) -> Result<String, &'static str> {
    if key.is_empty() {
        return Err("HMAC key required");
    }
    let payload = canonical_payload(envelope)?;
    let mut mac = HmacSha256::new_from_slice(key).map_err(|_| "invalid HMAC key")?;
    mac.update(&payload);
    Ok(hex(&mac.finalize().into_bytes()))
}

pub fn verify_envelope(envelope: &BuddyEnvelope, key: &[u8], repository: &str) -> bool {
    if key.is_empty()
        || envelope.target_repository != repository
        || envelope.signature.len() != 64
        || !envelope
            .signature
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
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
        assert!(sign_envelope(&value, b"test-key").is_err());
    }

    #[test]
    fn rejects_invalid_envelope_field_and_input_bounds() {
        let mut value = envelope();
        value.task_id = " ".to_string();
        assert!(sign_envelope(&value, b"test-key").is_err());

        let mut value = envelope();
        value.issued_at = "x".repeat(65);
        assert!(sign_envelope(&value, b"test-key").is_err());

        let mut value = envelope();
        value.inputs = serde_json::json!({"bad": 1});
        assert!(sign_envelope(&value, b"test-key").is_err());

        let mut value = envelope();
        value.inputs = serde_json::json!({"bad": "x".repeat(4097)});
        assert!(sign_envelope(&value, b"test-key").is_err());

        let mut value = envelope();
        value.inputs = serde_json::json!((0..65)
            .map(|i| (format!("k{i}"), "v"))
            .collect::<std::collections::BTreeMap<_, _>>());
        assert!(sign_envelope(&value, b"test-key").is_err());
    }

    #[test]
    fn rejects_malformed_signatures_and_oversized_canonical_payloads() {
        let mut value = envelope();
        value.signature = "z".repeat(64);
        assert!(!verify_envelope(
            &value,
            b"test-key",
            "DreamCo-Technologies/Dreamcobots"
        ));

        let mut value = envelope();
        value.inputs = serde_json::json!({"data": "x".repeat(4096)});
        assert!(sign_envelope(&value, b"test-key").is_ok());
        value.inputs = serde_json::json!({"a": "x".repeat(4096), "b": "y".repeat(4096), "c": "z".repeat(4096), "d": "w".repeat(4096), "e": "v".repeat(4096), "f": "u".repeat(4096), "g": "t".repeat(4096), "h": "s".repeat(4096), "i": "r".repeat(4096), "j": "q".repeat(4096), "k": "p".repeat(4096), "l": "o".repeat(4096), "m": "n".repeat(4096), "n": "m".repeat(4096), "o": "l".repeat(4096), "p": "k".repeat(4096), "q": "j".repeat(4096)});
        assert!(sign_envelope(&value, b"test-key").is_err());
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
