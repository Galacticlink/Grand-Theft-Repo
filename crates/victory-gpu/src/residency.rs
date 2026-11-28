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

/// What is left to commit, as the layer's decisions count it: what is left
/// under the system's commit limit now, plus what its pagefiles may still
/// grow by ([`commit_growth`]).
fn available_commit(status: &MEMORYSTATUSEX) -> u64 {
    status.ullAvailPageFile.saturating_add(commit_growth(status))
}

/// How much more the system's commit limit can grow: Windows grows a
/// system-managed pagefile (the default) when commit reaches the limit, up to
/// three times the RAM (at least 4 GB) and an eighth of its volume, and a
/// custom one up to its maximum. Counting only the limit of the moment, the
/// layer declared "host memory pressure" with 0.9 GB left to commit while 23
/// GB of RAM was free (RTX 5070 Ti PC, 61.6 GB RAM, a 7.9 GB system-managed
/// pagefile that Windows grew to 13 GB in the same run), and then held
/// texture uploads to 16 MB a frame (textures late) and swept
/// every 1.5 s (stutter). What a pagefile can still grow by is also held to
/// the free space of its volume, less 8 GB. Read from `HKLM\SYSTEM\
/// CurrentControlSet\Control\Session Manager\Memory Management\PagingFiles`;
/// the free space is looked at again every 5 s.
/// `VICTORY_COMMIT_GROWTH=0`: the limit of the moment alone, as before.
fn commit_growth(status: &MEMORYSTATUSEX) -> u64 {
    static OFF: OnceLock<bool> = OnceLock::new();
    if *OFF.get_or_init(|| std::env::var_os("VICTORY_COMMIT_GROWTH").is_some_and(|v| v == "0")) {
        return 0;
    }
    static FILES: OnceLock<Vec<Pagefile>> = OnceLock::new();
    let files = FILES.get_or_init(|| {
        let files = pagefiles();
        let said: Vec<String> = files
            .iter()
            .map(|f| match f.max_mb {
                Some(mb) => format!("{} up to {mb} MB", f.root),
                None => format!("{} system-managed", f.root),
            })
            .collect();
        tracing::info!(
            pagefiles = ?said,
            commit_limit_mib = status.ullTotalPageFile >> 20,
            "pagefiles: commit can grow beyond the limit of the moment (VICTORY_COMMIT_GROWTH=0: not counted)"
        );
        files
    });
    if files.is_empty() {
        return 0;
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    static GROWTH: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::coarse_ms();
    let next = NEXT.load(Ordering::Relaxed);
    if now >= next && NEXT.compare_exchange(next, now.saturating_add(5000), Ordering::Relaxed, Ordering::Relaxed).is_ok() {
        // The pagefiles' size now: the commit limit less the RAM (near enough).
        let size_now = status.ullTotalPageFile.saturating_sub(status.ullTotalPhys);
        let mut most = 0u64;
        let mut room = 0u64;
        let mut roots: Vec<&str> = Vec::new();
        for file in files {
            let Some((total, free)) = volume_space(&file.root) else { continue };
            most += match file.max_mb {
                Some(mb) => mb * MIB,
                None => (3 * status.ullTotalPhys).max(4 * GIB).min(total / 8),
            };
            if !roots.contains(&file.root.as_str()) {
                roots.push(&file.root);
                room += free.saturating_sub(8 * GIB);
            }
        }
        GROWTH.store(most.saturating_sub(size_now).min(room), Ordering::Relaxed);
    }
    GROWTH.load(Ordering::Relaxed)
}

/// A pagefile of the system's: its volume (`C:\`) and its largest size in MB
/// (`None`: system-managed).
struct Pagefile {
    root: String,
    max_mb: Option<u64>,
}

/// The system's pagefiles, from the registry (empty if it cannot be read).
fn pagefiles() -> Vec<Pagefile> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_MULTI_SZ, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let key = wide(r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management");
    let value = wide("PagingFiles");
    let mut bytes = 0u32;
    // SAFETY: a size query, then the read into a buffer of that size.
    let sized = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_MULTI_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut bytes,
        )
    };
    if sized != 0 || bytes == 0 {
        return Vec::new();
    }
    let mut buffer = vec![0u16; (bytes as usize).div_ceil(2)];
    // SAFETY: as above; the buffer holds `bytes` bytes.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_MULTI_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if read != 0 {
        return Vec::new();
    }
    let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let len = (bytes as usize / 2).min(buffer.len());
    String::from_utf16_lossy(&buffer[..len]).split('\0').filter_map(|entry| parse_pagefile(entry, &system_drive)).collect()
}

