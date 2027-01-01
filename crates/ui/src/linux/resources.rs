//! Per-wallpaper accounting. Owned by the open manager window, never the tray or a worker.
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::worker::memory_kib;

#[derive(Clone, Copy, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Resources {
    #[serde(flatten)]
    workers: Reading,
    total: Reading,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Reading {
    processes: usize,
    decoder_pct: Option<f64>,
    pub cpu_pct: Option<f64>,
    pub gpu_pct: Option<f64>,
    pub ram_mib: Option<f64>,
    pub vram_mib: Option<f64>,
}

#[derive(Default)]
pub(crate) struct Sampler {
    previous: Option<(Instant, Snapshot)>,
    reading: Option<Resources>,
    roots: Vec<u32>,
}

impl Sampler {
    pub fn reset(&mut self) {
        self.previous = None;
        self.reading = None;
        self.roots.clear();
    }

    pub fn cached(&self, roots: impl Iterator<Item = u32>) -> Option<Resources> {
        self.reading
            .filter(|_| roots.eq(self.roots.iter().copied()))
    }

    /// Piggyback on the status push. Streams request status twice as often as we need.
    pub fn refresh(&mut self, roots: impl Iterator<Item = u32>) {
        let roots: Vec<_> = roots.collect();
        if roots != self.roots {
            self.reset();
            self.roots = roots;
        }
        let now = Instant::now();
        if self.roots.is_empty()
            || self
                .previous
                .as_ref()
                .is_some_and(|(at, _)| now.duration_since(*at) < Duration::from_secs(2))
        {
            return;
        }
        let counters = Snapshot::read(&self.roots);
        let previous = self
            .previous
            .as_ref()
            .map(|(at, last)| (now.duration_since(*at), last));
        let reading = Resources {
            workers: counters
                .workers
                .resources(previous.map(|(dt, old)| (dt, &old.workers))),
            total: counters
                .total
                .resources(previous.map(|(dt, old)| (dt, &old.total))),
        };
        // Off by default. No timer, PID list, paths or counter reads beyond the
        // visible manager's normal sample. Only aggregate numbers reach stderr.
        static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *TRACE.get_or_init(|| {
            std::env::var_os("FRAME_TRACE_RESOURCES").as_deref() == Some(std::ffi::OsStr::new("1"))
        }) && let Ok(json) = serde_json::to_string(&reading)
        {
            eprintln!("resource_sample_us={} {json}", now.elapsed().as_micros());
        }
        self.reading = Some(reading);
        self.previous = Some((now, counters));
    }
}

// Use start time as well as PID: children (e.g. a web process) can be replaced.
fn cpu_ticks(stat: &str) -> Option<(u64, u64)> {
    let mut fields = stat.rsplit_once(')')?.1.split_ascii_whitespace();
    let user = fields.nth(11)?.parse::<u64>().ok()?;
    let system = fields.next()?.parse().ok()?;
    let start = fields.nth(6)?.parse().ok()?;
    Some((start, user.checked_add(system)?))
}

// Same USER_HZ as /proc/<pid>/stat. Include idle and all online CPUs, even
// with a restricted affinity mask. guest and guest_nice are already in user/nice.
fn total_cpu_ticks(mut stat: impl BufRead) -> Option<u64> {
    let mut line = String::new();
    stat.read_line(&mut line).ok()?;
    let mut fields = line.split_ascii_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    (0..8).try_fold(0_u64, |sum, _| {
        sum.checked_add(fields.next()?.parse().ok()?)
    })
}

/// Only look below our workers. A Qt WebEngine helper may be spawned by a non-leader thread.
fn descendants(roots: &[u32]) -> Vec<u32> {
    let mut pids = Vec::new();
    for &pid in roots {
        if !pids.contains(&pid) {
            pids.push(pid);
        }
    }
    collect_children(&mut pids, 0);
    pids
}

fn collect_children(pids: &mut Vec<u32>, mut next: usize) {
    while let Some(&pid) = pids.get(next) {
        next += 1;
        let Ok(tasks) = fs::read_dir(format!("/proc/{pid}/task")) else {
            continue;
        };
        for task in tasks.flatten() {
            if let Ok(children) = fs::read_to_string(task.path().join("children")) {
                for child in children
                    .split_ascii_whitespace()
                    .filter_map(|s| s.parse().ok())
                {
                    if !pids.contains(&child) {
                        pids.push(child);
                    }
                }
            }
        }
    }
}

struct Snapshot {
    workers: Counters,
    total: Counters,
}

