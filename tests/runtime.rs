use dreamco_runtime::{healthcheck, TaskRecord, TaskState};

#[test]
fn task_lifecycle_is_validated() {
    let mut task = TaskRecord::new("job-1").unwrap();
    assert_eq!(task.state, TaskState::Queued);
    task.start().unwrap();
    task.finish(true).unwrap();
    assert_eq!(task.state, TaskState::Succeeded);
    assert_eq!(task.attempts, 1);
}

#[test]
fn empty_task_id_is_rejected() {
    assert!(TaskRecord::new(" ").is_err());
}

#[test]
fn healthcheck_is_ready() {
    assert_eq!(healthcheck(), "ready");
}
