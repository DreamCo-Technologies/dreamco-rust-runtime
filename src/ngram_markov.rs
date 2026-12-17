use crate::training_strategy::{
    MetricDirection, TrainingCheckpointManifest, TrainingMetricResult, TrainingRecord,
    TrainingResult, TrainingStepMetrics, TrainingStrategy,
};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

#[derive(Default)]
struct NGramMarkovModel {
    order: usize,
    alpha: f64,
    vocabulary: HashSet<String>,
    counts: HashMap<Vec<String>, HashMap<String, u64>>,
    trained: bool,
}

#[derive(Serialize)]
struct CountRow {
    context: Vec<String>,
    next_token_counts: std::collections::BTreeMap<String, u64>,
}

#[derive(Serialize)]
struct NGramCheckpoint {
    schema: String,
    strategy_id: String,
    order: usize,
    alpha: f64,
    vocabulary: Vec<String>,
    counts: Vec<CountRow>,
}

impl NGramMarkovModel {
    fn new(order: usize, alpha: f64) -> Self {
        Self {
            order,
            alpha,
            vocabulary: HashSet::from(["<unk>".to_string(), "</s>".to_string()]),
            counts: HashMap::new(),
            trained: false,
        }
    }

    fn fit(&mut self, sequences: &[Vec<String>]) -> TrainingResult<usize> {
        if sequences.is_empty() {
            return Err("at least one training sequence is required".into());
        }
        self.vocabulary = HashSet::from(["<unk>".to_string(), "</s>".to_string()]);
        self.counts.clear();
        let mut tokens_processed = 0usize;
        for sequence in sequences {
            self.vocabulary.extend(sequence.iter().cloned());
            tokens_processed = tokens_processed.saturating_add(sequence.len());
        }
        for sequence in sequences {
            let mut padded = vec!["<s>".to_string(); self.order - 1];
            padded.extend(sequence.iter().cloned());
            padded.push("</s>".to_string());
            for index in (self.order - 1)..padded.len() {
                let start = index.saturating_sub(self.order - 1);
                let context = padded[start..index].to_vec();
                let token = padded[index].clone();
                *self
                    .counts
                    .entry(context)
                    .or_default()
                    .entry(token)
                    .or_default() += 1;
            }
        }
        self.trained = true;
        Ok(tokens_processed)
    }

    fn probability(&self, token: &str, context: &[String]) -> f64 {
        let start = context.len().saturating_sub(self.order - 1);
        let normalized_context = context[start..].to_vec();
        let normalized_token = if self.vocabulary.contains(token) {
            token
        } else {
            "<unk>"
        };
        let row = self.counts.get(&normalized_context);
        let total: u64 = row.map(|values| values.values().sum()).unwrap_or(0);
        let count = row
            .and_then(|values| values.get(normalized_token))
            .copied()
            .unwrap_or(0);
        (count as f64 + self.alpha) / (total as f64 + self.alpha * self.vocabulary.len() as f64)
    }

    fn perplexity(&self, sequences: &[Vec<String>]) -> TrainingResult<(f64, usize)> {
        if !self.trained || sequences.is_empty() {
            return Err("a trained model and non-empty evaluation sequences are required".into());
        }
        let mut negative_log_likelihood = 0.0;
        let mut sample_count = 0usize;
        for sequence in sequences {
            let mut padded = vec!["<s>".to_string(); self.order - 1];
            padded.extend(sequence.iter().cloned());
            padded.push("</s>".to_string());
            for index in (self.order - 1)..padded.len() {
                let start = index.saturating_sub(self.order - 1);
                let probability = self.probability(&padded[index], &padded[start..index]);
                if !probability.is_finite() || probability <= 0.0 {
                    return Err("Markov model produced an invalid token probability".into());
                }
                negative_log_likelihood -= probability.ln();
                sample_count += 1;
            }
        }
        if sample_count == 0 {
            return Err("evaluation contains no scoreable tokens".into());
        }
        let value = (negative_log_likelihood / sample_count as f64).exp();
        if !value.is_finite() {
            return Err("perplexity is not finite".into());
        }
        Ok((value, sample_count))
    }

