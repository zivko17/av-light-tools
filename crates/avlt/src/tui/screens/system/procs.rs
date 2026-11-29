//! The process table's logic: which processes may be closed, the order and the filter.

use avlt_core::sys::model::ProcessInfo;
use avlt_core::sys::process::{is_critical_process, is_protected_process};

/// What `k` may do with a process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KillRequest {
    /// Ask before closing this process (this PID only).
    Confirm {
        pid: u32,
        name: String,
        memory_bytes: u64,
    },
    /// A system process: never closed from the TUI.
    Protected,
}

/// [`KillRequest::Protected`] for the processes the CLI and the GUI skip: `critical`,
/// [`is_critical_process`] or [`is_protected_process`]. The TUI has no way around it.
pub fn kill_request(p: &ProcessInfo) -> KillRequest {
    if p.critical || is_critical_process(&p.name) || is_protected_process(p.pid, &p.name) {
        KillRequest::Protected
    } else {
        KillRequest::Confirm {
            pid: p.pid,
            name: p.name.clone(),
            memory_bytes: p.memory_bytes,
        }
    }
}

/// Whether `p` is drawn as protected (`◆`, dimmed): the same rule as [`kill_request`].
pub fn is_protected(p: &ProcessInfo) -> bool {
    kill_request(p) == KillRequest::Protected
}

/// Table order (`o` rotates).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProcSort {
    /// Highest CPU first.
    #[default]
    Cpu,
    /// Most memory first.
    Memory,
    /// A to Z.
    Name,
}

impl ProcSort {
    pub fn next(self) -> ProcSort {
        match self {
            ProcSort::Cpu => ProcSort::Memory,
            ProcSort::Memory => ProcSort::Name,
            ProcSort::Name => ProcSort::Cpu,
        }
    }

    /// `CPU ▼` for the panel's hint.
    pub fn label(self) -> &'static str {
        match self {
            ProcSort::Cpu => "CPU ▼",
            ProcSort::Memory => "memory ▼",
            ProcSort::Name => "name ▲",
        }
    }
}

/// A CPU value for sorting: a missing (NaN) reading sorts as the lowest.
fn cpu_key(p: &ProcessInfo) -> f64 {
    if p.cpu_pct.is_finite() {
        p.cpu_pct
    } else {
        f64::NEG_INFINITY
    }
}

/// Indices of `procs` whose name or PID contains `filter` (any case), in `sort` order.
/// Ties fall back to memory, then name, then PID, so the order is stable between samples.
pub fn visible(procs: &[ProcessInfo], filter: &str, sort: ProcSort) -> Vec<usize> {
    let needle = filter.trim().to_lowercase();
    let mut idx: Vec<usize> = (0..procs.len())
        .filter(|&i| {
            let p = &procs[i];
            needle.is_empty()
                || p.name.to_lowercase().contains(&needle)
                || p.pid.to_string().contains(&needle)
        })
        .collect();
    let name = |p: &ProcessInfo| p.name.to_lowercase();
    idx.sort_by(|&a, &b| {
        let (a, b) = (&procs[a], &procs[b]);
        let by_cpu = cpu_key(b).total_cmp(&cpu_key(a));
        let by_mem = b.memory_bytes.cmp(&a.memory_bytes);
        let by_name = name(a).cmp(&name(b));
        match sort {
            ProcSort::Cpu => by_cpu.then(by_mem).then(by_name),
            ProcSort::Memory => by_mem.then(by_cpu).then(by_name),
            ProcSort::Name => by_name.then(by_cpu).then(by_mem),
        }
        .then(a.pid.cmp(&b.pid))
    });
    idx
}
