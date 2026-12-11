use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

fn invoke(payload: Value) -> (i32, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dreamco-rust-runtime"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("specialist runtime binary should start");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(payload.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

fn task(operation: &str) -> Value {
    json!({
        "capability_id": "runtime.rust.task_lifecycle",
        "target_repository": "DreamCo-Technologies/dreamco-rust-runtime",
        "task_id": "contract-test-001",
        "objective": "Verify the local specialist runtime contract without external effects.",
        "context": {"operation": operation}
    })
}

#[test]
fn healthcheck_emits_versioned_specialist_result() {
    let (status, stdout, stderr) = invoke(task("healthcheck"));
    assert_eq!(status, 0, "{stderr}");
    let result: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(result["schema"], "dreamco.specialist_result.v1");
    assert_eq!(result["status"], "completed");
    assert_eq!(result["task_id"], "contract-test-001");
    assert_eq!(result["result"]["healthy"], true);
    assert_eq!(result["result"]["queue_backend"], "in_memory_only");
    assert_eq!(result["evidence"]["external_side_effects"], false);
    assert_eq!(result["evidence"]["model_training"], "not_performed");
}

#[test]
fn queue_preflight_exercises_local_lease_and_ack_contract() {
    let (status, stdout, stderr) = invoke(task("queue_preflight"));
    assert_eq!(status, 0, "{stderr}");
    let result: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(result["status"], "completed");
    assert_eq!(
        result["result"]["state_trace"],
        json!(["queued", "leased", "completed"])
    );
    assert_eq!(result["result"]["durability"], "in_memory_only");
    assert_eq!(result["result"]["lease_owner_verified"], true);
}

#[test]
fn target_repository_mismatch_is_rejected_without_execution() {
    let mut payload = task("healthcheck");
    payload["target_repository"] = json!("DreamCo-Technologies/other-repository");
    let (status, stdout, stderr) = invoke(payload);
    assert_eq!(status, 0, "{stderr}");
    let result: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(result["status"], "rejected");
    assert_eq!(result["error_code"], "target_repository_mismatch");
    assert_eq!(result["evidence"]["external_side_effects"], false);
}

#[test]
fn unknown_operations_and_invalid_task_ids_fail_closed() {
    let (status, stdout, stderr) = invoke(task("execute_arbitrary_code"));
    assert_eq!(status, 0, "{stderr}");
    let result: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(result["status"], "rejected");
    assert_eq!(result["error_code"], "unsupported_operation");

    let mut payload = task("healthcheck");
    payload["task_id"] = json!("../escape");
    let (status, stdout, stderr) = invoke(payload);
    assert_eq!(status, 0, "{stderr}");
    let result: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(result["status"], "rejected");
    assert_eq!(result["error_code"], "invalid_task_id");
}

#[test]
fn malformed_or_unknown_fields_are_rejected_at_the_process_boundary() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dreamco-rust-runtime"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(br#"{"unexpected":true}"#)
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("does not match"));
}
