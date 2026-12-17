use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub type TrainingResult<T> = Result<T, String>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrainingRecord {
    pub record_id: String,
    pub dataset_id: String,
    pub split_id: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct VerifiedDatasetSplit {
    pub dataset_id: String,
    pub manifest_sha256: String,
    pub split_id: String,
    pub loader_split_id: String,
    pub data_plane: String,
    pub license_id: String,
    pub rights_receipt_sha256: String,
    pub provenance_receipt_sha256: String,
    pub split_receipt_sha256: String,
    pub rights_verified: bool,
    pub provenance_verified: bool,
    pub split_hash_verified: bool,
    pub is_holdout: bool,
    pub training_approved: bool,
}

impl VerifiedDatasetSplit {
    pub fn validate(&self, role: &str) -> TrainingResult<()> {
        let allowed_licenses = [
            "MIT",
            "Apache-2.0",
            "BSD-2-Clause",
            "BSD-3-Clause",
            "CC-BY-4.0",
            "PUBLIC-DOMAIN",
            "PROPRIETARY",
        ];
        let hashes = [
            self.manifest_sha256.as_str(),
            self.rights_receipt_sha256.as_str(),
            self.provenance_receipt_sha256.as_str(),
            self.split_receipt_sha256.as_str(),
        ];
        if self.dataset_id.trim().is_empty()
            || self.split_id.trim().is_empty()
            || self.loader_split_id != self.split_id
        {
            return Err("loader must be bound to the exact immutable dataset split".into());
        }
        if hashes.iter().any(|value| {
            value.len() != 64
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        }) {
            return Err(
                "dataset manifest and verification receipts require lowercase SHA-256 identities"
                    .into(),
            );
        }
        if !allowed_licenses.contains(&self.license_id.as_str()) {
            return Err("dataset license is not approved for commercial training".into());
        }
        if !self.rights_verified || !self.provenance_verified || !self.split_hash_verified {
            return Err(
                "rights, provenance, and split hashes require independent verification".into(),
            );
        }
        match role {
            "training" => {
                let planes = [
                    "dreamco_owned_training",
                    "licensed_training",
                    "user_contributed_opt_in_training",
                    "public_domain_training",
                    "permissive_commercial_training",
                    "proprietary_training",
                ];
                if !planes.contains(&self.data_plane.as_str())
                    || self.is_holdout
                    || !self.training_approved
                {
                    return Err("training split must be approved and cannot be a holdout".into());
                }
            }
            "holdout" => {
                if self.data_plane != "evaluation_only_holdout"
                    || !self.is_holdout
                    || self.training_approved
                {
                    return Err(
                        "private holdout must be evaluation-only and blocked from training".into(),
                    );
                }
            }
            _ => return Err("unknown dataset split role".into()),
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct VerifiedDataSplitBinding {
    pub training: VerifiedDatasetSplit,
    pub private_holdout: VerifiedDatasetSplit,
}

impl VerifiedDataSplitBinding {
    pub fn validate(
        &self,
        train_records: &[TrainingRecord],
        holdout_records: &[TrainingRecord],
        expected_holdout_split_id: &str,
    ) -> TrainingResult<()> {
        self.training.validate("training")?;
        self.private_holdout.validate("holdout")?;
        if self.training.dataset_id == self.private_holdout.dataset_id
            || self.training.split_id == self.private_holdout.split_id
            || self.private_holdout.split_id != expected_holdout_split_id
        {
            return Err("training and private holdout identities must be separate and match the requested split".into());
        }
        if train_records.is_empty() || holdout_records.is_empty() {
            return Err("non-empty training and private holdout records are required".into());
        }
        fn validate_records(
            records: &[TrainingRecord],
            split: &VerifiedDatasetSplit,
        ) -> TrainingResult<Vec<String>> {
            let mut ids = Vec::with_capacity(records.len());
            for record in records {
                if record.dataset_id != split.dataset_id || record.split_id != split.split_id {
                    return Err(
                        "loader returned a record outside its verified dataset split".into(),
                    );
                }
                if record.record_id.trim().is_empty() || ids.contains(&record.record_id) {
                    return Err("record IDs must be non-empty and unique within each split".into());
                }
                ids.push(record.record_id.clone());
            }
            Ok(ids)
        }
        let train_ids = validate_records(train_records, &self.training)?;
        let holdout_ids = validate_records(holdout_records, &self.private_holdout)?;
        if train_ids.iter().any(|id| holdout_ids.contains(id)) {
            return Err("training/private-holdout record leakage detected".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum MetricDirection {
    Minimize,
    Maximize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TrainingMetricResult {
    pub metric_name: String,
    pub value: f64,
    pub direction: MetricDirection,
    pub suite_id: String,
    pub split_id: String,
    pub sample_count: usize,
    pub split_role: String,
}

impl TrainingMetricResult {
    pub fn improvement_over(&self, baseline: &Self) -> TrainingResult<f64> {
        if self.metric_name != baseline.metric_name
            || self.direction != baseline.direction
            || self.suite_id != baseline.suite_id
            || self.split_id != baseline.split_id
            || self.split_role != "private_holdout"
            || baseline.split_role != "private_holdout"
            || self.sample_count == 0
            || self.sample_count != baseline.sample_count
            || !self.value.is_finite()
            || !baseline.value.is_finite()
        {
            return Err("candidate and baseline metrics are not comparable on the requested private holdout".into());
        }
        Ok(match self.direction {
            MetricDirection::Minimize => baseline.value - self.value,
            MetricDirection::Maximize => self.value - baseline.value,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TrainingStepMetrics {
    pub tokens_processed: usize,
    pub values: std::collections::BTreeMap<String, f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrainingCheckpointManifest {
    pub schema: String,
    pub strategy_id: String,
    pub artifact_path: String,
    pub sha256: String,
    pub byte_count: usize,
}

impl TrainingCheckpointManifest {
    pub fn from_bytes(
        strategy_id: &str,
        artifact_path: &Path,
        bytes: &[u8],
    ) -> TrainingResult<Self> {
        if strategy_id.trim().is_empty() || bytes.is_empty() {
            return Err("checkpoint strategy identity and non-empty bytes are required".into());
        }
        Ok(Self {
            schema: "dreamco.training_checkpoint.v1".into(),
            strategy_id: strategy_id.into(),
            artifact_path: artifact_path.to_string_lossy().into_owned(),
            sha256: hex(&Sha256::digest(bytes)),
            byte_count: bytes.len(),
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub trait TrainingStrategy {
    type PreparedBatch;

    fn strategy_id(&self) -> &str;
    fn college_id(&self) -> &str;
    fn prepare_data(&self, records: &[TrainingRecord]) -> TrainingResult<Self::PreparedBatch>;
    fn train_step(&mut self, batch: &Self::PreparedBatch) -> TrainingResult<TrainingStepMetrics>;
    fn evaluate(
        &self,
        holdout: &[TrainingRecord],
        suite_id: &str,
        split_id: &str,
    ) -> TrainingResult<TrainingMetricResult>;
    fn export_checkpoint(&self, staging_path: &Path) -> TrainingResult<TrainingCheckpointManifest>;
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TrainingCertificationEvidence {
    pub schema: String,
    pub strategy_id: String,
    pub baseline_strategy_id: String,
    pub college_id: String,
    pub division_target: String,
    pub baseline_metric: TrainingMetricResult,
    pub candidate_metric: TrainingMetricResult,
    pub improvement_over_baseline: f64,
    pub passed_gate: bool,
    pub promotion_status: String,
    pub tokens_processed: usize,
    pub wall_clock_seconds: f64,
    pub checkpoint: TrainingCheckpointManifest,
    pub data_binding: VerifiedDataSplitBinding,
}

/// Inputs that bind a training certification to its datasets, holdout, and evidence outputs.
pub struct TrainingCertificationRequest<'a> {
    pub train_records: &'a [TrainingRecord],
    pub holdout_records: &'a [TrainingRecord],
    pub data_binding: &'a VerifiedDataSplitBinding,
    pub division_target: &'a str,
    pub suite_id: &'a str,
    pub split_id: &'a str,
    pub checkpoint_path: &'a Path,
    pub evidence_ledger_path: &'a Path,
    pub minimum_improvement: f64,
}

fn normalized_path(path: &Path) -> TrainingResult<PathBuf> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| format!("cannot create artifact directory: {error}"))?;
    let canonical_parent = parent
        .canonicalize()
        .map_err(|error| format!("cannot resolve artifact directory: {error}"))?;
    let file_name = path
        .file_name()
        .ok_or("artifact path requires a filename")?;
    Ok(canonical_parent.join(file_name))
}

pub fn certify<Candidate: TrainingStrategy, Baseline: TrainingStrategy>(
    candidate: &mut Candidate,
    baseline: &mut Baseline,
    request: TrainingCertificationRequest<'_>,
) -> TrainingResult<TrainingCertificationEvidence> {
    let TrainingCertificationRequest {
        train_records,
        holdout_records,
        data_binding,
        division_target,
        suite_id,
        split_id,
        checkpoint_path,
        evidence_ledger_path,
        minimum_improvement,
    } = request;
    let valid_target = division_target
        .strip_prefix("masterbot-")
        .is_some_and(|suffix| {
            suffix.len() == 3 && suffix.bytes().all(|byte| byte.is_ascii_digit())
        })
        || division_target
            .strip_prefix("domain-")
            .is_some_and(|suffix| {
                !suffix.is_empty()
                    && suffix.bytes().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
                    })
            });
    if !valid_target || suite_id.trim().is_empty() || split_id.trim().is_empty() {
        return Err("canonical target, suite ID, and split ID are required".into());
    }
    if baseline.college_id() != "college_0_statistical" {
        return Err("certification baseline must belong to College 0".into());
    }
    if !minimum_improvement.is_finite() || minimum_improvement < 0.0 {
        return Err("minimum improvement must be finite and non-negative".into());
    }

    let checkpoint = normalized_path(checkpoint_path)?;
    let ledger = normalized_path(evidence_ledger_path)?;
    if checkpoint == ledger {
        return Err("checkpoint and evidence ledger must be different files".into());
    }
    if checkpoint.exists() {
        return Err("checkpoint destination already exists; refusing to overwrite".into());
    }
    data_binding.validate(train_records, holdout_records, split_id)?;

    let started = Instant::now();
    let baseline_batch = baseline.prepare_data(train_records)?;
    let candidate_batch = candidate.prepare_data(train_records)?;
    let _ = baseline.train_step(&baseline_batch)?;
    let candidate_metrics = candidate.train_step(&candidate_batch)?;
    let baseline_metric = baseline.evaluate(holdout_records, suite_id, split_id)?;
    let candidate_metric = candidate.evaluate(holdout_records, suite_id, split_id)?;
    if baseline_metric.suite_id != suite_id
        || baseline_metric.split_id != split_id
        || candidate_metric.suite_id != suite_id
        || candidate_metric.split_id != split_id
    {
        return Err("metric result is not bound to the requested holdout suite and split".into());
    }
    let improvement = candidate_metric.improvement_over(&baseline_metric)?;

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("system clock error: {error}"))?
        .as_nanos();
    let file_name = checkpoint
        .file_name()
        .ok_or("checkpoint path requires a filename")?
        .to_string_lossy();
    let staging = checkpoint.with_file_name(format!(
        ".{file_name}.{}.{}.staging",
        std::process::id(),
        nonce
    ));
    let export_result = candidate.export_checkpoint(&staging);
    let exported = match export_result {
        Ok(value) => value,
        Err(error) => {
            let _ = fs::remove_file(&staging);
            return Err(error);
        }
    };
    let bytes = fs::read(&staging)
        .map_err(|error| format!("exporter did not create staging checkpoint: {error}"))?;
    if bytes.is_empty()
        || exported.schema != "dreamco.training_checkpoint.v1"
        || exported.strategy_id != candidate.strategy_id()
        || exported.artifact_path.as_str() != staging.to_string_lossy().as_ref()
        || exported.sha256 != hex(&Sha256::digest(&bytes))
        || exported.byte_count != bytes.len()
    {
        let _ = fs::remove_file(&staging);
        return Err(
            "checkpoint export manifest does not match a fresh non-empty staging artifact".into(),
        );
    }
    if let Err(error) = fs::hard_link(&staging, &checkpoint) {
        let _ = fs::remove_file(&staging);
        return Err(format!(
            "cannot publish checkpoint without overwrite: {error}"
        ));
    }
    let _ = fs::remove_file(&staging);

    let passed = improvement > minimum_improvement;
    let evidence = TrainingCertificationEvidence {
        schema: "dreamco.training_evidence.v1".into(),
        strategy_id: candidate.strategy_id().into(),
        baseline_strategy_id: baseline.strategy_id().into(),
        college_id: candidate.college_id().into(),
        division_target: division_target.into(),
        baseline_metric,
        candidate_metric,
        improvement_over_baseline: improvement,
        passed_gate: passed,
        promotion_status: if passed {
            "ELIGIBLE_FOR_SEPARATE_REVIEW"
        } else {
            "REJECTED"
        }
        .into(),
        tokens_processed: candidate_metrics.tokens_processed,
        wall_clock_seconds: started.elapsed().as_secs_f64(),
        checkpoint: TrainingCheckpointManifest::from_bytes(
            candidate.strategy_id(),
            &checkpoint,
            &bytes,
        )?,
        data_binding: data_binding.clone(),
    };
    let mut line = serde_json::to_vec(&evidence)
        .map_err(|error| format!("cannot serialize training evidence: {error}"))?;
    line.push(b'\n');
    let write_result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new().create(true).append(true).open(&ledger)?;
        file.write_all(&line)?;
        file.sync_all()
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&checkpoint);
        return Err(format!("cannot persist training evidence: {error}"));
    }
    Ok(evidence)
}