/// One `PagingFiles` entry: `<path> [<initial MB> <max MB>]`. No sizes, or a
/// maximum of 0: system-managed; `?:\pagefile.sys`: managed automatically,
/// on the system drive.
fn parse_pagefile(entry: &str, system_drive: &str) -> Option<Pagefile> {
    let mut parts = entry.split_whitespace();
    let path = parts.next()?;
    let drive = path.get(..2).filter(|d| d.ends_with(':'))?;
    let drive = if drive.starts_with('?') { system_drive.get(..2)? } else { drive };
    let sizes: Vec<u64> = parts.filter_map(|p| p.parse().ok()).collect();
    let max_mb = match sizes.as_slice() {
        [_, max] if *max > 0 => Some(*max),
        _ => None,
    };
    Some(Pagefile { root: format!(r"{}\", drive.to_ascii_uppercase()), max_mb })
}

/// A volume's size and its free space, in bytes.
fn volume_space(root: &str) -> Option<(u64, u64)> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
    let (mut free, mut total, mut total_free) = (0u64, 0u64, 0u64);
    // SAFETY: a path and three out-values of ours.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut total_free) } != 0;
    ok.then_some((total, free))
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
        AVAILABLE_COMMIT.store(available_commit(&status), Ordering::Relaxed);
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

/// Below this much of the PC's memory available, the process's working set is
/// emptied ([`trim`]): `VICTORY_TRIM_BELOW_MB` (0 or unset: never; Leila's default was 8192).
fn trim_below() -> u64 {
    static BELOW: OnceLock<u64> = OnceLock::new();
    *BELOW.get_or_init(|| {
        std::env::var("VICTORY_TRIM_BELOW_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).map_or(0, |mb| mb * MIB)
    })
}

/// Seconds at least between two trims.
const TRIM_EVERY_S: u64 = 30;
/// How much the working set grows from what came back after a trim before
/// the next.
const TRIM_GROWTH: u64 = 2 * GIB;

/// Whether a trim goes a piece at a time ([`trim_gently`]; `VICTORY_TRIM_GENTLE=0`:
/// the whole working set in one call).
fn gently() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_TRIM_GENTLE").is_none_or(|v| v != "0"))
}

/// Takes the pages of the process's memory out of its working set a piece
/// at a time, pausing between pieces: everything committed but programs and
/// libraries and write-combined memory (buffers shared with the card, which
/// the CPU writes and whose pages the driver holds anyway). Returns the
/// calls made.
///
/// One call emptying the working set took 1-2 s in runs mem-trimauto and
/// mem-fix, the process's page faults waiting all that time: the 5 s frame
/// rates after it fell, 28 to 20 fps and 32 to 25. `VirtualUnlock` of pages
/// that are not locked takes them out of the working set; asked for 16 MiB
/// at a time, with a pause of 2 ms after every 64 MiB or 256 calls, no
/// thread waits long.
fn trim_gently() -> u64 {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_IMAGE, MEMORY_BASIC_INFORMATION, PAGE_WRITECOMBINE, VirtualQuery, VirtualUnlock,
    };
    const PIECE: usize = 16 << 20;
    const PAUSE_BYTES: usize = 64 << 20;
    const PAUSE_CALLS: u64 = 256;
    let mut regions: Vec<(usize, usize)> = Vec::new();
    let mut at = 0usize;
    loop {
        // SAFETY: plain data filled in by the query.
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        if unsafe { VirtualQuery(at as *const _, &mut m, size_of_val(&m)) } == 0 {
            break;
        }
        let (base, len) = (m.BaseAddress as usize, m.RegionSize);
        if m.State == MEM_COMMIT && m.Type != MEM_IMAGE && m.Protect & PAGE_WRITECOMBINE == 0 && m.Protect & 0xff > 1 {
            regions.push((base, len));
        }
        match base.checked_add(len) {
            Some(next) if next > at => at = next,
            _ => break,
        }
    }
    let (mut calls, mut since_bytes, mut since_calls) = (0u64, 0usize, 0u64);
    for (base, len) in regions {
        let mut from = base;
        while from < base + len {
            let n = PIECE.min(base + len - from);
            // SAFETY: committed pages of ours; they leave the working set
            // only (they are not locked, so the call "fails" as documented).
            unsafe { VirtualUnlock(from as *const _, n) };
            calls += 1;
            since_calls += 1;
            since_bytes += n;
            from += n;
            if since_bytes >= PAUSE_BYTES || since_calls >= PAUSE_CALLS {
                std::thread::sleep(std::time::Duration::from_millis(2));
                (since_bytes, since_calls) = (0, 0);
            }
        }
    }
    calls
}

/// The process's working set, in bytes (0 if not known).
fn working_set() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: plain data the call fills in, of the size given.
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        c.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) == 0 {
            return 0;
        }
        c.WorkingSetSize as u64
    }
}

