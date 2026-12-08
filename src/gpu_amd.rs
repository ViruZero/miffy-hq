use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct GpuMetrics {
    pub name: String,
    pub gpu_util_pct: f32,
    pub vram_used_mb: u64,
    pub vram_total_mb: u64,
    pub is_amd: bool,
}

impl Default for GpuMetrics {
    fn default() -> Self {
        Self {
            name: "GPU N/A".to_string(),
            gpu_util_pct: 0.0,
            vram_used_mb: 0,
            vram_total_mb: 0,
            is_amd: false,
        }
    }
}

#[cfg(windows)]
mod pdh_ffi {
    use std::ffi::c_void;

    pub const ERROR_SUCCESS: u32 = 0;
    pub const PDH_MORE_DATA: u32 = 0x8000_07D2;
    pub const PDH_FMT_DOUBLE: u32 = 0x0000_0200;

    #[repr(C)]
    pub struct PdhFmtCounterValue {
        pub c_status: u32,
        pub double_value: f64,
    }

    #[repr(C)]
    pub struct PdhFmtCounterValueItemW {
        pub sz_name: *mut u16,
        pub fmt_value: PdhFmtCounterValue,
    }

    #[link(name = "pdh")]
    extern "system" {
        pub fn PdhOpenQueryW(
            sz_data_source: *const u16,
            dw_user_data: usize,
            ph_query: *mut *mut c_void,
        ) -> u32;
        pub fn PdhAddEnglishCounterW(
            h_query: *mut c_void,
            sz_full_counter_path: *const u16,
            dw_user_data: usize,
            ph_counter: *mut *mut c_void,
        ) -> u32;
        pub fn PdhCollectQueryData(h_query: *mut c_void) -> u32;
        pub fn PdhGetFormattedCounterArrayW(
            h_counter: *mut c_void,
            dw_format: u32,
            lpdw_buffer_size: *mut u32,
            lpdw_item_count: *mut u32,
            item_buffer: *mut PdhFmtCounterValueItemW,
        ) -> u32;
        pub fn PdhCloseQuery(h_query: *mut c_void) -> u32;
    }

    pub fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub unsafe fn read_counter_array(counter: *mut c_void) -> Vec<(String, f64)> {
        if counter.is_null() {
            return Vec::new();
        }
        let mut buf_bytes: u32 = 0;
        let mut item_count: u32 = 0;
        let status = PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buf_bytes,
            &mut item_count,
            std::ptr::null_mut(),
        );
        if status != PDH_MORE_DATA || buf_bytes == 0 {
            return Vec::new();
        }

        // Allocate 8-byte aligned buffer for PdhFmtCounterValueItemW
        let words = (buf_bytes as usize).div_ceil(8);
        let mut aligned = vec![0u64; words];
        let mut out_bytes = (words * 8) as u32;
        let mut out_count: u32 = 0;

        let status = PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut out_bytes,
            &mut out_count,
            aligned.as_mut_ptr() as *mut PdhFmtCounterValueItemW,
        );
        if status != ERROR_SUCCESS || out_count == 0 {
            return Vec::new();
        }

        let slice = std::slice::from_raw_parts(
            aligned.as_ptr() as *const PdhFmtCounterValueItemW,
            out_count as usize,
        );

        let mut results = Vec::with_capacity(slice.len());
        for item in slice {
            let valid = item.fmt_value.c_status == 0 || item.fmt_value.c_status == 1;
            if !valid || item.sz_name.is_null() {
                continue;
            }
            let mut len = 0usize;
            while *item.sz_name.add(len) != 0 {
                len += 1;
            }
            let name = String::from_utf16_lossy(std::slice::from_raw_parts(item.sz_name, len));
            results.push((name, item.fmt_value.double_value));
        }
        results
    }
}

pub struct AmdGpuSampler {
    name: String,
    vram_total_mb: u64,
    is_amd: bool,
    luid_tag: String,
    #[cfg(windows)]
    query: *mut std::ffi::c_void,
    #[cfg(windows)]
    vram_counter: *mut std::ffi::c_void,
    #[cfg(windows)]
    util_counter: *mut std::ffi::c_void,
}

impl AmdGpuSampler {
    #[cfg(windows)]
    pub fn new() -> Self {
        let (name, vram_total_mb, is_amd, luid_tag) = detect_primary_adapter();
        let mut query = std::ptr::null_mut();
        let mut vram_counter = std::ptr::null_mut();
        let mut util_counter = std::ptr::null_mut();

        unsafe {
            if pdh_ffi::PdhOpenQueryW(std::ptr::null(), 0, &mut query) == pdh_ffi::ERROR_SUCCESS {
                let vram_path = pdh_ffi::to_wide(r"\GPU Adapter Memory(*)\Dedicated Usage");
                let _ = pdh_ffi::PdhAddEnglishCounterW(
                    query,
                    vram_path.as_ptr(),
                    0,
                    &mut vram_counter,
                );
                let util_path = pdh_ffi::to_wide(r"\GPU Engine(*)\Utilization Percentage");
                let _ = pdh_ffi::PdhAddEnglishCounterW(
                    query,
                    util_path.as_ptr(),
                    0,
                    &mut util_counter,
                );
                // Baseline sample required before rate counters report values
                let _ = pdh_ffi::PdhCollectQueryData(query);
            }
        }

        Self {
            name,
            vram_total_mb,
            is_amd,
            luid_tag,
            query,
            vram_counter,
            util_counter,
        }
    }

