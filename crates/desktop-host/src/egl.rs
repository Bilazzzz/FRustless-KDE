//! Don't map the proprietary NVIDIA compiler in Qt and every Qt WebEngine process
//! just because the distribution preinstalls both GLVND vendor packages.

use std::path::{Path, PathBuf};
use std::{env, fs};

const VENDORS: &str = "__EGL_VENDOR_LIBRARY_FILENAMES";

/// Automatic THP can back a sparse Qt WebEngine allocation with a 2 MiB page.
/// Respect a stricter inherited policy. Since Linux 6.18 the kernel can keep
/// explicit MADV_HUGEPAGE requests; older kernels ignore this optional hint.
/// No system-wide settings are written.
fn prefer_small_pages() {
    const EXCEPT_ADVISED: libc::c_ulong = 1 << 1;
    // SAFETY: both prctl operations take integer arguments only.
    unsafe {
        if libc::prctl(
            libc::PR_GET_THP_DISABLE,
            0 as libc::c_ulong,
            0 as libc::c_ulong,
            0 as libc::c_ulong,
            0 as libc::c_ulong,
        ) == 0
        {
            libc::prctl(
                libc::PR_SET_THP_DISABLE,
                1 as libc::c_ulong,
                EXCEPT_ADVISED,
                0 as libc::c_ulong,
                0 as libc::c_ulong,
            );
        }
    }
}

/// Avoid excessive transparent huge pages for Qt WebEngine and its children.
///
/// # Safety
/// The same process-entry restriction as [`prepare_egl_process`] applies.
pub unsafe fn prepare_browser_process() {
    prefer_small_pages();
    // SAFETY: required by the caller's contract.
    unsafe { prepare_egl_process() };
}

/// Restrict EGL probing only for a
/// single Mesa GPU with the stock Mesa + NVIDIA manifest pair.
/// PCI enumeration catches a second GPU even if it has no active DRM node.
/// Fail open to GLVND on hybrids, user overrides and incomplete sysfs. Does
/// not change Vulkan adapter selection or set anything in the desktop session.
///
/// # Safety
/// Must run at process entry, before any other threads can read the environment.
pub unsafe fn prepare_egl_process() {
    if [
        VENDORS,
        "__EGL_VENDOR_LIBRARY_DIRS",
        "__NV_PRIME_RENDER_OFFLOAD",
        "__NV_PRIME_RENDER_OFFLOAD_PROVIDER",
        "DRI_PRIME",
    ]
    .iter()
    .any(|key| env::var_os(key).is_some())
        || Path::new("/dev/nvidia0").try_exists().unwrap_or(true)
        || Path::new("/etc/glvnd/egl_vendor.d")
            .try_exists()
            .unwrap_or(true)
    {
        return;
    }
    if let Some(mesa) = single_mesa_manifest(
        Path::new("/usr/share/glvnd/egl_vendor.d"),
        Path::new("/sys"),
    ) {
        // SAFETY: required by this function's contract.
        unsafe { env::set_var(VENDORS, mesa) };
    }
}

fn single_mesa_manifest(dir: &Path, sys: &Path) -> Option<PathBuf> {
    let mesa = dir.join("50_mesa.json");
    if !mesa.is_file()
        || !dir.join("10_nvidia.json").is_file()
        || fs::read_dir(dir).ok()?.count() != 2
    {
        return None;
    }
    single_mesa_gpu(sys).then_some(mesa)
}

/// mpv's high-performance decoder list probes CUDA *before* VA-API. A
/// discrete Radeon can be the only GPU, even with NVIDIA userspace installed.
/// Never infer this from a missing driver, only from a complete PCI/DRM match.
#[must_use]
pub fn only_mesa_video_device() -> bool {
    [
        "DRI_PRIME",
        "__NV_PRIME_RENDER_OFFLOAD",
        "__NV_PRIME_RENDER_OFFLOAD_PROVIDER",
        "LIBVA_DRIVERS_PATH",
        "LIBVA_DRIVER_NAME",
        "VDPAU_DRIVER",
        "CUDA_VISIBLE_DEVICES",
        "NVIDIA_VISIBLE_DEVICES",
    ]
    .iter()
    .all(|key| env::var_os(key).is_none())
        && !Path::new("/dev/nvidia0").try_exists().unwrap_or(true)
        && single_mesa_gpu(Path::new("/sys"))
}

fn single_mesa_gpu(sys: &Path) -> bool {
    probe_single_mesa_gpu(sys).unwrap_or(false)
}

fn probe_single_mesa_gpu(sys: &Path) -> Option<bool> {
    let mut gpu = None;
    for entry in fs::read_dir(sys.join("class/drm")).ok()? {
        let entry = entry.ok()?;
        if entry.file_name().to_str()?.starts_with("renderD") {
            if gpu.is_some() {
                return None;
            }
            gpu = Some(entry.path().join("device").canonicalize().ok()?);
        }
    }
    let gpu = gpu?;
    let vendor = fs::read_to_string(gpu.join("vendor")).ok()?;
    if !matches!(vendor.trim(), "0x1002" | "0x8086") {
        return None;
    }
    let mut found = false;
    for entry in fs::read_dir(sys.join("bus/pci/devices")).ok()? {
        let dev = entry.ok()?.path();
        let class = fs::read_to_string(dev.join("class")).ok()?;
        if class.starts_with("0x03") {
            if found || dev.canonicalize().ok()? != gpu {
                return None;
            }
            found = true;
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_one_mesa_gpu_with_standard_manifests() {
        let sys = env::temp_dir().join(format!("frustless-egl-{}", std::process::id()));
        fs::create_dir(&sys).unwrap();
        let dir = sys.join("vendors");
        let pci = sys.join("bus/pci/devices");
        let gpu = pci.join("primary");
        let node = sys.join("class/drm/renderD128");
        for d in [&dir, &gpu, &node] {
            fs::create_dir_all(d).unwrap();
        }
        std::os::unix::fs::symlink(&gpu, node.join("device")).unwrap();
        fs::write(gpu.join("class"), "0x030000\n").unwrap();
        let probe = || single_mesa_manifest(&dir, &sys);
        let mesa = dir.join("50_mesa.json");
        fs::write(&mesa, "{}").unwrap();
        assert_eq!(probe(), None);
        fs::write(dir.join("10_nvidia.json"), "{}").unwrap();
        assert_eq!(probe(), None);
        for (vendor, eligible) in [("0x10de", false), ("0x8086", true), ("0x1002", true)] {
            fs::write(gpu.join("vendor"), vendor).unwrap();
            assert_eq!(probe(), eligible.then(|| mesa.clone()));
            assert_eq!(single_mesa_gpu(&sys), eligible);
        }
        let other = pci.join("other");
        fs::create_dir(&other).unwrap();
        assert!(!single_mesa_gpu(&sys));
        assert_eq!(probe(), None);
        fs::write(other.join("class"), "0x030200").unwrap();
        assert!(!single_mesa_gpu(&sys));
        assert_eq!(probe(), None);
        fs::write(other.join("class"), "0x040300").unwrap();
        assert_eq!(probe(), Some(mesa));
        fs::write(dir.join("30_custom.json"), "{}").unwrap();
        assert_eq!(probe(), None);
        fs::remove_dir_all(sys).unwrap();
    }
}