/// Gives the pages of the process back to the system while the PC is short
/// of memory, on a thread of its own (started once, by [`refresh`]).
///
/// Most of what the process holds in memory is touched once and not again:
/// the title's pages that streaming wrote, host copies made when the world
/// loaded, our records and the driver's. Run mem-trim, standing in the
/// world at 380 s with 18.1 GB in its working set: emptied, 3.2 GB came back
/// in the next 45 s, the PC had 6 GB more free (and the rest on the standby
/// list), and the frame rate did not move (27.4-27.6 fps before and after).
/// Windows trims a process like this only when it is nearly out of memory,
/// so a 32 GB PC sat at 0.5-3 GB free for the whole run. What is touched
/// again comes back from the standby list, or from the page file if the
/// system used that memory meanwhile.
fn trim() {
    use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let below = trim_below();
    if below == 0 {
        return;
    }
    let mut last: Option<std::time::Instant> = None;
    // The working set right after the last trim: the next waits until it
    // grew by [`TRIM_GROWTH`]. Run mem-trimauto trimmed every 30 s (much of
    // the PC's memory that is in use is not in any working set: the driver's
    // memory shared with the card, pages on their way to the page file), each
    // trim about a second of other threads' page faults waiting.
    let mut kept = 0u64;
    loop {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let Some(status) = memory_status() else { continue };
        if status.ullAvailPhys >= below || last.is_some_and(|t| t.elapsed().as_secs() < TRIM_EVERY_S) {
            continue;
        }
        let set = working_set();
        if set < kept + TRIM_GROWTH {
            continue;
        }
        let started = std::time::Instant::now();
        let frame = crate::frame::current();
        let (ok, calls) = if gently() {
            (true, trim_gently())
        } else {
            // SAFETY: our own process; pages leave the working set only.
            (unsafe { K32EmptyWorkingSet(GetCurrentProcess()) } != 0, 1)
        };
        let ms = started.elapsed().as_millis() as u64;
        let frames = crate::frame::current().saturating_sub(frame);
        last = Some(std::time::Instant::now());
        std::thread::sleep(std::time::Duration::from_secs(5));
        kept = working_set();
        let after = memory_status().map_or(0, |s| s.ullAvailPhys);
        tracing::info!(
            ok,
            ms,
            calls,
            frames,
            working_set_before_mib = set >> 20,
            working_set_5s_after_mib = kept >> 20,
            available_before_mib = status.ullAvailPhys >> 20,
            available_after_mib = after >> 20,
            "working set emptied: the PC was short of memory (VICTORY_TRIM_BELOW_MB, 0: never)"
        );
    }
}

/// Called by the once-per-second submission sweep. A failed sample keeps the last good state.
pub(crate) fn refresh() {
    census();
    static TRIMMER: std::sync::Once = std::sync::Once::new();
    TRIMMER.call_once(|| {
        let _ = std::thread::Builder::new().name("victory-trim".into()).stack_size(64 << 10).spawn(trim);
    });
    let Some(status) = memory_status() else { return };
    let (physical, commit) = (status.ullAvailPhys, available_commit(&status));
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
    fn pagefile_entries_say_their_volume_and_largest_size() {
        let f = parse_pagefile(r"?:\pagefile.sys", "C:").unwrap();
        assert_eq!((f.root.as_str(), f.max_mb), (r"C:\", None));
        let f = parse_pagefile(r"d:\pagefile.sys 0 0", "C:").unwrap();
        assert_eq!((f.root.as_str(), f.max_mb), (r"D:\", None));
        let f = parse_pagefile(r"C:\pagefile.sys 16384 49152", "C:").unwrap();
        assert_eq!((f.root.as_str(), f.max_mb), (r"C:\", Some(49152)));
        assert!(parse_pagefile("", "C:").is_none());
    }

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
