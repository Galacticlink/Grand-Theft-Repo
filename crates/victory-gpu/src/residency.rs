//! Host-memory admission for speculative texture work and reusable upload storage.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;
static PRESSURED: AtomicBool = AtomicBool::new(false);
static HEADROOM: AtomicU64 = AtomicU64::new(u64::MAX);

fn memory_status() -> Option<MEMORYSTATUSEX> {
    // SAFETY: the API initializes the fields of a correctly sized structure.
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status)
}

// The texture sweep may run for seconds inside a single submitted frame.
static NEXT_COMMIT_SAMPLE: AtomicU64 = AtomicU64::new(0);
static AVAILABLE_COMMIT: AtomicU64 = AtomicU64::new(u64::MAX);
static RETRY_UPLOAD_AT: AtomicU64 = AtomicU64::new(0);

pub(crate) fn allocation_error(error: &windows::core::Error) {
    if error.code() == windows::Win32::Foundation::E_OUTOFMEMORY {
        RETRY_UPLOAD_AT.fetch_max(crate::host::coarse_ms().saturating_add(500), Ordering::Relaxed);
    }
}

thread_local! {
    static STAGING_DEFERRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn note_staging_deferred() {
    STAGING_DEFERRED.set(true);
}

pub(crate) fn take_staging_deferred() -> bool {
    STAGING_DEFERRED.replace(false)
}

pub(crate) fn upload_refused() -> bool {
    crate::host::coarse_ms() < RETRY_UPLOAD_AT.load(Ordering::Relaxed)
}

fn sample_commit(now: u64) -> u64 {
    let next = NEXT_COMMIT_SAMPLE.load(Ordering::Relaxed);
    if now >= next
        && NEXT_COMMIT_SAMPLE
            .compare_exchange(next, now.saturating_add(32), Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        && let Some(status) = memory_status()
    {
        AVAILABLE_COMMIT.store(status.ullAvailPageFile, Ordering::Relaxed);
    }
    AVAILABLE_COMMIT.load(Ordering::Relaxed)
}

/// Whether the shared GPU memory budget is under 10 GiB (7.2 GB on a
/// 16 GB PC) and card memory can be mapped by the CPU. Then windows and sends
/// default to card memory (`VICTORY_WINDOWS_BAR_MB=4096`, `VICTORY_SEND_BAR=1`).
pub(crate) fn shared_is_small() -> bool {
    static SMALL: OnceLock<bool> = OnceLock::new();
    *SMALL.get_or_init(|| {
        let Some(host) = crate::host::host() else { return false };
        let small = host.video_memory().is_some_and(|[_, _, budget, _]| small_budget(budget)) && host.mapped_card_memory();
        if small {
            tracing::info!("small shared GPU memory budget: windows and sends go to card memory (VICTORY_WINDOWS_BAR_MB=0, VICTORY_SEND_BAR=0 to opt out)");
        }
        small
    })
}

fn small_budget(budget: u64) -> bool {
    budget != 0 && budget < 10 * GIB
}

fn has_upload_reserve(commit: u64, bake: bool) -> bool {
    // Keep a protective floor against Rust/game OOM aborts without starving
    // bindless world textures or one-shot ped decoration bakes when steady-state
    // commit headroom sits in the 1-4 GiB range on 32 GiB hosts.
    commit >= if bake { 256 * MIB } else { 512 * MIB }
}

fn has_growth_reserve(commit: u64, bake: bool) -> bool {
    // Growing a fresh 64 MiB upload block for speculative bindless prefetch
    // requires more headroom than reusing slices already committed inside the
    // staging pool.
    commit >= if bake { 256 * MIB } else { 1024 * MIB }
}

/// Leave commit for game allocations and submissions already in flight while
/// still letting bindless textures and one-shot material bakes upload.
pub(crate) fn admit_texture_pass(bake: bool) -> bool {
    let now = crate::host::coarse_ms();
    if now < RETRY_UPLOAD_AT.load(Ordering::Relaxed) {
        return false;
    }
    has_upload_reserve(sample_commit(now), bake)
}

/// Whether the staging allocator may commit a brand-new OS upload buffer
/// (reusing existing free ranges in already-committed pool blocks stays open
/// whenever `admit_texture_pass` is true).
pub(crate) fn allow_staging_growth(bake: bool) -> bool {
    let now = crate::host::coarse_ms();
    if now < RETRY_UPLOAD_AT.load(Ordering::Relaxed) {
        return false;
    }
    has_growth_reserve(sample_commit(now), bake)
}

pub(crate) fn limited_host_ram() -> bool {
    static LIMITED: OnceLock<bool> = OnceLock::new();
    *LIMITED.get_or_init(|| memory_status().is_some_and(|s| s.ullTotalPhys <= 32 * GIB))
}

fn next_pressure(was: bool, physical: u64, commit: u64) -> bool {
    if was {
        physical < 5 * GIB || commit < 6 * GIB
    } else {
        physical <= 3 * GIB || commit <= 4 * GIB
    }
}

/// Called by the once-per-second submission sweep. A failed sample keeps the last good state.
pub(crate) fn refresh() {
    census();
    let Some(status) = memory_status() else { return };
    let (physical, commit) = (status.ullAvailPhys, status.ullAvailPageFile);
    HEADROOM.store(physical.min(commit), Ordering::Relaxed);
    let was = pressured();
    let pressure = next_pressure(was, physical, commit);
    if pressure != was {
        PRESSURED.store(pressure, Ordering::Relaxed);
        if pressure {
            tracing::warn!(
                pid = std::process::id(),
                frame = crate::frame::current(),
                physical_free_mib = physical >> 20,
                available_commit_mib = commit >> 20,
                buffer_mirror_span_mib = crate::shadow::live_span_bytes() >> 20,
                texture_staging_mib = crate::texture::live_staging_bytes() >> 20,
                spare_scratch_mib = crate::host::ALIVE[4].load(Ordering::Relaxed) >> 20,
                game_filled_gpu_texture_mib = crate::resource::KINDS[1].load(Ordering::Relaxed) >> 20,
                "host memory pressure: limiting texture prefetch and idle upload storage"
            );
        } else {
            tracing::info!(physical_free_mib = physical >> 20, available_commit_mib = commit >> 20, "host memory pressure cleared");
        }
    }
}

pub(crate) fn headroom() -> Option<u64> {
    let bytes = HEADROOM.load(Ordering::Relaxed);
    (bytes != u64::MAX).then_some(bytes)
}

/// The PC's memory free now, in bytes (0 if Windows does not say).
pub(crate) fn physical_free() -> u64 {
    memory_status().map_or(0, |s| s.ullAvailPhys)
}

pub(crate) fn pressured() -> bool {
    PRESSURED.load(Ordering::Relaxed)
}

/// How long host copies of placed textures whose title memory is no longer
/// mapped may stay cached, when the PC's own memory is tight: 5 s below a
/// quarter of RAM (at most 16 GiB left), 1 s below 8 GiB. `None`: enough
/// host memory, keep the card's 10-minute rule.
///
/// The card's rule ([`crate::host::vram_keep_below`]) only looks at VRAM;
/// on a 64 GB host with 14 GB left it kept 12.8 GB of host textures, 5.2 GB
/// of them for title memory that was unmapped. Only unmapped copies are
/// taken, so mapped, hot textures keep the full cache.
/// `VICTORY_HOST_TEXTURE_SWEEP=0` restores the card-only rule.
pub(crate) fn host_texture_idle_ms() -> Option<u64> {
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| std::env::var_os("VICTORY_HOST_TEXTURE_SWEEP").is_none_or(|v| v != "0")) {
        return None;
    }
    host_texture_idle_for(headroom()?, total_physical())
}

pub(crate) fn host_room_low() -> bool {
    host_texture_idle_ms().is_some()
}

fn total_physical() -> u64 {
    static TOTAL: OnceLock<u64> = OnceLock::new();
    *TOTAL.get_or_init(|| memory_status().map_or(0, |s| s.ullTotalPhys))
}

fn host_texture_idle_for(head: u64, total: u64) -> Option<u64> {
    if total == 0 {
        return None;
    }
    let line = (total / 4).min(16 * GIB);
    if head < 8 * GIB {
        Some(1_000)
    } else if head < line {
        Some(5_000)
    } else {
        None
    }
}

/// True when OS commit headroom is critically low (< 1.5 GiB) or an allocation
/// just failed with `E_OUTOFMEMORY`, requiring emergency throttling.
pub(crate) fn critical_commit() -> bool {
    let now = crate::host::coarse_ms();
    now < RETRY_UPLOAD_AT.load(Ordering::Relaxed) || sample_commit(now) < 1536 * MIB
}

/// A soft per-frame admission limit. A single texture can cross it. The
/// queue retains unserved slots so they can be retried on later frames.
pub(crate) fn prefetch_limit(bytes: u64, pressure: bool, critical: bool, limited: bool, staging: u64) -> u64 {
    if critical {
        bytes.min(16 << 20)
    } else if pressure || (limited && staging >= GIB) {
        bytes.min(64 << 20)
    } else {
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bake_and_lookahead_leave_room_for_live_game_allocations() {
        for (commit, bake, lookahead, growth) in [
            (128 * MIB, false, false, false),
            (256 * MIB, true, false, false),
            (512 * MIB, true, true, false),
            (768 * MIB, true, true, false),
            (1024 * MIB, true, true, true),
        ] {
            assert_eq!(has_upload_reserve(commit, true), bake);
            assert_eq!(has_upload_reserve(commit, false), lookahead);
            assert_eq!(has_growth_reserve(commit, false), growth);
        }
    }

    #[test]
    fn a_budget_of_a_16_gb_pc_is_small_and_one_of_32_is_not() {
        assert!(small_budget(7224 * MIB));
        assert!(!small_budget(16 * GIB));
        assert!(!small_budget(0), "no answer is not a small budget");
    }

    #[test]
    fn either_constraint_enters_pressure_and_both_must_recover() {
        assert!(next_pressure(false, 12 * GIB, 4 * GIB));
        assert!(next_pressure(false, 3 * GIB, 16 * GIB));
        assert!(next_pressure(true, 4 * GIB, 7 * GIB));
        assert!(next_pressure(true, 6 * GIB, 5 * GIB));
        assert!(!next_pressure(true, 5 * GIB, 6 * GIB));
        assert!(!next_pressure(false, 4 * GIB, 5 * GIB));
    }

    #[test]
    fn prefetch_respects_existing_budgets_and_resumes_after_recovery() {
        assert_eq!(prefetch_limit(512 << 20, false, false, true, GIB), 64 << 20);
        assert_eq!(prefetch_limit(512 << 20, false, false, true, GIB - 1), 512 << 20);
        assert_eq!(prefetch_limit(512 << 20, false, false, false, 2 * GIB), 512 << 20);
        assert_eq!(prefetch_limit(0, true, true, false, 0), 0);
        assert_eq!(prefetch_limit(8 << 20, true, true, false, 0), 8 << 20);
        assert_eq!(prefetch_limit(512 << 20, true, false, false, 0), 64 << 20);
        assert_eq!(prefetch_limit(512 << 20, true, true, false, 0), 16 << 20);
        assert_eq!(prefetch_limit(192 << 20, false, false, false, 0), 192 << 20);
    }

    #[test]
    fn host_texture_idle_follows_host_commit_not_only_the_card() {
        assert_eq!(host_texture_idle_for(20 * GIB, 64 * GIB), None);
        assert_eq!(host_texture_idle_for(16 * GIB, 64 * GIB), None);
        assert_eq!(host_texture_idle_for(15 * GIB, 64 * GIB), Some(5_000));
        assert_eq!(host_texture_idle_for(8 * GIB, 64 * GIB), Some(5_000));
        assert_eq!(host_texture_idle_for(7 * GIB, 64 * GIB), Some(1_000));
        assert_eq!(host_texture_idle_for(9 * GIB, 32 * GIB), None);
        assert_eq!(host_texture_idle_for(7 * GIB, 32 * GIB), Some(1_000));
        assert_eq!(host_texture_idle_for(1 * GIB, 0), None);
    }
}

/// Every 30 s (`VICTORY_RAM_CENSUS_S`, 0: never) a line of where the process's
/// memory is: its private bytes and working set, the committed bytes by
/// kind (private, mapped, image) and by where they lie (title memory below
/// 2^36, 2^36 to 2^40, the layer's upload arenas and heaps from 2^40 up), and
/// the layer's own counts. Julio (2026-11-28): RAM keeps going up past 30 GB
/// of 32 in play, and no line said what grew.
///
/// On a low-priority thread of its own: walking some 100,000 regions takes
/// tens of milliseconds, which the submitting thread (where the sweep that
/// calls this runs) must not spend.
fn census() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let every = std::env::var("VICTORY_RAM_CENSUS_S").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(30);
        if every == 0 {
            return;
        }
        let _ = std::thread::Builder::new().name("victory-ram-census".into()).spawn(move || {
            use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};
            // SAFETY: this thread's own priority.
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
            loop {
                std::thread::sleep(std::time::Duration::from_secs(every));
                census_line();
            }
        });
    });
}

