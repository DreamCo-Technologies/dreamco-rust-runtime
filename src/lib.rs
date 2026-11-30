//! Safe, deterministic runtime primitives. This crate does not execute untrusted code.
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskState { Queued, Running, Succeeded, Failed, Cancelled }

#[derive(Debug, Clone)]
pub struct TaskRecord { pub id: String, pub state: TaskState, pub attempts: u32 }

impl TaskRecord {
    pub fn new(id: impl Into<String>) -> Result<Self, &'static str> {
        let id = id.into();
        if id.trim().is_empty() { return Err("task id must not be empty"); }
        Ok(Self { id, state: TaskState::Queued, attempts: 0 })
    }
    pub fn start(&mut self) -> Result<(), &'static str> {
        if self.state != TaskState::Queued { return Err("only queued tasks can start"); }
        self.attempts += 1; self.state = TaskState::Running; Ok(())
    }
    pub fn finish(&mut self, success: bool) -> Result<(), &'static str> {
        if self.state != TaskState::Running { return Err("only running tasks can finish"); }
        self.state = if success { TaskState::Succeeded } else { TaskState::Failed }; Ok(())
    }
}

pub fn within_budget<T>(budget: Duration, operation: impl FnOnce() -> T) -> Result<T, &'static str> {
    let start = Instant::now();
    let value = operation();
    if start.elapsed() > budget { Err("operation exceeded time budget") } else { Ok(value) }
}

pub fn healthcheck() -> &'static str { "ok" }
