//! A single Windows Graphics Capture item for the foreground title window.
//! The item never follows focus. There is no display capture or alternate pixel source.
use crate::strangers_photo::{H, W};
use std::time::{Duration, Instant};
use windows::{
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{HMODULE, HWND},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGIDevice},
        },
        System::WinRT::{
            Direct3D11::IDirect3DDxgiInterfaceAccess, Graphics::Capture::IGraphicsCaptureItemInterop,
            RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
        },
    },
    core::{Interface, factory},
};
use windows_sys::Win32::{System::Threading::GetCurrentProcessId, UI::WindowsAndMessaging::*};

#[derive(Clone, Copy, PartialEq)]
pub struct GameWindow {
    handle: usize,
    thread: u32,
}

// LARP 1.2.5 stores the subclass procedure in a private map. The title
// registers an ANSI class. Its original class procedure still belongs to
// the mapped game even after the runner subclasses the window.
fn title_proc(address: usize, base: usize) -> bool {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_IMAGE, MEMORY_BASIC_INFORMATION, VirtualQuery};
    let mut mem = MEMORY_BASIC_INFORMATION::default();
    base != 0
        && address != 0
        && unsafe { VirtualQuery(address as _, &mut mem, size_of::<MEMORY_BASIC_INFORMATION>()) } != 0
        && mem.State == MEM_COMMIT
        && mem.Type == MEM_IMAGE
        && mem.AllocationBase as usize == base
}

pub fn foreground() -> Option<GameWindow> {
    // VODKA tags the title window with larp.wndproc. A runner-created
    // presentation window, when used instead, has class "larp".
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0;
        let thread = GetWindowThreadProcessId(hwnd, &mut pid);
        if hwnd.is_null()
            || thread == 0
            || pid != GetCurrentProcessId()
            || GetAncestor(hwnd, GA_ROOT) != hwnd
            || IsWindowVisible(hwnd) == 0
            || IsIconic(hwnd) != 0
        {
            return None;
        }
        let mut name = [0u16; 64];
        let n = GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32);
        let host = n == 4 && name[..4].iter().copied().eq("larp".encode_utf16());
        let prop = GetPropW(hwnd, windows_sys::w!("larp.wndproc"));
        if !host && prop.is_null() && !title_proc(GetClassLongPtrA(hwnd, GCLP_WNDPROC), crate::rva::base()) {
            return None;
        }
        Some(GameWindow {
            handle: hwnd as usize,
            thread,
        })
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

fn crop(width: u32, height: u32) -> Option<D3D11_BOX> {
    if !(320..=16384).contains(&width) || !(320..=16384).contains(&height) {
        return None;
    }
    let w = (height * 2 / 5).min(width);
    let left = (width - w) / 2;
    let top = (height - 2 * w) / 2;
    Some(D3D11_BOX {
        left,
        top,
        front: 0,
        right: left + w,
        bottom: top + 2 * w,
        back: 1,
    })
}

fn sample(src: &[u8], pitch: usize, w: usize, h: usize) -> Option<Vec<[u8; 3]>> {
    if w == 0 || h != 2 * w || pitch < w * 4 || pitch.checked_mul(h)? > src.len() {
        return None;
    }
    let mut out = Vec::with_capacity(W * H);
    for y in 0..H {
        let row = ((2 * y + 1) * h / (2 * H)) * pitch;
        for x in 0..W {
            let p = row + ((2 * x + 1) * w / (2 * W)) * 4;
            out.push([src[p + 2], src[p + 1], src[p]]);
        }
    }
    // A protected or blank surface must not replace a good portrait.
    out.iter().any(|p| p.iter().any(|&v| v > 8)).then_some(out)
}