    fn checkpoint(&self, strategy_id: &str) -> TrainingResult<Vec<u8>> {
        if !self.trained {
            return Err("cannot export an untrained Markov model".into());
        }
        let mut vocabulary: Vec<String> = self.vocabulary.iter().cloned().collect();
        vocabulary.sort();
        let mut counts: Vec<CountRow> = self
            .counts
            .iter()
            .map(|(context, row)| {
                let mut next_token_counts = std::collections::BTreeMap::new();
                for (token, count) in row {
                    next_token_counts.insert(token.clone(), *count);
                }
                CountRow {
                    context: context.clone(),
                    next_token_counts,
                }
            })
            .collect();
        counts.sort_by(|left, right| left.context.cmp(&right.context));
        let checkpoint = NGramCheckpoint {
            schema: "dreamco.ngram_markov_checkpoint.v1".into(),
            strategy_id: strategy_id.into(),
            order: self.order,
            alpha: self.alpha,
            vocabulary,
            counts,
        };
        serde_json::to_vec(&checkpoint)
            .map_err(|error| format!("checkpoint serialization failed: {error}"))
    }
}

pub struct NGramMarkovStrategy {
    pub strategy_id: String,
    pub college_id: String,
    order: usize,
    alpha: f64,
    model: Option<NGramMarkovModel>,
}

impl NGramMarkovStrategy {
    pub fn new(order: usize, alpha: f64) -> TrainingResult<Self> {
        if order == 0 || !alpha.is_finite() || alpha <= 0.0 {
            return Err("n-gram order and smoothing alpha must be positive and finite".into());
        }
        Ok(Self {
            strategy_id: "higher_order_markov_ngram".into(),
            college_id: "college_0_statistical".into(),
            order,
            alpha,
            model: None,
        })
    }

    fn tokenize(records: &[TrainingRecord]) -> Vec<Vec<String>> {
        records
            .iter()
            .map(|record| record.text.split_whitespace().map(str::to_string).collect())
            .collect()
    }
}

impl TrainingStrategy for NGramMarkovStrategy {
    type PreparedBatch = Vec<Vec<String>>;

    fn strategy_id(&self) -> &str {
        &self.strategy_id
    }

    fn college_id(&self) -> &str {
        &self.college_id
    }

    fn prepare_data(&self, records: &[TrainingRecord]) -> TrainingResult<Self::PreparedBatch> {
        if records.is_empty() {
            return Err("training records cannot be empty".into());
        }
        Ok(Self::tokenize(records))
    }

    fn train_step(&mut self, batch: &Self::PreparedBatch) -> TrainingResult<TrainingStepMetrics> {
        let mut model = NGramMarkovModel::new(self.order, self.alpha);
        let tokens_processed = model.fit(batch)?;
        self.model = Some(model);
        Ok(TrainingStepMetrics {
            tokens_processed,
            values: [("training_sequences".to_string(), batch.len() as f64)]
                .into_iter()
                .collect(),
        })
    }

    fn evaluate(
        &self,
        holdout: &[TrainingRecord],
        suite_id: &str,
        split_id: &str,
    ) -> TrainingResult<TrainingMetricResult> {
        let model = self
            .model
            .as_ref()
            .ok_or("model must be trained before evaluation")?;
        let sequences = Self::tokenize(holdout);
        let (value, sample_count) = model.perplexity(&sequences)?;
        Ok(TrainingMetricResult {
            metric_name: "perplexity".into(),
            value,
            direction: MetricDirection::Minimize,
            suite_id: suite_id.into(),
            split_id: split_id.into(),
            sample_count,
            split_role: "private_holdout".into(),
        })
    }

