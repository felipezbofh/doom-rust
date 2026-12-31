//! GPU adapter detection, tier classification, and Raspberry Pi / low-tier guardrails.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RendererMode {
    /// Mode A — GPU-Accelerated Software/Palette Pipeline (Purist).
    ModeA,
    /// Mode B — GPU Hardware Rasterizer / Hybrid (Modern).
    ModeB,
}

impl RendererMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::ModeA => Self::ModeB,
            Self::ModeB => Self::ModeA,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ModeA => "Mode A (GPU Palette)",
            Self::ModeB => "Mode B (GPU 3D)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PresentFilter {
    Nearest,
    SharpBilinear,
    RetroCrt,
}

impl PresentFilter {
    pub fn next(self) -> Self {
        match self {
            Self::Nearest => Self::SharpBilinear,
            Self::SharpBilinear => Self::RetroCrt,
            Self::RetroCrt => Self::Nearest,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Nearest => "Nearest",
            Self::SharpBilinear => "Sharp Bilinear",
            Self::RetroCrt => "Retro CRT",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GpuTier {
    High,
    Medium,
    Low,
}

impl GpuTier {
    pub fn label(self) -> &'static str {
        match self {
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Low => "Low (Pi/Guardrail)",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AdapterProfile {
    pub name: String,
    pub backend: String,
    pub device_type: String,
    pub tier: GpuTier,
    pub max_texture_dim: u32,
    pub default_internal_res: (u32, u32),
    pub enable_bloom: bool,
    pub supports_compute: bool,
}

impl AdapterProfile {
    pub fn classify(adapter: &wgpu::Adapter) -> Self {
        let info = adapter.get_info();
        let limits = adapter.limits();
        let name_lower = info.name.to_ascii_lowercase();
        let is_pi_or_vc = name_lower.contains("v3d")
            || name_lower.contains("videocore")
            || name_lower.contains("broadcom")
            || name_lower.contains("llvmpipe")
            || name_lower.contains("swiftshader");

        let tier = if is_pi_or_vc || info.device_type == wgpu::DeviceType::Cpu {
            GpuTier::Low
        } else if info.device_type == wgpu::DeviceType::DiscreteGpu
            || name_lower.contains("apple")
        {
            GpuTier::High
        } else {
            GpuTier::Medium
        };

        let (default_internal_res, enable_bloom) = match tier {
            GpuTier::High => ((640, 400), true),
            GpuTier::Medium => ((640, 400), false),
            GpuTier::Low => ((320, 200), false),
        };

        let supports_compute = info.backend != wgpu::Backend::Gl
            || limits.max_compute_workgroups_per_dimension >= 64;

        Self {
            name: info.name,
            backend: format!("{:?}", info.backend),
            device_type: format!("{:?}", info.device_type),
            tier,
            max_texture_dim: limits.max_texture_dimension_2d.min(4096),
            default_internal_res,
            enable_bloom,
            supports_compute,
        }
    }
}
