//! The card's memory as the system hands it to this process: a reservation
//! of what it offers, and a word from it whenever it changes the budget.
//! After zeex64's video memory policy in ReTerryDavis/ReVIctory (30f351de5,
//! `crate::vram`), the parts of it this tree had no counterpart for.
//!
//! - [`reserve`] (`VICTORY_VRAM_RESERVE`, on; `0`: off): asks for
//!   `AvailableForReservation` of the card's own memory
//!   (`IDXGIAdapter3::SetVideoMemoryReservation`). Windows then keeps that
//!   much for us and moves other programs' idle allocations out first, and
//!   our budget is not cut below it while a browser or the desktop grows.
//! - [`watch`] and [`budget_changed`]: an event the system sets whenever it
//!   changes the budget; slot eviction (`crate::resource::slot_evict`) looks
//!   at once instead of within its next second, and the reservation is made
//!   again for what is offered then.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows::Win32::Graphics::Dxgi::{DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3};

fn reserve_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_VRAM_RESERVE").is_none_or(|v| v != "0"))
}

/// The last reservation made, in bytes.
static RESERVED: AtomicU64 = AtomicU64::new(0);

/// What to reserve: all that is offered, unless the reservation in place is
/// within 64 MiB of it (and not above it).
fn target(available: u64, current: u64) -> Option<u64> {
    if available == 0 {
        return None;
    }
    (current == 0 || current > available || available.abs_diff(current) >= 64 << 20).then_some(available)
}

/// Reserves what the card's own memory offers this process now.
pub(crate) fn reserve(adapter: &IDXGIAdapter3) -> Option<u64> {
    if !reserve_on() {
        return None;
    }
    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    // SAFETY: a plain query of a live adapter.
    unsafe { adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }.ok()?;
    let Some(want) = target(info.AvailableForReservation, info.CurrentReservation) else {
        return Some(info.CurrentReservation);
    };
    // SAFETY: no more than offered, on a live adapter.
    match unsafe { adapter.SetVideoMemoryReservation(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, want) } {
        Ok(()) => {
            let before = RESERVED.swap(want, Relaxed);
            if before == 0 || before.abs_diff(want) >= 256 << 20 {
                tracing::info!(reserved_mb = want >> 20, budget_mb = info.Budget >> 20, "reserved the card's memory (VICTORY_VRAM_RESERVE)");
            }
            Some(want)
        }
        Err(e) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!(error = %e, want_mb = want >> 20, "could not reserve the card's memory"));
            None
        }
    }
}

/// The event the system sets when it changes the budget (0: none).
static EVENT: AtomicUsize = AtomicUsize::new(0);
/// Budget changes seen since the start.
pub(crate) static CHANGES: AtomicU64 = AtomicU64::new(0);

/// Reserves, and asks the system to say when it changes the budget. Once.
pub(crate) fn watch(adapter: &IDXGIAdapter3) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        reserve(adapter);
        // SAFETY: an unnamed auto-reset event kept for the process's life,
        // handed to a live adapter.
        unsafe {
            let Ok(event) = windows::Win32::System::Threading::CreateEventW(None, false, false, windows::core::PCWSTR::null()) else {
                return;
            };
            match adapter.RegisterVideoMemoryBudgetChangeNotificationEvent(event) {
                Ok(_) => {
                    EVENT.store(event.0 as usize, Relaxed);
                    tracing::info!("the system says when it changes the card's budget");
                }
                Err(e) => tracing::warn!(error = %e, "the system does not say when it changes the card's budget"),
            }
        }
    });
}

/// Whether the system changed the budget since the last asking ([`watch`]);
/// the reservation follows what is offered then.
pub(crate) fn budget_changed(adapter: Option<&IDXGIAdapter3>) -> bool {
    let event = EVENT.load(Relaxed);
    if event == 0 {
        return false;
    }
    // SAFETY: our own event, never closed.
    let set = unsafe {
        windows::Win32::System::Threading::WaitForSingleObject(windows::Win32::Foundation::HANDLE(event as *mut _), 0)
            == windows::Win32::Foundation::WAIT_OBJECT_0
    };
    if set {
        let n = CHANGES.fetch_add(1, Relaxed) + 1;
        if let Some(adapter) = adapter {
            reserve(adapter);
        }
        if n.is_power_of_two() {
            tracing::info!(changes = n, "the system changed the card's budget");
        }
    }
    set
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_reservation_follows_what_is_offered() {
        use super::target;
        const MB: u64 = 1 << 20;
        assert_eq!(target(0, 0), None);
        assert_eq!(target(8000 * MB, 0), Some(8000 * MB));
        assert_eq!(target(8000 * MB, 7990 * MB), None, "close enough");
        assert_eq!(target(8000 * MB, 7000 * MB), Some(8000 * MB));
        assert_eq!(target(8000 * MB, 9000 * MB), Some(8000 * MB), "above what is offered");
    }
}
