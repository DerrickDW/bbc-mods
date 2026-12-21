//! Opt-in D3D12 integration test. Installs the DXGI hooks inside the test process,
//! exercises a hidden HWND swap chain, then reads back an offscreen composition chain.
use super::*;
use crate::climax::placement_tests::{camera, samples};

const W: u32 = 640;
const H: u32 = 360;
const BYTES: usize = (W * H * 4) as usize;

#[link(name = "d3d12")]
unsafe extern "system" {
    fn D3D12CreateDevice(
        adapter: *mut c_void,
        level: u32,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> i32;
    fn D3D12SerializeRootSignature(
        desc: *const D3D12RootSignatureDesc,
        version: u32,
        blob: *mut *mut c_void,
        error: *mut *mut c_void,
    ) -> i32;
}
#[link(name = "dxgi")]
unsafe extern "system" {
    fn CreateDXGIFactory1(iid: *const Guid, out: *mut *mut c_void) -> i32;
}

fn check(hr: i32) {
    assert!(hr >= 0, "D3D12 readback failed, HRESULT {hr:#x}");
}

unsafe fn commands(r: &mut D3D12OcumRenderer, record: impl FnOnce(*mut c_void)) {
    unsafe {
        let alloc = create_command_allocator(r.device).unwrap();
        let cl = create_command_list(r.device, alloc).unwrap();
        record(cl);
        let close: unsafe extern "system" fn(*mut c_void) -> i32 =
            std::mem::transmute(vtbl_slot(cl, 9));
        check(close(cl));
        execute_list(r.queue.as_raw(), cl);
        r.next_fence += 1;
        check(queue_signal(r.queue.as_raw(), r.fence, r.next_fence));
        check(fence_set_event_on_completion(
            r.fence,
            r.next_fence,
            r.fence_event,
        ));
        assert_eq!(WaitForSingleObject(r.fence_event, 10_000), 0);
        com_release(cl);
        com_release(alloc);
    }
}

unsafe fn read_frame(
    r: &mut D3D12OcumRenderer,
    readback: *mut c_void,
    batch: &OcumRenderBatch,
) -> Vec<u8> {
    unsafe {
        let bb = r.backbuffers[0];
        let rtv = heap_cpu_start(r.rtv_heap);
        commands(r, |cl| {
            let clear: unsafe extern "system" fn(
                *mut c_void,
                D3D12CpuDescriptorHandle,
                *const f32,
                u32,
                *const D3D12Rect,
            ) = std::mem::transmute(vtbl_slot(cl, 48));
            cmd_barrier(
                cl,
                bb,
                D3D12_RESOURCE_STATE_PRESENT,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            );
            clear(cl, rtv, [0.0, 0.0, 0.0, 1.0].as_ptr(), 0, null());
            cmd_barrier(
                cl,
                bb,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_PRESENT,
            );
        });
        r.draw_batch(&camera(), batch).unwrap();
        commands(r, |cl| {
            let copy: unsafe extern "system" fn(
                *mut c_void,
                *const D3D12TextureCopyLocation,
                u32,
                u32,
                u32,
                *const D3D12TextureCopyLocation,
                *const c_void,
            ) = std::mem::transmute(vtbl_slot(cl, 16));
            let src = D3D12TextureCopyLocation {
                resource: bb,
                ty: 0,
                _pad: 0,
                u: D3D12TextureCopyUnion {
                    subresource_index: 0,
                },
            };
            let dst = D3D12TextureCopyLocation {
                resource: readback,
                ty: 1,
                _pad: 0,
                u: D3D12TextureCopyUnion {
                    placed_footprint: D3D12PlacedSubresourceFootprint {
                        offset: 0,
                        _pad: 0,
                        footprint: D3D12SubresourceFootprint {
                            format: DXGI_FORMAT_R8G8B8A8_UNORM,
                            width: W,
                            height: H,
                            depth: 1,
                            row_pitch: W * 4,
                        },
                    },
                },
            };
            const COPY_SOURCE: u32 = 0x800;
            cmd_barrier(cl, bb, D3D12_RESOURCE_STATE_PRESENT, COPY_SOURCE);
            copy(cl, &dst, 0, 0, 0, &src, null());
            cmd_barrier(cl, bb, COPY_SOURCE, D3D12_RESOURCE_STATE_PRESENT);
        });
        let map: unsafe extern "system" fn(
            *mut c_void,
            u32,
            *const D3D12Range,
            *mut *mut c_void,
        ) -> i32 = std::mem::transmute(vtbl_slot(readback, 8));
        let mut ptr = null_mut();
        check(map(
            readback,
            0,
            &D3D12Range {
                begin: 0,
                end: BYTES,
            },
            &mut ptr,
        ));
        let pixels = std::slice::from_raw_parts(ptr.cast::<u8>(), BYTES).to_vec();
        resource_unmap(readback);
        pixels
    }
}

// Match the reported 1920x1080, RGBA8, six-buffer setup. Use a separate
// factory as the host does and exercise the real Present and ResizeBuffers1.
unsafe fn present_six_buffers(
    queue: &ID3D12CommandQueue,
    other: *mut c_void,
    assets: &OcumAssets,
    batch: &OcumRenderBatch,
) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Direct3D12::ID3D12Device;
    use windows::Win32::Graphics::Dxgi::{self, Common};
    use windows::core::IUnknown;
    unsafe {
        let hwnd = CreateWindowExW(
            0,
            wide_z("STATIC").as_ptr(),
            wide_z("visf-test").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            320,
            180,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!hwnd.is_null());
        let factory: Dxgi::IDXGIFactory2 = Dxgi::CreateDXGIFactory2(Default::default()).unwrap();
        let desc = Dxgi::DXGI_SWAP_CHAIN_DESC1 {
            Width: 1920,
            Height: 1080,
            Format: Common::DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: Common::DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: Dxgi::DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 6,
            SwapEffect: Dxgi::DXGI_SWAP_EFFECT_FLIP_DISCARD,
            ..Default::default()
        };
        let sc: Dxgi::IDXGISwapChain3 = factory
            .CreateSwapChainForHwnd(queue, HWND(hwnd), &desc, None, None)
            .unwrap()
            .cast()
            .unwrap();
        let owner = present_queue::get(sc.as_raw()).unwrap();
        assert_eq!(&owner, queue);
        // Exercise real startup frames before VISF owns either Present path.
        let startup = [vtbl_slot(sc.as_raw(), 8), vtbl_slot(sc.as_raw(), 22)];
        for _ in 0..6 {
            sc.Present(1, Default::default()).ok().unwrap();
        }
        assert_eq!(ORIG_PRESENT.load(Ordering::Acquire), 0);
        assert_eq!(ORIG_PRESENT1.load(Ordering::Acquire), 0);
        assert!(!is_ready());

        // Rebinding before a scene must be tracked without touching Present.
        let replacement = IUnknown::from_raw_borrowed(&other).unwrap();
        let queues = [(); 6].map(|_| Some(replacement.clone()));
        sc.ResizeBuffers1(
            6,
            1920,
            1080,
            desc.Format,
            Default::default(),
            [1; 6].as_ptr(),
            queues.as_ptr(),
        )
        .unwrap();
        assert_eq!(present_queue::get(sc.as_raw()).unwrap().as_raw(), other);
        let queues = [(); 6].map(|_| Some(queue.cast::<IUnknown>().unwrap()));
        sc.ResizeBuffers1(
            6,
            1920,
            1080,
            desc.Format,
            Default::default(),
            [1; 6].as_ptr(),
            queues.as_ptr(),
        )
        .unwrap();
        assert_eq!(present_queue::get(sc.as_raw()).unwrap(), owner);
        assert_eq!(vtbl_slot(sc.as_raw(), 8), startup[0]);
        assert_eq!(vtbl_slot(sc.as_raw(), 22), startup[1]);
        on_scene_start();
        on_scene_start();
        assert_eq!(ORIG_PRESENT.load(Ordering::Acquire), startup[0]);
        assert_eq!(ORIG_PRESENT1.load(Ordering::Acquire), startup[1]);
        let mut renderer = D3D12OcumRenderer::create(sc.as_raw(), owner, assets).unwrap();
        let mut seen = [false; 6];
        for _ in 0..18 {
            seen[sc.GetCurrentBackBufferIndex() as usize] = true;
            renderer.draw_batch(&camera(), batch).unwrap();
            sc.Present(0, Default::default()).ok().unwrap();
        }
        assert!(seen.into_iter().all(|used| used));
        assert!(is_ready());
        drop(renderer);
        let replacement = IUnknown::from_raw_borrowed(&other).unwrap();
        let queues = [Some(replacement.clone()), Some(replacement.clone())];
        sc.ResizeBuffers1(
            2,
            W,
            H,
            desc.Format,
            Default::default(),
            [1; 2].as_ptr(),
            queues.as_ptr(),
        )
        .unwrap();
        let new_owner = present_queue::get(sc.as_raw()).unwrap();
        assert_eq!(new_owner.as_raw(), other);
        let mut renderer = D3D12OcumRenderer::create(sc.as_raw(), new_owner, assets).unwrap();
        renderer.draw_batch(&camera(), batch).unwrap();
        sc.Present(0, Default::default()).ok().unwrap();
        drop(renderer);
        sc.GetDevice::<ID3D12Device>()
            .unwrap()
            .GetDeviceRemovedReason()
            .unwrap();
        drop(sc);
        DestroyWindow(hwnd);
    }
}