/// Runs on a fresh mod worker. Close the session before encoding or writing anything.
pub fn capture(target: GameWindow) -> Option<Vec<[u8; 3]>> {
    if foreground() != Some(target) {
        return None;
    }
    unsafe { RoInitialize(RO_INIT_MULTITHREADED).ok()? };
    let _apartment = Apartment;
    if !GraphicsCaptureSession::IsSupported().ok()? {
        return None;
    }
    let interop: IGraphicsCaptureItemInterop = factory::<GraphicsCaptureItem, _>().ok()?;
    if foreground() != Some(target) {
        return None;
    }
    let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(HWND(target.handle as _)).ok()? };
    if foreground() != Some(target) {
        return None;
    }
    let size = item.Size().ok()?;
    crop(size.Width as u32, size.Height as u32)?;
    let (mut device, mut context) = (None, None);
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .ok()?
    };
    let (device, context) = (device?, context?);
    let dxgi: IDXGIDevice = device.cast().ok()?;
    let winrt = winrt_device(&dxgi)?;
    let pool =
        Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 1, size)
            .ok()?;
    let session = pool.CreateCaptureSession(&item).ok()?;
    let result = (|| {
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIncludeSecondaryWindows(false);
        if foreground() != Some(target) {
            return None;
        }
        session.StartCapture().ok()?;
        let start = Instant::now();
        let frame = loop {
            if foreground() != Some(target) || start.elapsed() > Duration::from_millis(650) {
                return None;
            }
            if let Ok(frame) = pool.TryGetNextFrame() {
                break frame;
            }
            std::thread::sleep(Duration::from_millis(6));
        };
        if frame.ContentSize().ok()? != size || foreground() != Some(target) {
            return None;
        }
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface().ok()?.cast().ok()?;
        let tex: ID3D11Texture2D = unsafe { access.GetInterface().ok()? };
        let pixels = read_crop(&device, &context, &tex, size.Width as u32, size.Height as u32);
        let _ = frame.Close();
        pixels
    })();
    let _ = session.Close();
    let _ = pool.Close();
    if foreground() != Some(target) {
        return None;
    }
    result
}

/// `d3d11.dll`'s `CreateDirect3D11DeviceFromDXGIDevice`, looked up when a photo is taken
/// rather than imported. As an import it kept all of `bbc_mods.dll` from loading where
/// `d3d11.dll` does not have it: DXVK's and Wine's own `d3d11.dll` under Proton and Wine on
/// Linux export no WinRT interop. Looked up, only the photo is skipped there.
fn winrt_device(dxgi: &IDXGIDevice) -> Option<IDirect3DDevice> {
    use windows::core::IInspectable;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    type Create =
        unsafe extern "system" fn(*mut std::ffi::c_void, *mut *mut std::ffi::c_void) -> windows::core::HRESULT;
    // Already loaded: `D3D11CreateDevice` above is imported from it.
    let module = unsafe { GetModuleHandleW(windows_sys::w!("d3d11.dll")) };
    if module.is_null() {
        return None;
    }
    let proc = unsafe { GetProcAddress(module, b"CreateDirect3D11DeviceFromDXGIDevice\0".as_ptr()) }?;
    // SAFETY: the documented signature, HRESULT (IDXGIDevice*, IInspectable**).
    let create: Create = unsafe { std::mem::transmute(proc) };
    let mut out = std::ptr::null_mut();
    unsafe { create(dxgi.as_raw(), &mut out) }.ok().ok()?;
    if out.is_null() {
        return None;
    }
    // SAFETY: an owned IInspectable reference handed back by the call above.
    unsafe { IInspectable::from_raw(out) }.cast().ok()
}

