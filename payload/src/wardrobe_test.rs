//! Check the integration with the BBC host without executing game code.
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn wardrobe_leaves_both_mutex_functions_unmodified() {
    const LOCK: usize = 0x4B40;
    const RELEASE: usize = 0x04D9_DAB0;
    const ORIGINAL: [u8; 5] = [0x41, 0x57, 0x41, 0x56, 0x56];
    const UNLOCK: [u8; 6] = [0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10];
    static BASE: AtomicUsize = AtomicUsize::new(0);
    static PROBES: AtomicUsize = AtomicUsize::new(0);

    let mut image = vec![0u8; RELEASE + UNLOCK.len()];
    image[LOCK..LOCK + ORIGINAL.len()].copy_from_slice(&ORIGINAL);
    image[RELEASE..].copy_from_slice(&UNLOCK);
    let base = image.as_ptr() as usize;
    BASE.store(base, Ordering::Release);
    bbc_mods::host::set_detour(|target, _entry, _, _, _| {
        let site = target - BASE.load(Ordering::Acquire);
        assert_ne!(site, LOCK);
        assert_ne!(site, RELEASE);
        PROBES.fetch_add(1,Ordering::Relaxed);
        Ok(())
    });
    undress_wardrobe::undress_log::install(base, false);
    assert_eq!(PROBES.load(Ordering::Relaxed), 2);
    assert_eq!(image[RELEASE..], UNLOCK);
    assert_eq!(image[LOCK..LOCK + ORIGINAL.len()], ORIGINAL);
}