    fn export_checkpoint(&self, staging_path: &Path) -> TrainingResult<TrainingCheckpointManifest> {
        let model = self
            .model
            .as_ref()
            .ok_or("cannot export an untrained model")?;
        let bytes = model.checkpoint(&self.strategy_id)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(staging_path)
            .map_err(|error| format!("cannot create fresh checkpoint staging file: {error}"))?;
        if let Err(error) = file.write_all(&bytes).and_then(|_| file.sync_all()) {
            let _ = fs::remove_file(staging_path);
            return Err(format!("cannot write checkpoint: {error}"));
        }
        TrainingCheckpointManifest::from_bytes(&self.strategy_id, staging_path, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::training_strategy::{\n        certify, TrainingCertificationRequest, VerifiedDataSplitBinding, VerifiedDatasetSplit,\n    };
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn binding() -> VerifiedDataSplitBinding {
        let hash = "a".repeat(64);
        VerifiedDataSplitBinding {
            training: VerifiedDatasetSplit {
                dataset_id: "train-dataset-v1".into(),
                manifest_sha256: hash.clone(),
                split_id: "train-v1".into(),
                loader_split_id: "train-v1".into(),
                data_plane: "licensed_training".into(),
                license_id: "MIT".into(),
                rights_receipt_sha256: hash.clone(),
                provenance_receipt_sha256: hash.clone(),
                split_receipt_sha256: hash.clone(),
                rights_verified: true,
                provenance_verified: true,
                split_hash_verified: true,
                is_holdout: false,
                training_approved: true,
            },
            private_holdout: VerifiedDatasetSplit {
                dataset_id: "holdout-dataset-v1".into(),
                manifest_sha256: hash.clone(),
                split_id: "holdout-v1".into(),
                loader_split_id: "holdout-v1".into(),
                data_plane: "evaluation_only_holdout".into(),
                license_id: "PUBLIC-DOMAIN".into(),
                rights_receipt_sha256: hash.clone(),
                provenance_receipt_sha256: hash.clone(),
                split_receipt_sha256: hash,
                rights_verified: true,
                provenance_verified: true,
                split_hash_verified: true,
                is_holdout: true,
                training_approved: false,
            },
        }
    }

    fn records() -> (Vec<TrainingRecord>, Vec<TrainingRecord>) {
        (
            vec![
                TrainingRecord {
                    record_id: "t1".into(),
                    dataset_id: "train-dataset-v1".into(),
                    split_id: "train-v1".into(),
                    text: "red blue red".into(),
                },
                TrainingRecord {
                    record_id: "t2".into(),
                    dataset_id: "train-dataset-v1".into(),
                    split_id: "train-v1".into(),
                    text: "red blue green".into(),
                },
            ],
            vec![TrainingRecord {
                record_id: "h1".into(),
                dataset_id: "holdout-dataset-v1".into(),
                split_id: "holdout-v1".into(),
                text: "red blue green".into(),
            }],
        )
    }

    fn temp_dir() -> std::path::PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "dreamco-rust-training-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn ngram_trains_evaluates_and_exports_reproducible_checkpoint() {
        let (training, holdout) = records();
        let mut strategy = NGramMarkovStrategy::new(2, 0.1).unwrap();
        let batch = strategy.prepare_data(&training).unwrap();
        let metrics = strategy.train_step(&batch).unwrap();
        assert_eq!(metrics.tokens_processed, 6);
        let result = strategy
            .evaluate(&holdout, "text-v1", "holdout-v1")
            .unwrap();
        assert_eq!(result.metric_name, "perplexity");
        assert!(result.value.is_finite());
        assert!(result.sample_count > 0);

        let directory = temp_dir();
        let path = directory.join("ngram.json");
        let manifest = strategy.export_checkpoint(&path).unwrap();
        assert_eq!(
            manifest.byte_count,
            fs::metadata(&path).unwrap().len() as usize
        );
        assert_eq!(manifest.sha256.len(), 64);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn certification_binds_splits_and_writes_fresh_checkpoint_evidence() {
        let (training, holdout) = records();
        let mut candidate = NGramMarkovStrategy::new(2, 0.1).unwrap();
        let mut baseline = NGramMarkovStrategy::new(2, 0.1).unwrap();
        let directory = temp_dir();
        let checkpoint = directory.join("candidate.json");
        let ledger = directory.join("evidence.jsonl");
        let evidence = certify(
            &mut candidate,
            &mut baseline,
            TrainingCertificationRequest {
                train_records: &training,
                holdout_records: &holdout,
                data_binding: &binding(),
                division_target: "masterbot-001",
                suite_id: "text-v1",
                split_id: "holdout-v1",
                checkpoint_path: &checkpoint,
                evidence_ledger_path: &ledger,
                minimum_improvement: 0.0,
            },
        )
        .unwrap();
        assert!(!evidence.passed_gate);
        assert!(checkpoint.is_file());
        assert!(ledger.is_file());
        assert_eq!(evidence.checkpoint.sha256.len(), 64);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn certification_rejects_checkpoint_and_ledger_path_collision() {
        let (training, holdout) = records();
        let mut candidate = NGramMarkovStrategy::new(2, 0.1).unwrap();
        let mut baseline = NGramMarkovStrategy::new(2, 0.1).unwrap();
        let directory = temp_dir();
        let same = directory.join("same.jsonl");
        let result = certify(
            &mut candidate,
            &mut baseline,
            TrainingCertificationRequest {
                train_records: &training,
                holdout_records: &holdout,
                data_binding: &binding(),
                division_target: "masterbot-001",
                suite_id: "text-v1",
                split_id: "holdout-v1",
                checkpoint_path: &same,
                evidence_ledger_path: &same,
                minimum_improvement: 0.0,
            },
        );
        assert!(result.is_err());
        fs::remove_dir_all(directory).unwrap();
    }
}
