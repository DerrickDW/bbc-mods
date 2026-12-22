//! The host already owns the 1.0.2.1 skeletal animation pass. Its single
//! typed listener can delegate to the unchanged evaluator.
use std::sync::OnceLock;
pub type Evaluate = extern "system" fn(usize, usize, usize);
pub type Listener = extern "C" fn(Evaluate, usize, usize, usize);
static LISTENER: OnceLock<Listener> = OnceLock::new();

fn connect(slot:&OnceLock<Listener>, ready:bool, listener:Option<Listener>) -> bool {
    if !ready { return false; }
    let Some(f) = listener else { return false; };
    slot.set(f).is_ok() || slot.get().is_some_and(|old| std::ptr::fn_addr_eq(*old, f))
}
#[cfg(not(test))]
pub fn register(listener:Option<Listener>) -> Option<Evaluate> {
    let active = crate::skeleton::ORIG_POSE_UPDATE.load(std::sync::atomic::Ordering::Acquire) != 0;
    connect(&LISTENER, active, listener).then_some(original)
}
// The continuation remains callable after a client unregisters. Only the
// pre-existing host animation service resolves the game evaluation function.
#[cfg(not(test))]
extern "system" fn original(skeleton:usize,frame:usize,map:usize) {
    let address = crate::skeleton::ORIG_POSE_UPDATE.load(std::sync::atomic::Ordering::Acquire);
    if address != 0 {
        let f:Evaluate = unsafe {std::mem::transmute(address)};
        f(skeleton,frame,map)
    }
}
#[inline]
fn deliver(slot:&OnceLock<Listener>, evaluate:Evaluate, skeleton:usize, frame:usize, map:usize) {
    if let Some(callback) = slot.get() {
        callback(evaluate, skeleton, frame, map)
    } else {
        evaluate(skeleton, frame, map)
    }
}
#[inline]
pub fn evaluate(f:Evaluate, skeleton:usize, frame:usize, map:usize) {
    deliver(&LISTENER, f, skeleton, frame, map);
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS:AtomicUsize = AtomicUsize::new(0);
    extern "system" fn evaluator(s:usize,f:usize,m:usize) {
        CALLS.fetch_add(s*100+f*10+m,Ordering::SeqCst);
    }
    extern "C" fn visitor(next:Evaluate,s:usize,f:usize,m:usize) {
        next(s+1,f,m);
    }
    extern "C" fn other(next:Evaluate,s:usize,f:usize,m:usize) {
        next(s+2,f,m);
    }
    #[test] fn pose_listener_ownership(){
        let slot=OnceLock::new();
        assert!(!connect(&slot,false,Some(visitor)));
        assert!(!connect(&slot,true,None));
        assert!(connect(&slot,true,Some(visitor)));
        assert!(connect(&slot,true,Some(visitor)));
        assert!(!connect(&slot,true,Some(other)));
    }
    #[test] fn pose_evaluation_and_forwarding(){
        let slot=OnceLock::new();
        deliver(&slot,evaluator,1,2,3);
        assert_eq!(CALLS.swap(0,Ordering::SeqCst),123);
        assert!(connect(&slot,true,Some(visitor)));
        deliver(&slot,evaluator,1,2,3);
        assert_eq!(CALLS.swap(0,Ordering::SeqCst),223);
    }
}