    #[cfg(not(windows))]
    pub fn new() -> Self {
        Self {
            name: "GPU N/A".to_string(),
            vram_total_mb: 0,
            is_amd: false,
            luid_tag: String::new(),
        }
    }

    #[cfg(windows)]
    pub fn sample(&mut self) -> GpuMetrics {
        let mut vram_used_mb = 0u64;
        let mut gpu_util_pct = 0.0f32;

        if !self.query.is_null() {
            unsafe {
                if pdh_ffi::PdhCollectQueryData(self.query) == pdh_ffi::ERROR_SUCCESS {
                    let vram_items = pdh_ffi::read_counter_array(self.vram_counter);
                    vram_used_mb = aggregate_vram_mb(&vram_items, &self.luid_tag);

                    let util_items = pdh_ffi::read_counter_array(self.util_counter);
                    gpu_util_pct = aggregate_gpu_engines(&util_items, &self.luid_tag);
                }
            }
        }

        GpuMetrics {
            name: self.name.clone(),
            gpu_util_pct,
            vram_used_mb,
            vram_total_mb: self.vram_total_mb,
            is_amd: self.is_amd,
        }
    }

    #[cfg(not(windows))]
    pub fn sample(&mut self) -> GpuMetrics {
        GpuMetrics::default()
    }
}

#[cfg(windows)]
impl Drop for AmdGpuSampler {
    fn drop(&mut self) {
        if !self.query.is_null() {
            unsafe {
                let _ = pdh_ffi::PdhCloseQuery(self.query);
            }
        }
    }
}

pub fn aggregate_vram_mb(items: &[(String, f64)], luid_tag: &str) -> u64 {
    let needle = luid_tag.to_lowercase();
    let matched: Vec<f64> = if !needle.is_empty() {
        items
            .iter()
            .filter(|(n, _)| n.to_lowercase().contains(&needle))
            .map(|(_, v)| *v)
            .collect()
    } else {
        Vec::new()
    };

    let bytes: f64 = if !matched.is_empty() {
        matched.into_iter().sum()
    } else {
        items
            .iter()
            .map(|(_, v)| *v)
            .fold(0.0f64, |acc, v| acc.max(v))
    };

    (bytes.max(0.0) / (1024.0 * 1024.0)).round() as u64
}

pub fn aggregate_gpu_engines(items: &[(String, f64)], luid_tag: &str) -> f32 {
    let needle = luid_tag.to_lowercase();
    let has_luid_match = !needle.is_empty()
        && items
            .iter()
            .any(|(n, _)| n.to_lowercase().contains(&needle));

    let mut per_engine: HashMap<String, f64> = HashMap::new();
    for (name, val) in items {
        let lower = name.to_lowercase();
        if has_luid_match && !lower.contains(&needle) {
            continue;
        }
        let engine_key = match lower.find("eng_") {
            Some(pos) => lower[pos..].to_string(),
            None => lower,
        };
        *per_engine.entry(engine_key).or_insert(0.0) += val.max(0.0);
    }

    per_engine
        .values()
        .copied()
        .fold(0.0f64, |acc, v| acc.max(v))
        .clamp(0.0, 100.0) as f32
}

#[cfg(windows)]
fn detect_primary_adapter() -> (String, u64, bool, String) {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE,
    };

    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return ("GPU N/A".to_string(), 0, false, String::new());
    };

    let mut best: Option<(String, u64, bool, String)> = None;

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
        let name = String::from_utf16_lossy(&desc.Description[..end])
            .trim()
            .to_string();
        let lower = name.to_lowercase();
        let is_amd = lower.contains("amd") || lower.contains("radeon");
        let total_mb = (desc.DedicatedVideoMemory as u64) / (1024 * 1024);
        let luid_tag = format!(
            "luid_0x{:08x}_0x{:08x}",
            desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart
        );

        let replace = match &best {
            None => true,
            Some((_, prev_mb, prev_amd, _)) => {
                (is_amd && !prev_amd) || (is_amd == *prev_amd && total_mb > *prev_mb)
            }
        };
        if replace {
            best = Some((name, total_mb, is_amd, luid_tag));
        }
    }

    best.unwrap_or_else(|| ("GPU N/A".to_string(), 0, false, String::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_aggregate_gpu_engines_matches_task_manager() {
        let samples = vec![
            (
                "pid_100_luid_0x00000000_0x00012345_phys_0_eng_0_engtype_3D".to_string(),
                22.5,
            ),
            (
                "pid_200_luid_0x00000000_0x00012345_phys_0_eng_0_engtype_3D".to_string(),
                18.0,
            ),
            (
                "pid_300_luid_0x00000000_0x00012345_phys_0_eng_1_engtype_Copy".to_string(),
                12.0,
            ),
        ];
        let pct = aggregate_gpu_engines(&samples, "luid_0x00000000_0x00012345");
        assert!((pct - 40.5).abs() < 0.01);
    }

    #[test]
    fn test_aggregate_vram_mb_filters_by_luid() {
        let samples = vec![
            ("luid_0x00000000_0x00012345_phys_0".to_string(), 2048.0 * 1024.0 * 1024.0),
            ("luid_0x00000000_0x00099999_phys_0".to_string(), 512.0 * 1024.0 * 1024.0),
        ];
        assert_eq!(aggregate_vram_mb(&samples, "luid_0x00000000_0x00012345"), 2048);
    }
}
