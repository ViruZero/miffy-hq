#[derive(Debug, Clone)]
pub struct GpuMetrics {
    pub name: String,
    pub vram_used_mb: u64,
    pub vram_total_mb: u64,
    pub is_amd: bool,
}

impl Default for GpuMetrics {
    fn default() -> Self {
        Self {
            name: "GPU N/A".to_string(),
            vram_used_mb: 0,
            vram_total_mb: 0,
            is_amd: false,
        }
    }
}

#[cfg(windows)]
pub fn query_amd_gpu() -> GpuMetrics {
    use windows::core::ComInterface;
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter3, IDXGIFactory1, DXGI_ADAPTER_DESC1,
        DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
        DXGI_QUERY_VIDEO_MEMORY_INFO,
    };

    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return GpuMetrics::default();
    };

    let mut best: Option<GpuMetrics> = None;

    for idx in 0..16u32 {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(idx) }) else {
            break;
        };
        let mut desc = DXGI_ADAPTER_DESC1::default();
        if unsafe { adapter.GetDesc1(&mut desc) }.is_err() {
            continue;
        }
        if (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0 {
            continue;
        }

        let end = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..end]).trim().to_string();
        let lower = name.to_lowercase();
        let is_amd = lower.contains("amd") || lower.contains("radeon");

        let mut mem_info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        if let Ok(adapter3) = adapter.cast::<IDXGIAdapter3>() {
            let _ = unsafe {
                adapter3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut mem_info)
            };
        }

        let total_mb = (desc.DedicatedVideoMemory as u64) / (1024 * 1024);
        let used_mb = mem_info.CurrentUsage / (1024 * 1024);

        let candidate = GpuMetrics {
            name,
            vram_used_mb: used_mb,
            vram_total_mb: total_mb,
            is_amd,
        };

        let replace = match &best {
            None => true,
            Some(prev) => {
                (candidate.is_amd && !prev.is_amd)
                    || (candidate.is_amd == prev.is_amd && candidate.vram_total_mb > prev.vram_total_mb)
            }
        };
        if replace {
            best = Some(candidate);
        }
    }

    best.unwrap_or_default()
}

#[cfg(not(windows))]
pub fn query_amd_gpu() -> GpuMetrics {
    GpuMetrics::default()
}