fn census_line() {
    let (private, working) = process_bytes();
    let ([by_kind, by_place, regions], biggest) = committed();
    let copies = crate::shadow::pc_copies();
    let biggest: Vec<String> = biggest.iter().map(|(base, bytes, protect)| format!("{base:#x}:{}MB:{protect:#x}", bytes >> 20)).collect();
    tracing::info!(
        frame = crate::frame::current(),
        private_mib = private >> 20,
        working_set_mib = working >> 20,
        committed_private_mib = by_kind[0] >> 20,
        committed_mapped_mib = by_kind[1] >> 20,
        committed_image_mib = by_kind[2] >> 20,
        below_4g_mib = by_place[0] >> 20,
        to_2_36_mib = by_place[1] >> 20,
        to_2_40_mib = by_place[2] >> 20,
        to_2_44_mib = by_place[3] >> 20,
        above_mib = by_place[4] >> 20,
        regions = regions[0],
        private_write_combined_mib = regions[1] >> 20,
        private_no_cache_mib = regions[2] >> 20,
        private_plain_mib = regions[3] >> 20,
        private_allocations = regions[4],
        biggest = ?biggest,
        buffer_copies_in_pc_mib = copies[0] >> 20,
        buffer_copies_in_pc = copies[1],
        window_copies_in_pc_mib = copies[2] >> 20,
        window_copies_in_pc = copies[3],
        view_copies_mib = copies[4] >> 20,
        copies_with_card_side_mib = copies[6] >> 20,
        in_place_mib = copies[7] >> 20,
        buffer_mirror_span_mib = crate::shadow::live_span_bytes() >> 20,
        texture_staging_mib = crate::texture::live_staging_bytes() >> 20,
        spare_scratch_mib = crate::host::ALIVE[4].load(Ordering::Relaxed) >> 20,
        other_uploads_mib = crate::host::ALIVE[7].load(Ordering::Relaxed) >> 20,
        host_lists = crate::host::ALIVE[0].load(Ordering::Relaxed),
        title_texture_copies_mib = crate::resource::KINDS[1].load(Ordering::Relaxed) >> 20,
        scratch_alive_mib = crate::host::ALIVE[2].load(Ordering::Relaxed) >> 20,
        write_combined_by_size = %size_table(&WC_SIZES.lock().unwrap_or_else(|e| e.into_inner())),
        plain_by_size = %size_table(&PLAIN_SIZES.lock().unwrap_or_else(|e| e.into_inner())),
        "RAM census (VICTORY_RAM_CENSUS_S)"
    );
}