fn read_crop(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    width: u32,
    height: u32,
) -> Option<Vec<[u8; 3]>> {
    let region = crop(width, height)?;
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { tex.GetDesc(&mut desc) };
    if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
        || desc.Width != width
        || desc.Height != height
        || desc.SampleDesc.Count != 1
    {
        return None;
    }
    desc.Width = region.right - region.left;
    desc.Height = region.bottom - region.top;
    desc.Usage = D3D11_USAGE_STAGING;
    desc.BindFlags = 0;
    desc.MiscFlags = 0;
    desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    let mut stage = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut stage)).ok()? };
    let stage = stage?;
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // Only the portrait crop reaches CPU memory. The staging texture is
    // owned by this worker and remains mapped for the duration of sample().
    unsafe {
        context.CopySubresourceRegion(&stage, 0, 0, 0, 0, tex, 0, Some(&region));
        context.Map(&stage, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).ok()?;
    }
    let pitch = mapped.RowPitch as usize;
    let (w, h) = (desc.Width as usize, desc.Height as usize);
    let pixels = if mapped.pData.is_null() || pitch > 131072 || pitch < w * 4 {
        None
    } else {
        let src = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * h) };
        sample(src, pitch, w, h)
    };
    unsafe { context.Unmap(&stage, 0) };
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn class_procedure_must_belong_to_the_mapped_title() {
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        let image = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
        let own = title_proc as *const () as usize;
        assert!(title_proc(own, image));
        assert!(!title_proc(own, 0));
        assert!(!title_proc(0, image));
        assert!(!title_proc(
            own,
            unsafe { GetModuleHandleW(windows_sys::w!("kernel32.dll")) } as usize
        ));
        assert!(!title_proc(std::ptr::addr_of!(image) as usize, image));
    }
    // Exercise the real copy, readback and resample path with a known D3D
    // surface. WARP needs no interactive desktop or foreground window.
    #[test]
    #[ignore = "requires the Windows D3D11 software driver"]
    fn readback_excludes_every_pixel_outside_the_portrait() {
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .unwrap();
        }
        let (device, context) = (device.unwrap(), context.unwrap());
        let mut desc = D3D11_TEXTURE2D_DESC {
            Width: 640,
            Height: 400,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        desc.SampleDesc.Count = 1;
        let mut data = vec![[0u8, 0, 255, 255]; 640 * 400];
        for y in 40..360 {
            data[y * 640 + 240..y * 640 + 400].fill(if y < 200 { [0, 255, 0, 255] } else { [255, 0, 0, 255] });
        }
        let initial = D3D11_SUBRESOURCE_DATA {
            pSysMem: data.as_ptr().cast(),
            SysMemPitch: 640 * 4,
            SysMemSlicePitch: 0,
        };
        let mut texture = None;
        unsafe {
            device
                .CreateTexture2D(&desc, Some(&initial), Some(&mut texture))
                .unwrap()
        };
        let texture = texture.unwrap();
        assert!(read_crop(&device, &context, &texture, 641, 400).is_none());
        let rgb = read_crop(&device, &context, &texture, 640, 400).unwrap();
        assert_eq!(rgb.len(), W * H);
        assert!(rgb[..W * H / 2].iter().all(|&p| p == [0, 255, 0]));
        assert!(rgb[W * H / 2..].iter().all(|&p| p == [0, 0, 255]));
    }

    #[test]
    fn only_centered_portrait_region_is_read() {
        let b = crop(2560, 1440).unwrap();
        assert_eq!((b.left, b.top, b.right, b.bottom), (992, 144, 1568, 1296));
        assert!(crop(1, 20).is_none());
        assert!(crop(320, u32::MAX).is_none());
    }
    #[test]
    fn pitch_order_and_blank_frames() {
        let mut src = vec![0u8; 24];
        assert!(sample(&src, 12, 1, 2).is_none());
        src[..4].copy_from_slice(&[4, 45, 77, 255]);
        src[12..16].copy_from_slice(&[199, 5, 9, 255]);
        let out = sample(&src, 12, 1, 2).unwrap();
        assert_eq!(out[0], [77, 45, 4]);
        assert_eq!(out[W * H - 1], [9, 5, 199]);
        assert!(sample(&src[..16], 12, 1, 2).is_none());
    }
}
