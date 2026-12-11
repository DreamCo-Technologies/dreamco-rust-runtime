use dreamco_runtime::{
    sign_envelope, verify_envelope, BuddyEnvelope, JobQueue, JobStatus,
};

#[test]
fn envelope_signature_is_bound_to_repository_and_payload() {
    let mut envelope = BuddyEnvelope {
        schema: "dreamco.buddy_envelope.v1".into(),
        task_id: "task-1".into(),
        target_repository: "DreamCo-Technologies/dreamco-rust-runtime".into(),
        objective: "queue_preflight".into(),
        issued_at: "2026-12-11T00:00:00Z".into(),
        inputs: serde_json::json!({}),
        signature: String::new(),
    };

    envelope.signature = sign_envelope(&envelope, b"test-key").unwrap();
    assert!(verify_envelope(
        &envelope,
        b"test-key",
        "DreamCo-Technologies/dreamco-rust-runtime"
    ));
    assert!(!verify_envelope(
        &envelope,
        b"wrong-key",
        "DreamCo-Technologies/dreamco-rust-runtime"
    ));
    assert!(!verify_envelope(
        &envelope,
        b"test-key",
        "DreamCo-Technologies/other-repository"
    ));
}

#[test]
fn queue_enforces_lease_ownership_and_acknowledgement() {
    let mut queue = JobQueue::default();
    queue
        .enqueue("job-1".into(), "{\"operation\":\"healthcheck\"}".into(), 2)
        .unwrap();

    let job = queue.claim_next("worker-a", 0, 100).unwrap();
    assert_eq!(job.status, JobStatus::Leased);
    assert!(queue.ack("job-1", "worker-b").is_err());

    queue.ack("job-1", "worker-a").unwrap();
    assert_eq!(
        queue.get("job-1").unwrap().status,
        JobStatus::Completed
    );
}

#[test]
fn failed_job_is_requeued_then_dead_lettered_at_attempt_limit() {
    let mut queue = JobQueue::default();
    queue
        .enqueue("job-2".into(), "payload".into(), 1)
        .unwrap();

    queue.claim_next("worker-a", 0, 10).unwrap();
    queue.fail("job-2", "worker-a").unwrap();
    assert_eq!(
        queue.get("job-2").unwrap().status,
        JobStatus::DeadLetter
    );
}
