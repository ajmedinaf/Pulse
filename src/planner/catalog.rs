//! Reference hardware, model and API assumptions. Every number here is an
//! editable planning assumption, not a vendor quote. Verify datasheets and
//! prices before buying anything.

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

/// Open-weight model size classes with the architecture numbers that drive memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
pub enum ModelId {
    #[serde(rename = "llm-4b")]
    #[value(name = "llm-4b")]
    Llm4b,
    #[serde(rename = "llm-8b")]
    #[value(name = "llm-8b")]
    Llm8b,
    #[default]
    #[serde(rename = "llm-32b")]
    #[value(name = "llm-32b")]
    Llm32b,
    #[serde(rename = "llm-70b")]
    #[value(name = "llm-70b")]
    Llm70b,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Model {
    pub id: ModelId,
    pub label: &'static str,
    pub params_billion: f64,
    pub layers: u32,
    pub kv_heads: u32,
    pub head_dim: u32,
}

impl ModelId {
    pub const fn spec(self) -> Model {
        let (label, params_billion, layers, kv_heads, head_dim) = match self {
            Self::Llm4b => ("4B class", 4.0, 34, 4, 256),
            Self::Llm8b => ("8B class", 8.0, 32, 8, 128),
            Self::Llm32b => ("32B class", 32.0, 64, 8, 128),
            Self::Llm70b => ("70B class", 70.0, 80, 8, 128),
        };
        Model {
            id: self,
            label,
            params_billion,
            layers,
            kv_heads,
            head_dim,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Quant {
    Fp16,
    #[default]
    Int8,
    Int4,
}

impl Quant {
    /// Int4 includes about 10% for scales and unquantized layers.
    pub const fn bytes_per_param(self) -> f64 {
        match self {
            Self::Fp16 => 2.0,
            Self::Int8 => 1.0,
            Self::Int4 => 0.55,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum GpuId {
    /// Cheapest option over the planning horizon that meets the objectives.
    #[default]
    Auto,
    L4,
    L40s,
    A100,
    H100,
    H200,
    /// Desktop card for measuring on your own machine. `auto` never picks it.
    Rx9070xt,
}

impl GpuId {
    /// Whether `auto` may recommend this card for a company deployment.
    pub const fn server_grade(self) -> bool {
        !matches!(self, Self::Rx9070xt)
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Gpu {
    pub id: GpuId,
    pub label: &'static str,
    pub vram_gb: f64,
    pub bandwidth_gb_s: f64,
    /// Dense 16-bit throughput, approximate datasheet value.
    pub dense_tflops: f64,
    pub price_usd: f64,
    pub watts: f64,
}

pub const GPUS: [Gpu; 6] = [
    gpu(
        GpuId::L4,
        "NVIDIA L4 24 GB",
        24.0,
        300.0,
        120.0,
        2_800.0,
        72.0,
    ),
    gpu(
        GpuId::L40s,
        "NVIDIA L40S 48 GB",
        48.0,
        864.0,
        360.0,
        9_000.0,
        350.0,
    ),
    gpu(
        GpuId::A100,
        "NVIDIA A100 80 GB",
        80.0,
        2_000.0,
        310.0,
        16_000.0,
        400.0,
    ),
    gpu(
        GpuId::H100,
        "NVIDIA H100 80 GB",
        80.0,
        3_350.0,
        990.0,
        30_000.0,
        700.0,
    ),
    gpu(
        GpuId::H200,
        "NVIDIA H200 141 GB",
        141.0,
        4_800.0,
        990.0,
        36_000.0,
        700.0,
    ),
    // Public specification (16 GB, 640 GB/s, 304 W, $599 list; non-sparse AI
    // FP16), taken from a secondary source. Check AMD's page before relying on it.
    gpu(
        GpuId::Rx9070xt,
        "AMD RX 9070 XT 16 GB",
        16.0,
        640.0,
        195.0,
        600.0,
        304.0,
    ),
];

const fn gpu(
    id: GpuId,
    label: &'static str,
    vram_gb: f64,
    bandwidth_gb_s: f64,
    dense_tflops: f64,
    price_usd: f64,
    watts: f64,
) -> Gpu {
    Gpu {
        id,
        label,
        vram_gb,
        bandwidth_gb_s,
        dense_tflops,
        price_usd,
        watts,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum ApiTierId {
    /// The tier assumed comparable to the chosen model size.
    #[default]
    Auto,
    Small,
    Mid,
    Frontier,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ApiTier {
    pub id: ApiTierId,
    pub label: &'static str,
    pub input_usd_per_m: f64,
    pub output_usd_per_m: f64,
    pub ttft_s: f64,
    pub tokens_per_s: f64,
    pub tpm_limit: f64,
}

pub const API_TIERS: [ApiTier; 3] = [
    ApiTier {
        id: ApiTierId::Small,
        label: "Small hosted model",
        input_usd_per_m: 0.15,
        output_usd_per_m: 0.60,
        ttft_s: 0.4,
        tokens_per_s: 120.0,
        tpm_limit: 4_000_000.0,
    },
    ApiTier {
        id: ApiTierId::Mid,
        label: "Mid-size hosted model",
        input_usd_per_m: 1.0,
        output_usd_per_m: 4.0,
        ttft_s: 0.6,
        tokens_per_s: 80.0,
        tpm_limit: 2_000_000.0,
    },
    ApiTier {
        id: ApiTierId::Frontier,
        label: "Frontier hosted model",
        input_usd_per_m: 3.0,
        output_usd_per_m: 15.0,
        ttft_s: 1.0,
        tokens_per_s: 60.0,
        tpm_limit: 1_000_000.0,
    },
];

/// Quality parity between an open-weight size and a hosted tier is an assumption.
pub fn api_tier(choice: ApiTierId, model: ModelId) -> ApiTier {
    match choice {
        ApiTierId::Small => API_TIERS[0],
        ApiTierId::Mid => API_TIERS[1],
        ApiTierId::Frontier => API_TIERS[2],
        ApiTierId::Auto => match model {
            ModelId::Llm4b | ModelId::Llm8b => API_TIERS[0],
            ModelId::Llm32b | ModelId::Llm70b => API_TIERS[1],
        },
    }
}