#[test]
#[ignore = "requires a Windows D3D12 adapter"]
fn moving_plane_gpu_readback() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("climax/ocum");
    let assets = load_ocum_assets_from_dir(&dir).unwrap();
    let extents = assets.meshes.each_ref().map(|m| m.extent);
    let frames = samples(&extents);
    let mut raw = Vec::with_capacity(BYTES * frames.len());
    unsafe {
        use windows::Win32::Graphics::Direct3D12::{
            D3D12_MESSAGE, D3D12_MESSAGE_SEVERITY_ERROR, D3D12GetDebugInterface, ID3D12Debug,
            ID3D12InfoQueue,
        };
        let debug = std::env::var_os("VISF_D3D12_DEBUG").is_some();
        if debug {
            let mut layer = None;
            D3D12GetDebugInterface::<ID3D12Debug>(&mut layer).unwrap();
            layer.unwrap().EnableDebugLayer();
        }
        let mut dev = null_mut();
        check(D3D12CreateDevice(
            null_mut(),
            D3D_FEATURE_LEVEL_11_0,
            &IID_ID3D12_DEVICE,
            &mut dev,
        ));
        let mut queue = null_mut();
        let make_queue: unsafe extern "system" fn(
            *mut c_void,
            *const D3D12CommandQueueDesc,
            *const Guid,
            *mut *mut c_void,
        ) -> i32 = std::mem::transmute(vtbl_slot(dev, 8));
        let desc = D3D12CommandQueueDesc {
            ty: D3D12_COMMAND_LIST_TYPE_DIRECT,
            priority: 0,
            flags: 0,
            node_mask: 0,
        };
        check(make_queue(
            dev,
            &desc,
            &IID_ID3D12_COMMAND_QUEUE,
            &mut queue,
        ));
        let mut fac = null_mut();
        check(CreateDXGIFactory1(&IID_IDXGI_FACTORY2, &mut fac));
        type MakeChain = unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *const DxgiSwapChainDesc1,
            *mut c_void,
            *mut *mut c_void,
        ) -> i32;
        let make_chain: MakeChain = std::mem::transmute(vtbl_slot(fac, 24));
        let sc_desc = DxgiSwapChainDesc1 {
            width: W,
            height: H,
            format: DXGI_FORMAT_R8G8B8A8_UNORM,
            stereo: 0,
            sample_desc: DxgiSampleDesc {
                count: 1,
                quality: 0,
            },
            buffer_usage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            buffer_count: 6,
            scaling: 0,
            swap_effect: 3,
            alpha_mode: 3,
            flags: 0,
        };
        let mut sc = null_mut();
        check(make_chain(fac, queue, &sc_desc, null_mut(), &mut sc));
        // A chain that predates installation must never borrow the next queue seen.
        assert!(present_queue::get(sc).is_none());
        com_release(sc);
        install_queue_capture(CreateDXGIFactory1).unwrap();
        let make_chain: MakeChain = std::mem::transmute(vtbl_slot(fac, 24));
        check(make_chain(fac, queue, &sc_desc, null_mut(), &mut sc));
        // #95: the last DIRECT queue to submit can be unrelated to this chain.
        let mut other = null_mut();
        check(make_queue(
            dev,
            &desc,
            &IID_ID3D12_COMMAND_QUEUE,
            &mut other,
        ));
        let mut other_sc = null_mut();
        check(make_chain(fac, other, &sc_desc, null_mut(), &mut other_sc));
        for q in [queue, other] {
            let alloc = create_command_allocator(dev).unwrap();
            let list = create_command_list(dev, alloc).unwrap();
            let close: unsafe extern "system" fn(*mut c_void) -> i32 =
                std::mem::transmute(vtbl_slot(list, 9));
            check(close(list));
            execute_list(q, list);
            let fence = create_fence(dev).unwrap();
            check(queue_signal(q, fence, 1));
            check(fence_set_event_on_completion(fence, 1, null_mut()));
            com_release(list);
            com_release(alloc);
            com_release(fence);
        }
        let owner = present_queue::get(sc).unwrap();
        assert_eq!(owner.as_raw(), queue);
        assert_eq!(present_queue::get(other_sc).unwrap().as_raw(), other);
        present_queue::rebind(other_sc, 2, [queue, other].as_ptr());
        assert!(present_queue::get(other_sc).is_none());
        present_queue::rebind(other_sc, 6, [other; 6].as_ptr());
        assert_eq!(present_queue::get(other_sc).unwrap().as_raw(), other);
        com_release(other_sc);
        FN_SERIALIZE_ROOT_SIG.store(
            D3D12SerializeRootSignature as *const () as usize,
            Ordering::Release,
        );
        // Reproduce the first logged submission with deterministic fixture data.
        let batch = OcumRenderBatch {
            meshes: [vec![frames[0].0.meshes[0][0]; 2], vec![], vec![]],
            sprites: frames[11]
                .0
                .sprites
                .iter()
                .copied()
                .cycle()
                .take(57)
                .collect(),
        };
        present_six_buffers(&owner, other, &assets, &batch);
        com_release(other);
        let mut renderer = D3D12OcumRenderer::create(sc, owner, &assets).unwrap();
        let readback = create_buffer(dev, 3, BYTES as u64, D3D12_RESOURCE_STATE_COPY_DEST).unwrap();
        for (batch, _) in &frames {
            raw.extend(read_frame(&mut renderer, readback, batch));
        }
        drop(renderer);
        com_release(readback);
        com_release(sc);
        com_release(fac);
        com_release(queue);
        if debug {
            let info = windows::core::IUnknown::from_raw_borrowed(&dev)
                .unwrap()
                .cast::<ID3D12InfoQueue>()
                .unwrap();
            for i in 0..info.GetNumStoredMessagesAllowedByRetrievalFilter() {
                let mut bytes = 0;
                info.GetMessage(i, None, &mut bytes).unwrap();
                let mut mem = vec![0u64; bytes.div_ceil(8)];
                let msg = mem.as_mut_ptr().cast::<D3D12_MESSAGE>();
                info.GetMessage(i, Some(msg), &mut bytes).unwrap();
                let description = CStr::from_ptr((*msg).pDescription.cast());
                eprintln!("D3D12: {description:?}");
                assert!(
                    (*msg).Severity.0 > D3D12_MESSAGE_SEVERITY_ERROR.0,
                    "{description:?}"
                );
            }
        }
        com_release(dev);
        FN_SERIALIZE_ROOT_SIG.store(0, Ordering::Release);
    }
    if let Some(path) = std::env::var_os("VISF_PLACEMENT_READBACK") {
        fs::write(path, &raw).unwrap();
    }
    let focal = H as f32 / (2.0 * (camera().fov_deg.to_radians() * 0.5).tan());
    for (i, ((batch, expected), pixels)) in frames.iter().zip(raw.chunks_exact(BYTES)).enumerate() {
        let p = expected.sub(camera().pos);
        let x = W as f32 * 0.5 + focal * p.x / p.y;
        let y = H as f32 * 0.5 - focal * p.z / p.y;
        let mut nearest = f32::INFINITY;
        let mut count = 0;
        for (j, rgba) in pixels.chunks_exact(4).enumerate() {
            if rgba[0] > 16 {
                let dx = (j % W as usize) as f32 + 0.5 - x;
                let dy = (j / W as usize) as f32 + 0.5 - y;
                nearest = nearest.min(dx.hypot(dy));
                count += 1;
            }
        }
        eprintln!("frame {:02}: pixels={count} nearest={nearest:.2} px", i + 1);
        // The splash texture contains transparent holes. Its center may be unlit.
        let tolerance = if batch.sprites.is_empty() { 3.0 } else { 8.0 };
        assert!(
            count > 0 && nearest < tolerance,
            "frame {} missed target",
            i + 1
        );
    }
}
