//! Cooperative BBC script frame bus. Subscribers live for the lifetime of the host.
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool,AtomicU32,Ordering};

pub type Callback = extern "C" fn();
pub type ReleaseFn=unsafe extern "win64" fn(usize);
static LEGACY:std::sync::OnceLock<ReleaseFn>=std::sync::OnceLock::new();
pub fn register_release(f:ReleaseFn)->bool {LEGACY.set(f).is_ok()}
// A legacy subscriber chain already ends with the game's original release.
// Run exactly one path and keep the mapping stable through the lifetime of the process.
pub fn release_fn(original:ReleaseFn)->ReleaseFn {
    LEGACY.get().copied().unwrap_or(original)
}
static CALLBACKS: Mutex<Vec<Callback>> = Mutex::new(Vec::new());
static BUSY: AtomicBool = AtomicBool::new(false);
static FRAME: AtomicU32 = AtomicU32::new(0);
static READY: AtomicBool = AtomicBool::new(false);

pub fn enable() { READY.store(true,Ordering::Release); }
pub fn ready() -> bool { READY.load(Ordering::Acquire) }
pub fn subscribe(f: Callback) -> bool {
    let Ok(mut list)=CALLBACKS.lock() else {return false};
    if list.iter().any(|item| std::ptr::fn_addr_eq(*item,f)) {return true;}
    if list.len()>=32 {return false;}
    list.push(f);
    true
}

thread_local! {static IN_CALLBACK:std::cell::Cell<bool>=const {std::cell::Cell::new(false)};}
pub fn on_script_thread()->bool {IN_CALLBACK.get()}
struct Release;
impl Drop for Release {
    fn drop(&mut self) { IN_CALLBACK.set(false); BUSY.store(false,Ordering::Release); }
}

// The caller owns the game's recursive native mutex and valid script TLS.
// Never hold the registry lock when entering a plugin or resuming a fiber.
pub fn pending(frame:u32) -> bool {
    frame!=0 && ready() && FRAME.load(Ordering::Acquire)!=frame && !BUSY.load(Ordering::Acquire)
}
pub fn dispatch(frame:u32) {
    if !pending(frame) || BUSY.swap(true,Ordering::AcqRel) {return;}
    let _release=Release;
    if FRAME.swap(frame,Ordering::AcqRel)==frame {return;}
    let callbacks=CALLBACKS.lock().map(|v|v.clone()).unwrap_or_default();
    IN_CALLBACK.set(true);
    for f in callbacks { f(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exactly_one_release_and_no_replacement(){
        static COUNT:AtomicU32=AtomicU32::new(0);
        unsafe extern "win64" fn original(_:usize){COUNT.fetch_add(1,Ordering::Relaxed);}
        unsafe extern "win64" fn legacy(p:usize){assert_eq!(p,7);unsafe {original(p);}}
        unsafe {release_fn(original)(7);}
        assert!(register_release(legacy));
        assert!(!register_release(original));
        for _ in 0..100000 {unsafe {release_fn(original)(7);}}
        assert_eq!(COUNT.load(Ordering::Relaxed),100001);
    }
    static SEEN:AtomicU32=AtomicU32::new(0);
    static SECOND:AtomicU32=AtomicU32::new(0);
    extern "C" fn second(){ SECOND.fetch_add(1,Ordering::Relaxed); }
    extern "C" fn first(){
        assert!(on_script_thread());
        SEEN.fetch_add(1,Ordering::Relaxed);
        subscribe(second);
        dispatch(2);
    }
    #[test]
    fn subscriptions_frame_gate_and_recursive_timer_calls(){
        assert!(subscribe(first) && subscribe(first));
        dispatch(1);
        assert_eq!(SEEN.load(Ordering::Relaxed),0);
        enable();
        dispatch(0);
        for f in 1..=100000 {dispatch(f);dispatch(f);}
        assert_eq!(SEEN.load(Ordering::Relaxed),100000);
        assert_eq!(SECOND.load(Ordering::Relaxed),99999);
        dispatch(1);
        assert_eq!(SEEN.load(Ordering::Relaxed),100001);
        assert!(!on_script_thread());
    }
}