impl Snapshot {
    fn read(roots: &[u32]) -> Self {
        // Walk once, including workers not parented directly by this manager.
        // Worker descendants are queued first; subsequent walks stop at seen PIDs.
        let mut pids = descendants(roots);
        let boundary = pids.len();
        let workers = Counters::read(&pids);
        let mut total = workers.clone();
        let manager = std::process::id();
        if !pids.contains(&manager) {
            pids.push(manager);
            collect_children(&mut pids, boundary);
            total.add_processes(&pids[boundary..]);
        }
        Self { workers, total }
    }
}

#[derive(Clone, Default)]
struct Counters {
    total_ticks: Option<u64>,
    ticks: BTreeMap<(u32, u64), u64>,
    ram_kib: Option<u64>,
    // Duplicated descriptors (also inherited via fork) name a single DRM client.
    clients: BTreeMap<(String, u64), Client>,
}

#[derive(Clone, Default)]
struct Client {
    decoder_ns: Option<u64>,
    gfx_ns: Option<u64>,
    resident_bytes: Option<u64>,
}

fn resident_bytes(value: &str) -> Option<u64> {
    let mut fields = value.split_ascii_whitespace();
    let n = fields.next()?.parse::<u64>().ok()?;
    n.checked_mul(match fields.next() {
        None | Some("B") => 1,
        Some("KiB") => 1024,
        Some("MiB") => 1024 * 1024,
        _ => return None,
    })
}

impl Counters {
    fn read(roots: &[u32]) -> Self {
        let mut out = Self {
            total_ticks: fs::File::open("/proc/stat")
                .ok()
                .and_then(|f| total_cpu_ticks(BufReader::new(f))),
            ..Self::default()
        };
        out.add_processes(roots);
        out
    }

    fn add_processes(&mut self, pids: &[u32]) {
        for &pid in pids {
            let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            if let Some((start, ticks)) = cpu_ticks(&stat) {
                self.ticks.insert((pid, start), ticks);
            }
            if let Some(kib) = memory_kib(pid) {
                *self.ram_kib.get_or_insert(0) += kib;
            }
            let proc = std::path::PathBuf::from(format!("/proc/{pid}"));
            let Ok(fds) = fs::read_dir(proc.join("fd")) else {
                continue;
            };
            for fd in fds.flatten() {
                if fs::read_link(fd.path()).is_ok_and(|p| p.starts_with("/dev/dri"))
                    && let Ok(info) = fs::read_to_string(proc.join("fdinfo").join(fd.file_name()))
                {
                    self.add_client(&info);
                }
            }
        }
    }

    fn add_client(&mut self, info: &str) {
        let mut id = None;
        let mut device = "";
        let mut client = Client::default();
        for (key, value) in info.lines().filter_map(|line| line.split_once(':')) {
            let value = value.trim();
            match key {
                "drm-client-id" => id = value.parse().ok(),
                "drm-pdev" => device = value,
                "drm-engine-gfx" | "drm-engine-render" | "drm-engine-3d" => {
                    client.gfx_ns = value
                        .strip_suffix("ns")
                        .and_then(|s| s.trim_end().parse().ok());
                }
                "drm-engine-dec" => {
                    client.decoder_ns = value
                        .strip_suffix("ns")
                        .and_then(|s| s.trim_end().parse().ok());
                }
                "drm-resident-vram" | "drm-resident-local0" => {
                    client.resident_bytes = resident_bytes(value)
                }
                _ => (),
            }
        }
        if let Some(id) = id {
            self.clients.insert((device.to_owned(), id), client);
        }
    }