/// The process's private bytes and working set.
fn process_bytes() -> (u64, u64) {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    // SAFETY: our own process and a sized structure.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (c.PagefileUsage as u64, c.WorkingSetSize as u64)
}

/// Committed bytes by kind (private, mapped, image) and by place
/// ([`census`]), and the number of committed regions.
fn committed() -> ([[u64; 5]; 3], Vec<(usize, u64, u32)>) {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_IMAGE, MEM_MAPPED, MEMORY_BASIC_INFORMATION, VirtualQuery};
    let (mut kind, mut place, mut regions) = ([0u64; 5], [0u64; 5], [0u64; 5]);
    let mut allocations: Vec<(usize, u64, u32)> = Vec::new();
    let mut at: usize = 0x10000;
    let end: usize = 0x7FFF_FFFF_0000;
    while at < end {
        // SAFETY: an out structure of the right size; any address may be asked about.
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let got = unsafe { VirtualQuery(at as *const _, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) };
        if got == 0 || m.RegionSize == 0 {
            break;
        }
        let base = m.BaseAddress as usize;
        let size = m.RegionSize as u64;
        if m.State == MEM_COMMIT {
            regions[0] += 1;
            let k = if m.Type == MEM_IMAGE { 2 } else if m.Type == MEM_MAPPED { 1 } else { 0 };
            kind[k] += size;
            let p = match base as u64 {
                a if a < 1 << 32 => 0,
                a if a < 1 << 36 => 1,
                a if a < 1 << 40 => 2,
                a if a < 1 << 44 => 3,
                _ => 4,
            };
            place[p] += size;
            if k == 0 {
                // Write-combined: the driver's upload heaps; uncached: other memory the card reads.
                let slot = if m.Protect & 0x400 != 0 { 1 } else if m.Protect & 0x200 != 0 { 2 } else { 3 };
                regions[slot] += size;
                let alloc = m.AllocationBase as usize;
                match allocations.last_mut() {
                    Some((base, bytes, _)) if *base == alloc => *bytes += size,
                    _ => {
                        regions[4] += 1;
                        allocations.push((alloc, size, m.Protect));
                    }
                }
            }
        }
        at = base.saturating_add(m.RegionSize).max(at + 0x1000);
    }
    // Write-combined and plain private memory by the size of its allocation,
    // to tell who owns it (Julio's city, 2026-11-29: 16 GB write-combined).
    let mut wc = [[0u64; 2]; 9];
    let mut plain = [[0u64; 2]; 9];
    for &(_, bytes, protect) in &allocations {
        let bucket = SIZE_BUCKETS.iter().position(|&b| bytes <= b).unwrap_or(SIZE_BUCKETS.len());
        let to = if protect & 0x400 != 0 { &mut wc } else { &mut plain };
        to[bucket][0] += 1;
        to[bucket][1] += bytes;
    }
    *WC_SIZES.lock().unwrap_or_else(|e| e.into_inner()) = wc;
    *PLAIN_SIZES.lock().unwrap_or_else(|e| e.into_inner()) = plain;
    allocations.sort_by_key(|a| std::cmp::Reverse(a.1));
    allocations.truncate(8);
    ([kind, place, regions], allocations)
}

