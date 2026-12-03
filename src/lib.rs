//! Deterministic in-memory job runtime with leases, retries, and HMAC Buddy envelopes.
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::BTreeMap;
type HmacSha256 = Hmac<Sha256>;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuddyEnvelope { pub schema: String, pub task_id: String, pub target_repository: String, pub objective: String, pub issued_at: String, pub inputs: serde_json::Value, pub signature: String }
#[derive(Serialize)]
struct Canonical<'a> { schema: &'a str, task_id: &'a str, target_repository: &'a str, objective: &'a str, issued_at: &'a str, inputs: &'a serde_json::Value }
pub fn sign_envelope(e: &BuddyEnvelope, key: &[u8]) -> Result<String, &'static str> {
    if key.is_empty() { return Err("HMAC key required"); }
    let payload = serde_json::to_vec(&Canonical { schema:&e.schema, task_id:&e.task_id, target_repository:&e.target_repository, objective:&e.objective, issued_at:&e.issued_at, inputs:&e.inputs }).map_err(|_| "canonical serialization failed")?;
    let mut mac = HmacSha256::new_from_slice(key).map_err(|_| "invalid HMAC key")?; mac.update(&payload); Ok(hex(&mac.finalize().into_bytes()))
}
pub fn verify_envelope(e: &BuddyEnvelope, key: &[u8], repository: &str) -> bool {
    if key.is_empty() || e.schema != "dreamco.buddy_envelope.v1" || e.target_repository != repository || e.task_id.trim().is_empty() || e.objective.trim().is_empty() || e.objective.len() > 8000 { return false; }
    sign_envelope(e,key).map(|expected| constant_time_hex_eq(&expected,&e.signature)).unwrap_or(false)
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }
fn constant_time_hex_eq(a:&str,b:&str)->bool { if a.len()!=b.len(){return false;} let mut diff=0u8; for (x,y) in a.bytes().zip(b.bytes()){diff|=x^y;} diff==0 }
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobStatus { Queued, Leased, Completed, DeadLetter }
#[derive(Clone, Debug)]
pub struct Job { pub id:String, pub payload:String, pub status:JobStatus, pub attempts:u32, pub max_attempts:u32, pub lease_owner:Option<String>, pub lease_expires_at_ms:Option<u64> }
#[derive(Default)]
pub struct JobQueue { jobs:BTreeMap<String,Job> }
impl JobQueue {
    pub fn enqueue(&mut self,id:String,payload:String,max_attempts:u32)->Result<(), &'static str>{ if id.trim().is_empty()||max_attempts==0{return Err("invalid job contract");} if self.jobs.contains_key(&id){return Err("duplicate job id");} self.jobs.insert(id.clone(),Job{id,payload,status:JobStatus::Queued,attempts:0,max_attempts,lease_owner:None,lease_expires_at_ms:None});Ok(()) }
    pub fn claim_next(&mut self,worker:&str,now_ms:u64,lease_ms:u64)->Option<Job>{ if worker.trim().is_empty()||lease_ms==0{return None;} let id=self.jobs.iter().find(|(_,j)|j.status==JobStatus::Queued||(j.status==JobStatus::Leased&&j.lease_expires_at_ms.unwrap_or(u64::MAX)<=now_ms)).map(|(id,_)|id.clone())?; let job=self.jobs.get_mut(&id)?; job.status=JobStatus::Leased;job.attempts+=1;job.lease_owner=Some(worker.to_string());job.lease_expires_at_ms=Some(now_ms.saturating_add(lease_ms));Some(job.clone()) }
    pub fn ack(&mut self,id:&str,worker:&str)->Result<(), &'static str>{ let j=self.jobs.get_mut(id).ok_or("job not found")?;if j.status!=JobStatus::Leased||j.lease_owner.as_deref()!=Some(worker){return Err("lease owner mismatch");}j.status=JobStatus::Completed;j.lease_owner=None;j.lease_expires_at_ms=None;Ok(()) }
    pub fn fail(&mut self,id:&str,worker:&str)->Result<(), &'static str>{let j=self.jobs.get_mut(id).ok_or("job not found")?;if j.status!=JobStatus::Leased||j.lease_owner.as_deref()!=Some(worker){return Err("lease owner mismatch");}j.status=if j.attempts>=j.max_attempts{JobStatus::DeadLetter}else{JobStatus::Queued};j.lease_owner=None;j.lease_expires_at_ms=None;Ok(())}
    pub fn get(&self,id:&str)->Option<&Job>{self.jobs.get(id)}
}
#[cfg(test)] mod tests {
 use super::*;
 fn env()->BuddyEnvelope{BuddyEnvelope{schema:"dreamco.buddy_envelope.v1".into(),task_id:"t1".into(),target_repository:"DreamCo-Technologies/dreamco-rust-runtime".into(),objective:"process job".into(),issued_at:"2026-12-03T00:00:00Z".into(),inputs:serde_json::json!({"safe":true}),signature:String::new()}}
 #[test] fn envelope_signature_is_bound(){let mut e=env();e.signature=sign_envelope(&e,b"key").unwrap();assert!(verify_envelope(&e,b"key","DreamCo-Technologies/dreamco-rust-runtime"));assert!(!verify_envelope(&e,b"bad","DreamCo-Technologies/dreamco-rust-runtime"));}
 #[test] fn queue_claim_ack_and_owner_guard(){let mut q=JobQueue::default();q.enqueue("a".into(),"payload".into(),2).unwrap();let j=q.claim_next("worker-1",0,100).unwrap();assert_eq!(j.status,JobStatus::Leased);assert!(q.ack("a","worker-2").is_err());q.ack("a","worker-1").unwrap();assert_eq!(q.get("a").unwrap().status,JobStatus::Completed);}
 #[test] fn expired_lease_is_reclaimed_and_retries_dead_letter(){let mut q=JobQueue::default();q.enqueue("a".into(),"p".into(),2).unwrap();q.claim_next("w1",0,10).unwrap();let j=q.claim_next("w2",11,10).unwrap();assert_eq!(j.attempts,2);q.fail("a","w2").unwrap();assert_eq!(q.get("a").unwrap().status,JobStatus::DeadLetter);}
}
