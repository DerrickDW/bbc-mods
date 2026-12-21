//! A D3D12 Present runs on the DIRECT queue supplied to DXGI. Another queue on
//! the same device can run independently, even between ExecuteCommandLists and
//! Present (#95). Keep the binding on the swap chain itself so it owns the COM
//! reference and a recycled swap-chain address cannot inherit an old queue.
use super::{DxgiSwapChainDesc1, HWND, patch_vtable_slot};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_DIRECT, ID3D12CommandQueue, ID3D12Device,
};
use windows::Win32::Graphics::Dxgi::{IDXGISwapChain, IDXGISwapChain3};
use windows::core::{GUID, IUnknown, Interface};

const PRESENT_QUEUE: GUID = GUID::from_u128(0x6467b18b_3859_441b_86a5_557a234d344b);

// The renderer has one depth target, command list and fence timeline. It cannot
// share them between alternating queues in a multi-adapter ResizeBuffers1.
fn single_queue(queues: &[*mut c_void]) -> Option<*mut c_void> {
    let &first = queues.first()?;
    (!first.is_null() && queues.iter().all(|&q| q == first)).then_some(first)
}

unsafe fn validated_queue(sc: &IDXGISwapChain, raw: *mut c_void) -> Option<ID3D12CommandQueue> {
    let queue = unsafe { IUnknown::from_raw_borrowed(&raw) }?
        .cast::<ID3D12CommandQueue>()
        .ok()?;
    if unsafe { queue.GetDesc() }.Type != D3D12_COMMAND_LIST_TYPE_DIRECT {
        return None;
    }
    let device = unsafe { sc.GetDevice::<ID3D12Device>() }.ok()?;
    let mut owner = None;
    unsafe { queue.GetDevice::<ID3D12Device>(&mut owner) }.ok()?;
    (owner? == device).then_some(queue)
}

unsafe fn bind(sc: &IDXGISwapChain, raw: *mut c_void) {
    let Some(queue) = (unsafe { validated_queue(sc, raw) }) else {
        return;
    };
    let Ok(sc3) = sc.cast::<IDXGISwapChain3>() else {
        return;
    };
    if let Err(err) = super::register_swap_chain(&sc3) {
        tracing::warn!("intimacy[ocum_d3d12]: could not register DXGI chain: {err}");
        return;
    }
    if let Err(err) = unsafe { sc.SetPrivateDataInterface(&PRESENT_QUEUE, &queue) } {
        tracing::warn!("intimacy[ocum_d3d12]: could not retain DXGI present queue: {err}");
    }
}

pub(super) unsafe fn get(chain: *mut c_void) -> Option<ID3D12CommandQueue> {
    let sc = unsafe { IDXGISwapChain::from_raw_borrowed(&chain) }?;
    let mut ptr = null_mut::<c_void>();
    let mut size = size_of::<*mut c_void>() as u32;
    unsafe { sc.GetPrivateData(&PRESENT_QUEUE, &mut size, (&raw mut ptr).cast()) }.ok()?;
    if size as usize != size_of::<*mut c_void>() || ptr.is_null() {
        return None;
    }
    // GetPrivateData returns an AddRef'd interface for SetPrivateDataInterface.
    unsafe { IUnknown::from_raw(ptr) }.cast().ok()
}

// Called only after a successful ResizeBuffers1 with explicit present queues.
pub(super) unsafe fn rebind(chain: *mut c_void, count: u32, queues: *const *mut c_void) {
    let Some(sc) = (unsafe { IDXGISwapChain::from_raw_borrowed(&chain) }) else {
        return;
    };
    // Forget the old queue even if the new configuration isn't supported.
    let _ = unsafe { sc.SetPrivateData(&PRESENT_QUEUE, 0, null()) };
    if count == 0 || queues.is_null() {
        return;
    }
    if let Some(raw) = single_queue(unsafe { std::slice::from_raw_parts(queues, count as usize) }) {
        unsafe { bind(sc, raw) };
    }
}

