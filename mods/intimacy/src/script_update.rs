//! Shared work at scrThread::UpdateAll, while parallel ped task workers are idle.
use crate::{escort, flirt, focus, undress};

struct FocusHook {
    pending: fn() -> bool,
    update_locked: unsafe fn(u64, Option<&focus::Target>),
}

const FOCUS_HOOKS: [FocusHook; 1] = [FocusHook {
    pending: flirt::has_script_work,
    update_locked: flirt::pump_script_thread_locked,
}];

/// Each predicate runs once before locking. A callback can request cleanup or
/// keep an interaction running even when there is no longer a focused NPC.
pub(super) fn pump() {
    let clothing = undress::has_work();
    let dance = escort::has_tid0_work();
    let pending = FOCUS_HOOKS.each_ref().map(|hook| (hook.pending)());
    if !clothing && !dance && !pending.iter().any(|&active| active) {
        return;
    }
    undress::with_natives_lock(|| {
        let now = crate::now_ms();
        if clothing {
            undress::pump_tid0_locked(now);
        }
        if dance || escort::has_tid0_work() {
            unsafe { escort::pump_tid0_locked(now) };
        }
        unsafe { dispatch_locked(now, &FOCUS_HOOKS, pending, focus::current_locked) };
    });
}

unsafe fn dispatch_locked<const N: usize>(
    now: u64,
    hooks: &[FocusHook; N],
    pending: [bool; N],
    resolve: impl FnOnce() -> Option<focus::Target>,
) {
    let target = std::cell::LazyCell::new(resolve);
    for (hook, active) in hooks.iter().zip(pending) {
        if active {
            unsafe { (hook.update_locked)(now, target.as_ref()) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn consumers_share_one_lookup_and_receive_loss_independently() {
        static FIRST: AtomicUsize = AtomicUsize::new(0);
        static SECOND: AtomicUsize = AtomicUsize::new(0);
        let hooks = [
            FocusHook {
                pending: || true,
                update_locked: |_, target| {
                    FIRST.fetch_add(1, Ordering::Relaxed);
                    assert_eq!(target.unwrap().handle, 0x860002);
                },
            },
            FocusHook {
                pending: || true,
                update_locked: |now, target| {
                    SECOND.fetch_add(1, Ordering::Relaxed);
                    assert_eq!(target.map(|t| t.handle), (now == 1).then_some(0x860002));
                },
            },
        ];
        let mut lookups = 0;
        unsafe {
            dispatch_locked(1, &hooks, [true, true], || {
                lookups += 1;
                Some(focus::Target {
                    player: 1,
                    ped: 2,
                    handle: 0x860002,
                })
            });
            dispatch_locked(2, &hooks, [false, true], || None);
            dispatch_locked(3, &hooks, [false, false], || panic!("idle lookup"));
        }
        assert_eq!(lookups, 1);
        assert_eq!(FIRST.load(Ordering::Relaxed), 1);
        assert_eq!(SECOND.load(Ordering::Relaxed), 2);
    }
}
