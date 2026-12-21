//! Bounded stdin/stdout entrypoint for Buddy's specialist-task contract.
//!
//! This executable performs only local, deterministic preflight operations.
//! It does not access the network, execute submitted code, persist jobs, train
//! models, or perform external side effects.
use dreamco_rust_runtime::{JobQueue, JobStatus};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{self, Read};

const MAX_REQUEST_BYTES: usize = 64 * 1024;
const TARGET_REPOSITORY: &str = "DreamCo-Technologies/dreamco-rust-runtime";
const CAPABILITY_ID: &str = "runtime.rust.task_lifecycle";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpecialistTask {
    capability_id: String,
    target_repository: String,
    task_id: String,
    objective: String,
    context: TaskContext,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskContext {
    operation: String,
}

#[derive(Debug, Serialize)]
struct SpecialistResult {
    schema: &'static str,
    task_id: String,
    capability_id: String,
    target_repository: &'static str,
    status: &'static str,
    result: Option<Value>,
    error_code: Option<&'static str>,
    evidence: Value,
}

fn valid_task_id(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && value.len() <= 128
        && chars.all(|ch| ch.is_ascii_alphanumeric() || "._:-".contains(ch))
}

fn response(
    task_id: String,
    status: &'static str,
    result: Option<Value>,
    error_code: Option<&'static str>,
) -> SpecialistResult {
    SpecialistResult {
        schema: "dreamco.specialist_result.v1",
        task_id,
        capability_id: CAPABILITY_ID.to_string(),
        target_repository: TARGET_REPOSITORY,
        status,
        result,
        error_code,
        evidence: json!({
            "execution_scope": "local_process",
            "external_side_effects": false,
            "persistent_storage": "not_used",
            "model_training": "not_performed",
            "source_revision": option_env!("GITHUB_SHA")
        }),
    }
}

fn handle_task(task: SpecialistTask) -> SpecialistResult {
    if !valid_task_id(&task.task_id) {
        return response(task.task_id, "rejected", None, Some("invalid_task_id"));
    }
    if task.target_repository != TARGET_REPOSITORY {
        return response(
            task.task_id,
            "rejected",
            None,
            Some("target_repository_mismatch"),
        );
    }
    if task.capability_id != CAPABILITY_ID {
        return response(
            task.task_id,
            "rejected",
            None,
            Some("unsupported_capability"),
        );
    }
    if task.objective.trim().is_empty() || task.objective.len() > 8_000 {
        return response(task.task_id, "rejected", None, Some("invalid_objective"));
    }

    match task.context.operation.as_str() {
        "healthcheck" => response(
            task.task_id,
            "completed",
            Some(json!({
                "healthy": true,
                "runtime": "rust",
                "queue_backend": "in_memory_only",
                "arbitrary_code_execution": false
            })),
            None,
        ),
        "queue_preflight" => {
            let mut queue = JobQueue::default();
            let payload =
                json!({"objective": task.objective, "operation": "queue_preflight"}).to_string();
            if queue.enqueue(task.task_id.clone(), payload, 1).is_err() {
                return response(task.task_id, "rejected", None, Some("queue_enqueue_failed"));
            }
            let Some(leased) = queue.claim_next("buddy-preflight", 0, 1_000) else {
                return response(task.task_id, "rejected", None, Some("queue_lease_failed"));
            };
            if queue.ack(&task.task_id, "buddy-preflight").is_err() {
                return response(task.task_id, "rejected", None, Some("queue_ack_failed"));
            }
            let completed = queue
                .get(&task.task_id)
                .map(|job| job.status == JobStatus::Completed)
                .unwrap_or(false);
            response(
                task.task_id,
                if completed { "completed" } else { "rejected" },
                Some(json!({
                    "state_trace": ["queued", "leased", "completed"],
                    "attempts": leased.attempts,
                    "durability": "in_memory_only",
                    "lease_owner_verified": true
                })),
                if completed {
                    None
                } else {
                    Some("queue_state_not_completed")
                },
            )
        }
        _ => response(
            task.task_id,
            "rejected",
            None,
            Some("unsupported_operation"),
        ),
    }
}

fn main() {
    let mut input = Vec::new();
    if io::stdin()
        .take((MAX_REQUEST_BYTES + 1) as u64)
        .read_to_end(&mut input)
        .is_err()
    {
        eprintln!("failed to read request");
        std::process::exit(2);
    }
    if input.len() > MAX_REQUEST_BYTES {
        eprintln!("request exceeds 65536-byte limit");
        std::process::exit(2);
    }
    let task: SpecialistTask = match serde_json::from_slice(&input) {
        Ok(value) => value,
        Err(_) => {
            eprintln!("request does not match dreamco.specialist_task.v1 input contract");
            std::process::exit(2);
        }
    };
    let output = handle_task(task);
    match serde_json::to_string(&output) {
        Ok(encoded) => println!("{encoded}"),
        Err(_) => {
            eprintln!("failed to serialize specialist result");
            std::process::exit(2);
        }
    }
}
