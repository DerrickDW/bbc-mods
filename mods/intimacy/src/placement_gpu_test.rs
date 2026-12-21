//! Opt-in readback of the actual D3D12 pipeline, using an unpresented composition
//! swap chain. This test never loads the game, installs hooks or creates a window.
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
        let exec: FnExecuteCommandLists = std::mem::transmute(vtbl_slot(r.queue, 10));
        exec(r.queue, 1, &cl);
        r.next_fence += 1;
        check(queue_signal(r.queue, r.fence, r.next_fence));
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
        r.draw_batch(r.queue, &camera(), batch).unwrap();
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

#[test]
#[ignore = "requires a Windows D3D12 adapter"]
fn moving_plane_gpu_readback() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("climax/ocum");
    let assets = load_ocum_assets_from_dir(&dir).unwrap();
    let extents = assets.meshes.each_ref().map(|m| m.extent);
    let frames = samples(&extents);
    let mut raw = Vec::with_capacity(BYTES * frames.len());
    unsafe {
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
        let make_chain: unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *const DxgiSwapChainDesc1,
            *mut c_void,
            *mut *mut c_void,
        ) -> i32 = std::mem::transmute(vtbl_slot(fac, 24));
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
            buffer_count: 2,
            scaling: 0,
            swap_effect: 3,
            alpha_mode: 3,
            flags: 0,
        };
        let mut sc = null_mut();
        check(make_chain(fac, queue, &sc_desc, null_mut(), &mut sc));
        ORIG_EXEC_CMD_LISTS.store(vtbl_slot(queue, 10), Ordering::Release);
        FN_SERIALIZE_ROOT_SIG.store(
            D3D12SerializeRootSignature as *const () as usize,
            Ordering::Release,
        );
        let mut renderer = D3D12OcumRenderer::create(sc, queue, &assets).unwrap();
        let readback = create_buffer(dev, 3, BYTES as u64, D3D12_RESOURCE_STATE_COPY_DEST).unwrap();
        for (batch, _) in &frames {
            raw.extend(read_frame(&mut renderer, readback, batch));
        }
        drop(renderer);
        com_release(readback);
        com_release(sc);
        com_release(fac);
        com_release(queue);
        com_release(dev);
        ORIG_EXEC_CMD_LISTS.store(0, Ordering::Release);
        FN_SERIALIZE_ROOT_SIG.store(0, Ordering::Release);
        RENDERER_READY.store(false, Ordering::Release);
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
