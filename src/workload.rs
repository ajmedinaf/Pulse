use crate::config::MAX_PROMPT_BYTES;
use serde::{Deserialize, Serialize};
use std::{fs::File, io::Read, path::Path};

const DATASET_LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkloadInfo {
    pub prompts: usize,
    pub min_utf8_bytes: usize,
    pub max_utf8_bytes: usize,
    pub fingerprint_fnv1a64: String,
}

#[derive(Clone, Debug)]
pub struct Workload {
    prompts: Vec<String>,
    pub info: WorkloadInfo,
}

impl Workload {
    pub fn new(prompts: Vec<String>) -> Result<Self, &'static str> {
        if prompts.is_empty()
            || prompts
                .iter()
                .any(|p| p.trim().is_empty() || p.len() > MAX_PROMPT_BYTES)
        {
            return Err("workload requires nonempty prompts of at most 65536 UTF-8 bytes");
        }
        let mut hash = 0xcbf29ce484222325_u64;
        for prompt in &prompts {
            for b in (prompt.len() as u64)
                .to_le_bytes()
                .iter()
                .chain(prompt.as_bytes())
            {
                hash = (hash ^ u64::from(*b)).wrapping_mul(0x100000001b3);
            }
        }
        let info = WorkloadInfo {
            prompts: prompts.len(),
            min_utf8_bytes: prompts.iter().map(String::len).min().unwrap_or_default(),
            max_utf8_bytes: prompts.iter().map(String::len).max().unwrap_or_default(),
            fingerprint_fnv1a64: format!("{hash:016x}"),
        };
        Ok(Self { prompts, info })
    }
    pub fn jsonl(path: &Path) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Line {
            prompt: String,
        }
        let mut data = String::new();
        File::open(path)
            .and_then(|f| f.take(DATASET_LIMIT + 1).read_to_string(&mut data))
            .map_err(|e| format!("cannot read UTF-8 dataset: {e}"))?;
        if data.len() as u64 > DATASET_LIMIT {
            return Err("dataset exceeds 16 MiB".into());
        }
        let prompts = data
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty())
            .map(|(i, line)| {
                serde_json::from_str::<Line>(line)
                    .map(|p| p.prompt)
                    .map_err(|_| format!("invalid JSONL prompt on line {}", i + 1))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Self::new(prompts).map_err(str::to_string)
    }
    pub fn prompt(&self, index: usize) -> &str {
        &self.prompts[index % self.prompts.len()]
    }
}