    fn resources(&self, previous: Option<(Duration, &Self)>) -> Reading {
        let mut out = Reading {
            processes: self.ticks.len(),
            ram_mib: self.ram_kib.map(|kb| kb as f64 / 1024.),
            vram_mib: self
                .clients
                .values()
                .filter_map(|c| c.resident_bytes)
                .reduce(u64::saturating_add)
                .map(|b| b as f64 / 1048576.),
            ..Reading::default()
        };
        if let Some((elapsed, old)) = previous.filter(|(d, _)| !d.is_zero()) {
            // Don't report a fake zero on the first observation or a counter reset.
            let per_sec = 100. / elapsed.as_secs_f64();
            out.cpu_pct = self
                .ticks
                .iter()
                .filter_map(|(key, &n)| n.checked_sub(*old.ticks.get(key)?))
                .reduce(u64::saturating_add)
                .and_then(|delta| {
                    let capacity = self.total_ticks?.checked_sub(old.total_ticks?)?;
                    (capacity != 0).then(|| 100. * delta.min(capacity) as f64 / capacity as f64)
                });
            let utilization = |engine: fn(&Client) -> Option<u64>| {
                self.clients
                    .iter()
                    .filter_map(|(key, c)| engine(c)?.checked_sub(engine(old.clients.get(key)?)?))
                    .reduce(u64::saturating_add)
                    .map(|delta| per_sec * delta as f64 / 1e9)
            };
            out.gpu_pct = utilization(|c| c.gfx_ns);
            out.decoder_pct = utilization(|c| c.decoder_ns);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deltas_ignore_reused_pids_and_duplicate_clients() {
        assert_eq!(
            cpu_ticks("1 (a b) c) S 3 4 5 6 7 8 9 10 11 12 23 7 0 0 20 0 1 0 12345 0"),
            Some((12345, 30))
        );
        let mut old = Counters {
            total_ticks: Some(1000),
            ..Counters::default()
        };
        old.ticks.insert((1, 1), 10);
        old.ticks.insert((2, 4), 10);
        old.add_client("drm-client-id: 1\ndrm-engine-gfx: 123 ns\ndrm-engine-dec: 0 ns");
        let mut new = Counters {
            total_ticks: Some(3400),
            ..Counters::default()
        };
        new.ticks.insert((1, 1), 10 + 60);
        new.ticks.insert((2, 5), 300);
        for _ in 0..2 {
            new.add_client("drm-client-id: 1\ndrm-engine-gfx: 500000123 ns\ndrm-engine-dec: 250000000 ns\ndrm-resident-vram: 1024 KiB");
        }
        new.add_client("drm-client-id: 1\ndrm-pdev: 0000:02:00.0\ndrm-resident-local0: 2097152");
        let delta = new.resources(Some((Duration::from_secs(2), &old)));
        assert_eq!(delta.cpu_pct, Some(2.5));
        assert_eq!(delta.gpu_pct, Some(25.));
        assert_eq!(delta.decoder_pct, Some(12.5));
        assert_eq!(delta.vram_mib, Some(3.));
        assert!(old.resources(None).vram_mib.is_none());
        assert!(
            old.resources(Some((Duration::from_secs(1), &new)))
                .gpu_pct
                .is_none()
        );
    }

    #[test]
    fn aggregate_includes_idle_but_not_guest_twice() {
        let stat = "cpu  100 20 30 800 10 5 15 20 80 5\ncpu0 100 20 30 300 0 0 0 0 0 0\n";
        assert_eq!(total_cpu_ticks(stat.as_bytes()), Some(1000));
        for bad in [
            "",
            "cpu0 1 2 3 4 5 6 7 8",
            "cpu 1 2 3",
            "cpu 1 2 3 4 5 6 ? 8",
        ] {
            assert_eq!(total_cpu_ticks(bad.as_bytes()), None);
        }
    }

    #[test]
    fn cpu_needs_a_valid_capacity_delta_and_sums_workers() {
        let old = Counters {
            total_ticks: Some(100),
            ticks: [((1, 1), 10), ((2, 2), 20)].into(),
            ..Counters::default()
        };
        let mut new = Counters {
            ticks: [((1, 1), 30), ((2, 2), 60)].into(),
            ..Counters::default()
        };
        let previous = Some((Duration::from_secs(2), &old));
        for total in [None, Some(99), Some(100)] {
            new.total_ticks = total;
            assert_eq!(new.resources(previous).cpu_pct, None);
        }
        new.total_ticks = Some(2500);
        assert_eq!(new.resources(previous).cpu_pct, Some(2.5));
        new.total_ticks = Some(159);
        assert_eq!(new.resources(previous).cpu_pct, Some(100.));
    }

    #[test]
    fn samples_child_once_and_forgets_baseline_on_hide() {
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let roots = [child.id()];
        let mut sampler = Sampler::default();
        sampler.refresh(roots.into_iter());
        let at = sampler.previous.as_ref().unwrap().0;
        sampler.refresh(roots.into_iter());
        let first = sampler.cached(roots.into_iter()).unwrap();
        assert_eq!(at, sampler.previous.as_ref().unwrap().0);
        assert_eq!(first.workers.processes, 1);
        assert!(first.total.processes >= 2);
        assert!(first.total.ram_mib > first.workers.ram_mib);
        assert_eq!(descendants(&[child.id(), child.id()]), vec![child.id()]);
        let first = first.workers;
        assert!(first.ram_mib.is_some() && first.cpu_pct.is_none() && first.gpu_pct.is_none());
        assert!(sampler.cached([123, 456].into_iter()).is_none());
        sampler.reset();
        assert!(sampler.cached(roots.into_iter()).is_none() && sampler.previous.is_none());
        let _ = child.kill();
        child.wait().unwrap();
    }
}