unsafe fn created(hr: i32, device: *mut c_void, out: *mut *mut c_void) -> i32 {
    if hr >= 0 && !out.is_null() {
        if let Some(sc) = unsafe { IDXGISwapChain::from_raw_borrowed(&*out) } {
            unsafe { bind(sc, device) };
        }
    }
    hr
}

static CREATE: AtomicUsize = AtomicUsize::new(0);
static HWND_CREATE: AtomicUsize = AtomicUsize::new(0);
static CORE_CREATE: AtomicUsize = AtomicUsize::new(0);
static COMPOSITION_CREATE: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn create(
    factory: *mut c_void,
    device: *mut c_void,
    desc: *mut c_void,
    out: *mut *mut c_void,
) -> i32 {
    let orig: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *mut c_void,
        *mut *mut c_void,
    ) -> i32 = unsafe { std::mem::transmute(CREATE.load(Ordering::Acquire)) };
    unsafe { created(orig(factory, device, desc, out), device, out) }
}

pub(super) type CreateForHwnd = unsafe extern "system" fn(
    *mut c_void,
    *mut c_void,
    HWND,
    *const DxgiSwapChainDesc1,
    *const c_void,
    *mut c_void,
    *mut *mut c_void,
) -> i32;

unsafe extern "system" fn create_for_hwnd(
    factory: *mut c_void,
    device: *mut c_void,
    hwnd: HWND,
    desc: *const DxgiSwapChainDesc1,
    fullscreen: *const c_void,
    output: *mut c_void,
    out: *mut *mut c_void,
) -> i32 {
    let orig: CreateForHwnd = unsafe { std::mem::transmute(HWND_CREATE.load(Ordering::Acquire)) };
    unsafe {
        created(
            orig(factory, device, hwnd, desc, fullscreen, output, out),
            device,
            out,
        )
    }
}

unsafe extern "system" fn create_for_core_window(
    factory: *mut c_void,
    device: *mut c_void,
    window: *mut c_void,
    desc: *const DxgiSwapChainDesc1,
    output: *mut c_void,
    out: *mut *mut c_void,
) -> i32 {
    let orig: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *mut c_void,
        *const DxgiSwapChainDesc1,
        *mut c_void,
        *mut *mut c_void,
    ) -> i32 = unsafe { std::mem::transmute(CORE_CREATE.load(Ordering::Acquire)) };
    unsafe {
        created(
            orig(factory, device, window, desc, output, out),
            device,
            out,
        )
    }
}

unsafe extern "system" fn create_for_composition(
    factory: *mut c_void,
    device: *mut c_void,
    desc: *const DxgiSwapChainDesc1,
    output: *mut c_void,
    out: *mut *mut c_void,
) -> i32 {
    let orig: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const DxgiSwapChainDesc1,
        *mut c_void,
        *mut *mut c_void,
    ) -> i32 = unsafe { std::mem::transmute(COMPOSITION_CREATE.load(Ordering::Acquire)) };
    unsafe { created(orig(factory, device, desc, output, out), device, out) }
}

pub(super) unsafe fn install(factory: *mut c_void) -> Result<(), String> {
    let vtbl = unsafe { *(factory as *const *mut usize) };
    for (slot, hook, orig) in [
        (15, create_for_hwnd as *const (), &HWND_CREATE),
        (10, create as *const (), &CREATE),
        (16, create_for_core_window as *const (), &CORE_CREATE),
        (24, create_for_composition as *const (), &COMPOSITION_CREATE),
    ] {
        unsafe { patch_vtable_slot(vtbl, slot, hook as usize, orig) }?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_requires_one_non_null_present_queue() {
        let mut handles = [0u8; 2];
        let a = handles.as_mut_ptr().cast();
        let b = (&raw mut handles[1]).cast();
        assert_eq!(single_queue(&[a; 6]), Some(a));
        assert_eq!(single_queue(&[]), None);
        assert_eq!(single_queue(&[null_mut(); 2]), None);
        assert_eq!(single_queue(&[a, b, a]), None);
        assert_eq!(single_queue(&[a, null_mut()]), None);
    }
}