/// Upper bounds of the allocation size buckets of the census (the last
/// bucket: larger).
const SIZE_BUCKETS: [u64; 8] = [64 << 10, 256 << 10, 1 << 20, 4 << 20, 16 << 20, 64 << 20, 256 << 20, 1 << 30];

/// Private allocations by size bucket ([`SIZE_BUCKETS`]): count and bytes,
/// write-combined ones and the others, as the last census found them.
static WC_SIZES: std::sync::Mutex<[[u64; 2]; 9]> = std::sync::Mutex::new([[0; 2]; 9]);
static PLAIN_SIZES: std::sync::Mutex<[[u64; 2]; 9]> = std::sync::Mutex::new([[0; 2]; 9]);

/// A size table for the census line: `<=64K 12x3MB, ...` (empty buckets left out).
fn size_table(t: &[[u64; 2]; 9]) -> String {
    const NAMES: [&str; 9] = ["<=64K", "<=256K", "<=1M", "<=4M", "<=16M", "<=64M", "<=256M", "<=1G", ">1G"];
    t.iter()
        .zip(NAMES)
        .filter(|(c, _)| c[0] > 0)
        .map(|(c, n)| format!("{n} {}x{}MB", c[0], c[1] >> 20))
        .collect::<Vec<_>>()
        .join(", ")
}
