//! Universal D3D12 overlay renderer for Skyrim **OCum Ascended** 3D cumshot meshes & splatters.
//!
//! Works transparently on BOTH **VODKA** (`vodka.exe`) and **LARP** (`larp.exe`) with zero
//! per-build offsets and zero GPU cost when idle:
//! - Discovers the process's live `IDXGISwapChain` (`Present`, `Present1`, `ResizeBuffers`,
//!   `ResizeBuffers1`) and `ID3D12CommandQueue` (`ExecuteCommandLists`) COM vtables via a short-lived
//!   hidden dummy swapchain once `d3d12.dll` + `dxgi.dll` are loaded.
//! - Fast path when `!climax::has_active_visuals()` is a single relaxed atomic load.
//! - When active, renders real sculpted Skyrim OCum `DropL`/`DropM`/`DropS` 3D meshes into a
//!   matched `D32_FLOAT` self-occlusion depth buffer, followed by depth-sorted `CumDrops4x4`
//!   droplets and bone-anchored `DecalCumSplash` + `DecalCumSplash_n` glossy milky splatters.
//!
//! Every COM vtable index, GUID, struct size, and enum value is verified directly against Windows
//! SDK `10.0.26100.0` (`d3d12.h`, `dxgi.h`, `dxgi1_2.h`, `dxgi1_4.h`).

use std::cell::Cell;
use std::ffi::{CStr, c_void};
use std::fs;
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(
        event_attributes: *const c_void,
        manual_reset: i32,
        initial_state: i32,
        name: *const u16,
    ) -> HANDLE;
}
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WS_OVERLAPPEDWINDOW,
};

use crate::camera::LiveCamera;
use crate::climax::{MeshInstanceGpu, OcumRenderBatch, SpriteInstanceGpu};
use crate::math::Vec3;

// ============================================================================
// Embedded Compiled HLSL SM 5.0 DXBC Shaders (`src/shaders/ocum.hlsl`)
// ============================================================================

const VS_MESH_DXBC: &[u8] = include_bytes!("shaders/ocum_mesh_vs.dxbc");
const PS_MESH_DXBC: &[u8] = include_bytes!("shaders/ocum_mesh_ps.dxbc");
const VS_SPRITE_DXBC: &[u8] = include_bytes!("shaders/ocum_sprite_vs.dxbc");
const PS_SPRITE_DXBC: &[u8] = include_bytes!("shaders/ocum_sprite_ps.dxbc");

// ============================================================================
// Upload Buffer Layout Constants (256-byte CBV aligned, per backbuffer slot)
// ============================================================================

const MAX_MESH_INSTANCES: usize = 64;
const MAX_SPRITE_INSTANCES: usize = crate::climax::SPRITE_CAPACITY;
const MAX_BACKBUFFERS: usize = 8;

const OFF_FRAME_CB: usize = 0;
const OFF_MESH_INST: usize = 256; // 256-byte aligned
const OFF_SPRITE_INST: usize = OFF_MESH_INST + MAX_MESH_INSTANCES * size_of::<MeshInstanceGpu>();
const FRAME_UPLOAD_STRIDE: usize =
    ((OFF_SPRITE_INST + MAX_SPRITE_INSTANCES * size_of::<SpriteInstanceGpu>()) + 255) & !255;

#[repr(C)]
#[derive(Clone, Copy)]
struct FrameCbGpu {
    view_proj: [[f32; 4]; 4],
    cam_pos: [f32; 4],
    light_dir: [f32; 4],
}

const _: () = assert!(size_of::<FrameCbGpu>() == 96);
const _: () = assert!(size_of::<MeshInstanceGpu>() == 64);
const _: () = assert!(size_of::<SpriteInstanceGpu>() == 80);

// ============================================================================
// Binary OCum Asset Pack Loader (`ocum_meshes.bin` + `ocum_textures.bin`)
// ============================================================================

#[derive(Clone, Debug)]
struct OcumMeshData {
    /// Interleaved 8-float vertices (`px, py, pz, nx, ny, nz, u, v` = 32 bytes/vert).
    vertex_bytes: Vec<u8>,
    index_bytes: Vec<u8>,
    index_count: u32,
    extent: MeshExtent,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct MeshExtent {
    pub tip: Vec3,
    pub length: f32,
}

fn mesh_extent(vertices: &[u8]) -> Option<MeshExtent> {
    // The assets are centered on Y and the smaller meshes are also offset on X/Z.
    // Measure the authored leading vertex, rather than assuming a centered pivot.
    let mut min_y = f32::INFINITY;
    let mut tip = Vec3::new(0.0, f32::NEG_INFINITY, 0.0);
    for v in vertices.chunks_exact(32) {
        let xyz = |i: usize| f32::from_le_bytes(v[i..i + 4].try_into().unwrap());
        let p = Vec3::new(xyz(0), xyz(4), xyz(8));
        if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
            return None;
        }
        min_y = min_y.min(p.y);
        if p.y > tip.y {
            tip = p;
        }
    }
    let length = tip.y - min_y;
    (length.is_finite() && length > 0.0).then_some(MeshExtent { tip, length })
}

#[derive(Clone, Debug)]
struct OcumTextureData {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    bc7: Vec<u8>,
}

struct OcumAssets {
    /// `[0] = DropL`, `[1] = DropM`, `[2] = DropS`.
    meshes: [OcumMeshData; 3],
    /// `[0] = CumDrops4x4`, `[1] = DecalCumSplash`, `[2] = DecalCumSplash_n`.
    textures: [OcumTextureData; 3],
}

fn parse_ocum_meshes(bytes: &[u8]) -> Result<[OcumMeshData; 3], String> {
    if bytes.len() < 12 || &bytes[0..4] != b"OCMM" {
        return Err("invalid OCMM header".to_owned());
    }
    let ver = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if ver != 1 || count < 3 {
        return Err(format!("unsupported OCMM version={ver} count={count}"));
    }
    let mut off = 12usize;
    let mut out = Vec::with_capacity(3);
    for m_idx in 0..3 {
        if off + 16 > bytes.len() {
            return Err(format!("truncated OCMM mesh {m_idx} header"));
        }
        let vcount = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
        let icount = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap()) as usize;
        off += 16; // vcount, icount, length_m, max_radius_m
        let vbytes = vcount
            .checked_mul(32)
            .ok_or_else(|| "vbytes overflow".to_owned())?;
        let ibytes = icount
            .checked_mul(2)
            .ok_or_else(|| "ibytes overflow".to_owned())?;
        let ipad = if icount % 2 == 1 { 2 } else { 0 };
        if off + vbytes + ibytes + ipad > bytes.len() {
            return Err(format!("truncated OCMM mesh {m_idx} payload"));
        }
        let vertex_bytes = bytes[off..off + vbytes].to_vec();
        off += vbytes;
        let index_bytes = bytes[off..off + ibytes].to_vec();
        off += ibytes + ipad;
        out.push(OcumMeshData {
            extent: mesh_extent(&vertex_bytes).ok_or_else(|| format!("invalid OCMM mesh {m_idx} bounds"))?,
            vertex_bytes,
            index_bytes,
            index_count: icount as u32,
        });
    }
    Ok(out.try_into().unwrap_or_else(|_| unreachable!()))
}

fn parse_ocum_textures(bytes: &[u8]) -> Result<[OcumTextureData; 3], String> {
    if bytes.len() < 12 || &bytes[0..4] != b"OCMT" {
        return Err("invalid OCMT header".to_owned());
    }
    let ver = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if ver != 1 || count < 3 {
        return Err(format!("unsupported OCMT version={ver} count={count}"));
    }
    let mut off = 12usize;
    let mut out = Vec::with_capacity(3);
    for t_idx in 0..3 {
        if off + 8 > bytes.len() {
            return Err(format!("truncated OCMT texture {t_idx} header"));
        }
        let width = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
        let height = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap());
        off += 8;
        let pixel_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| "texture size overflow".to_owned())?;
        if width == 0 || height == 0 || off + pixel_bytes > bytes.len() {
            return Err(format!("truncated OCMT texture {t_idx} ({width}x{height})"));
        }
        let rgba = bytes[off..off + pixel_bytes].to_vec();
        off += pixel_bytes;
        out.push(OcumTextureData { width, height, rgba,bc7:Vec::new() });
    }
    Ok(out.try_into().unwrap_or_else(|_| unreachable!()))
}

fn ocum_dir_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in crate::pack::packs_dir_candidates() {
        if let Some(parent) = p.parent() {
            let d = parent.join("climax").join("ocum");
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    out
}

fn load_ocum_assets_from_dir(dir: &Path) -> Result<OcumAssets, String> {
    let mesh_bytes = fs::read(dir.join("ocum_meshes.bin"))
        .map_err(|e| format!("read ocum_meshes.bin: {e}"))?;
    let tex_bytes = fs::read(dir.join("ocum_textures.bin"))
        .map_err(|e| format!("read ocum_textures.bin: {e}"))?;
    let meshes = parse_ocum_meshes(&mesh_bytes)?;
    let mut textures = parse_ocum_textures(&tex_bytes)?;
    let data=fs::read(dir.join("contact-mask.bc7.linear")).map_err(|e|format!("read contact mask: {e}"))?;
    if data.len()!=87376 || (textures[1].width,textures[1].height)!=(256,256) {
        return Err("expected a 256-square seven-level linear BC7 mask".into())
    }
    textures[1].bc7=data;
    tracing::info!("visf[mesh] loaded BC7 contact mask 256x256 levels=7");
    Ok(OcumAssets { meshes, textures })
}

fn load_ocum_assets() -> Result<(PathBuf, OcumAssets), String> {
    let cands = ocum_dir_candidates();
    for dir in &cands {
        if dir.join("ocum_meshes.bin").is_file() && dir.join("ocum_textures.bin").is_file() {
            return load_ocum_assets_from_dir(dir).map(|a| (dir.clone(), a));
        }
    }
    let searched = cands
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(" | ");
    Err(format!(
        "missing climax\\ocum\\ocum_meshes.bin + ocum_textures.bin (searched: {searched})"
    ))
}

// ============================================================================
// Exact Windows SDK 10.0.26100.0 D3D12 / DXGI ABI Structs, GUIDs & Constants
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const IID_ID3D12_DEVICE: Guid = Guid {
    data1: 0x1898_19F1,
    data2: 0x1DB6,
    data3: 0x4B57,
    data4: [0xBE, 0x54, 0x18, 0x21, 0x33, 0x9B, 0x85, 0xF7],
};
const IID_ID3D12_COMMAND_QUEUE: Guid = Guid {
    data1: 0x0EC8_70A6,
    data2: 0x5D7E,
    data3: 0x4C22,
    data4: [0x8C, 0xFC, 0x5B, 0xAA, 0xE0, 0x76, 0x16, 0xED],
};
const IID_ID3D12_COMMAND_ALLOCATOR: Guid = Guid {
    data1: 0x6102_DEE4,
    data2: 0xAF59,
    data3: 0x4B09,
    data4: [0xB9, 0x99, 0xB4, 0x4D, 0x73, 0xF0, 0x9B, 0x24],
};
const IID_ID3D12_GRAPHICS_COMMAND_LIST: Guid = Guid {
    data1: 0x5B16_0D0F,
    data2: 0xAC1B,
    data3: 0x4185,
    data4: [0x8B, 0xA8, 0xB3, 0xAE, 0x42, 0xA5, 0xA4, 0x55],
};
const IID_ID3D12_DESCRIPTOR_HEAP: Guid = Guid {
    data1: 0x8EFB_471D,
    data2: 0x616C,
    data3: 0x4F49,
    data4: [0x90, 0xF7, 0x12, 0x7B, 0xB7, 0x63, 0xFA, 0x51],
};
const IID_ID3D12_ROOT_SIGNATURE: Guid = Guid {
    data1: 0xC54A_6B66,
    data2: 0x72DF,
    data3: 0x4EE8,
    data4: [0x8B, 0xE5, 0xA9, 0x46, 0xA1, 0x42, 0x92, 0x14],
};
const IID_ID3D12_PIPELINE_STATE: Guid = Guid {
    data1: 0x765A_30F3,
    data2: 0xF624,
    data3: 0x4C6F,
    data4: [0xA8, 0x28, 0xAC, 0xE9, 0x48, 0x62, 0x24, 0x45],
};
const IID_ID3D12_RESOURCE: Guid = Guid {
    data1: 0x6964_42BE,
    data2: 0xA72E,
    data3: 0x4059,
    data4: [0xBC, 0x79, 0x5B, 0x5C, 0x98, 0x04, 0x0F, 0xAD],
};
const IID_ID3D12_FENCE: Guid = Guid {
    data1: 0x0A75_3DCF,
    data2: 0xC4D8,
    data3: 0x4B91,
    data4: [0xAD, 0xF6, 0xBE, 0x5A, 0x60, 0xD9, 0x5A, 0x76],
};
const IID_IDXGI_FACTORY2: Guid = Guid {
    data1: 0x50C8_3A1C,
    data2: 0xE072,
    data3: 0x4C48,
    data4: [0x87, 0xB0, 0x36, 0x30, 0xFA, 0x36, 0xA6, 0xD0],
};
const IID_IDXGI_SWAP_CHAIN3: Guid = Guid {
    data1: 0x94D9_9BDB,
    data2: 0xF1F8,
    data3: 0x4AB0,
    data4: [0xB2, 0x36, 0x7D, 0xA0, 0x17, 0x0E, 0xDA, 0xB1],
};

// D3D12 / DXGI constants (verified against Windows SDK 10.0.26100.0)
const D3D_FEATURE_LEVEL_11_0: u32 = 0xB000;
const D3D_ROOT_SIGNATURE_VERSION_1_0: u32 = 1;
const D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST: u32 = 4;

const DXGI_FORMAT_UNKNOWN: u32 = 0;
const DXGI_FORMAT_R32G32B32A32_FLOAT: u32 = 2;
const DXGI_FORMAT_R32G32B32_FLOAT: u32 = 6;
const DXGI_FORMAT_R32G32_FLOAT: u32 = 16;
const DXGI_FORMAT_BC7_UNORM:u32=98;
const DXGI_FORMAT_R8G8B8A8_UNORM: u32 = 28;
const DXGI_FORMAT_D32_FLOAT: u32 = 40;
const DXGI_FORMAT_R16_UINT: u32 = 57;

const DXGI_USAGE_RENDER_TARGET_OUTPUT: u32 = 0x20;
const DXGI_SWAP_EFFECT_FLIP_DISCARD: i32 = 4;

const D3D12_COMMAND_LIST_TYPE_DIRECT: i32 = 0;
const D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV: i32 = 0;
const D3D12_DESCRIPTOR_HEAP_TYPE_RTV: i32 = 2;
const D3D12_DESCRIPTOR_HEAP_TYPE_DSV: i32 = 3;
const D3D12_DESCRIPTOR_HEAP_FLAG_NONE: u32 = 0;
const D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE: u32 = 1;

const D3D12_HEAP_TYPE_DEFAULT: i32 = 1;
const D3D12_HEAP_TYPE_UPLOAD: i32 = 2;
const D3D12_RESOURCE_DIMENSION_BUFFER: i32 = 1;
const D3D12_RESOURCE_DIMENSION_TEXTURE2D: i32 = 3;
const D3D12_TEXTURE_LAYOUT_UNKNOWN: i32 = 0;
const D3D12_TEXTURE_LAYOUT_ROW_MAJOR: i32 = 1;
const D3D12_RESOURCE_FLAG_NONE: u32 = 0;
const D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL: u32 = 0x2;

const D3D12_RESOURCE_STATE_PRESENT: u32 = 0x0;
const D3D12_RESOURCE_STATE_RENDER_TARGET: u32 = 0x4;
const D3D12_RESOURCE_STATE_DEPTH_WRITE: u32 = 0x10;
const D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE: u32 = 0x80;
const D3D12_RESOURCE_STATE_COPY_DEST: u32 = 0x400;
const D3D12_RESOURCE_STATE_GENERIC_READ: u32 = 0xAC3;
const D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES: u32 = 0xFFFF_FFFF;

const D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING: u32 = 0x1688;
const D3D12_SRV_DIMENSION_TEXTURE2D: i32 = 4;
const D3D12_DSV_DIMENSION_TEXTURE2D: i32 = 3;
const D3D12_CLEAR_FLAG_DEPTH: u32 = 0x1;

const D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT: u32 = 1;
const D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE: i32 = 0;
const D3D12_ROOT_PARAMETER_TYPE_CBV: i32 = 2;
const D3D12_DESCRIPTOR_RANGE_TYPE_SRV: i32 = 0;
const D3D12_SHADER_VISIBILITY_ALL: i32 = 0;
const D3D12_SHADER_VISIBILITY_PIXEL: i32 = 5;

const D3D12_FILTER_MIN_MAG_MIP_LINEAR: i32 = 21;
const D3D12_TEXTURE_ADDRESS_MODE_CLAMP: i32 = 3;
const D3D12_COMPARISON_FUNC_NEVER: i32 = 1;
const D3D12_COMPARISON_FUNC_LESS_EQUAL: i32 = 4;
const D3D12_FILL_MODE_SOLID: i32 = 3;
const D3D12_CULL_MODE_NONE: i32 = 1;
const D3D12_BLEND_ONE: i32 = 2;
const D3D12_BLEND_SRC_ALPHA: i32 = 5;
const D3D12_BLEND_INV_SRC_ALPHA: i32 = 6;
const D3D12_BLEND_OP_ADD: i32 = 1;
const D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE: i32 = 3;

#[repr(C)]
#[derive(Clone, Copy)]
struct DxgiSampleDesc {
    count: u32,
    quality: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DxgiSwapChainDesc1 {
    width: u32,
    height: u32,
    format: u32,
    stereo: i32,
    sample_desc: DxgiSampleDesc,
    buffer_usage: u32,
    buffer_count: u32,
    scaling: i32,
    swap_effect: i32,
    alpha_mode: i32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12CommandQueueDesc {
    ty: i32,
    priority: i32,
    flags: u32,
    node_mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12DescriptorHeapDesc {
    ty: i32,
    num_descriptors: u32,
    flags: u32,
    node_mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12CpuDescriptorHandle {
    ptr: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12GpuDescriptorHandle {
    ptr: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12HeapProperties {
    ty: i32,
    cpu_page_property: i32,
    memory_pool_preference: i32,
    creation_node_mask: u32,
    visible_node_mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12ResourceDesc {
    dimension: i32,
    alignment: u64,
    width: u64,
    height: u32,
    depth_or_array_size: u16,
    mip_levels: u16,
    format: u32,
    sample_desc: DxgiSampleDesc,
    layout: i32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12DepthStencilValue {
    depth: f32,
    stencil: u8,
    _pad: [u8; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12ClearValueDepth {
    format: u32,
    depth_stencil: D3D12DepthStencilValue,
    _pad_union: [u32; 2], // union is 16 bytes (float[4] Color)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12ResourceTransitionBarrier {
    resource: *mut c_void,
    subresource: u32,
    state_before: u32,
    state_after: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12ResourceBarrier {
    ty: i32,
    flags: u32,
    transition: D3D12ResourceTransitionBarrier,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12Tex2dSrv {
    most_detailed_mip: u32,
    mip_levels: u32,
    plane_slice: u32,
    resource_min_lod_clamp: f32,
    _pad: [u32; 2], // union size is 24 bytes
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12ShaderResourceViewDesc {
    format: u32,
    view_dimension: i32,
    shader_4_component_mapping: u32,
    _pad: u32,
    tex2d: D3D12Tex2dSrv,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12DepthStencilViewDesc {
    format: u32,
    view_dimension: i32,
    flags: u32,
    mip_slice: u32,
    _pad: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12DescriptorRange {
    range_type: i32,
    num_descriptors: u32,
    base_shader_register: u32,
    register_space: u32,
    offset_in_descriptors_from_table_start: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12RootDescriptorTable {
    num_descriptor_ranges: u32,
    _pad: u32,
    descriptor_ranges: *const D3D12DescriptorRange,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12RootDescriptor {
    shader_register: u32,
    register_space: u32,
    _pad: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
union D3D12RootParamUnion {
    table: D3D12RootDescriptorTable,
    descriptor: D3D12RootDescriptor,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12RootParameter {
    parameter_type: i32,
    _pad: u32,
    u: D3D12RootParamUnion,
    shader_visibility: i32,
    _pad2: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12StaticSamplerDesc {
    filter: i32,
    address_u: i32,
    address_v: i32,
    address_w: i32,
    mip_lod_bias: f32,
    max_anisotropy: u32,
    comparison_func: i32,
    border_color: i32,
    min_lod: f32,
    max_lod: f32,
    shader_register: u32,
    register_space: u32,
    shader_visibility: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12RootSignatureDesc {
    num_parameters: u32,
    _pad: u32,
    parameters: *const D3D12RootParameter,
    num_static_samplers: u32,
    _pad2: u32,
    static_samplers: *const D3D12StaticSamplerDesc,
    flags: u32,
    _pad3: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12ShaderBytecode {
    bytecode: *const c_void,
    length: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12StreamOutputDesc {
    so_declaration: *const c_void,
    num_entries: u32,
    _pad: u32,
    buffer_strides: *const u32,
    num_strides: u32,
    rasterized_stream: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12RenderTargetBlendDesc {
    blend_enable: i32,
    logic_op_enable: i32,
    src_blend: i32,
    dest_blend: i32,
    blend_op: i32,
    src_blend_alpha: i32,
    dest_blend_alpha: i32,
    blend_op_alpha: i32,
    logic_op: i32,
    render_target_write_mask: u8,
    _pad: [u8; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12BlendDesc {
    alpha_to_coverage_enable: i32,
    independent_blend_enable: i32,
    render_target: [D3D12RenderTargetBlendDesc; 8],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12RasterizerDesc {
    fill_mode: i32,
    cull_mode: i32,
    front_counter_clockwise: i32,
    depth_bias: i32,
    depth_bias_clamp: f32,
    slope_scaled_depth_bias: f32,
    depth_clip_enable: i32,
    multisample_enable: i32,
    antialiased_line_enable: i32,
    forced_sample_count: u32,
    conservative_raster: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12DepthStencilOpDesc {
    stencil_fail_op: i32,
    stencil_depth_fail_op: i32,
    stencil_pass_op: i32,
    stencil_func: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12DepthStencilDesc {
    depth_enable: i32,
    depth_write_mask: i32,
    depth_func: i32,
    stencil_enable: i32,
    stencil_read_mask: u8,
    stencil_write_mask: u8,
    _pad: [u8; 2],
    front_face: D3D12DepthStencilOpDesc,
    back_face: D3D12DepthStencilOpDesc,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12InputElementDesc {
    semantic_name: *const u8,
    semantic_index: u32,
    format: u32,
    input_slot: u32,
    aligned_byte_offset: u32,
    input_slot_class: i32,
    instance_data_step_rate: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12InputLayoutDesc {
    elements: *const D3D12InputElementDesc,
    num_elements: u32,
    _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12CachedPipelineState {
    cached_blob: *const c_void,
    cached_blob_size: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12GraphicsPipelineStateDesc {
    root_signature: *mut c_void,
    vs: D3D12ShaderBytecode,
    ps: D3D12ShaderBytecode,
    ds: D3D12ShaderBytecode,
    hs: D3D12ShaderBytecode,
    gs: D3D12ShaderBytecode,
    stream_output: D3D12StreamOutputDesc,
    blend_state: D3D12BlendDesc,
    sample_mask: u32,
    rasterizer_state: D3D12RasterizerDesc,
    depth_stencil_state: D3D12DepthStencilDesc,
    input_layout: D3D12InputLayoutDesc,
    ib_strip_cut_value: i32,
    primitive_topology_type: i32,
    num_render_targets: u32,
    rtv_formats: [u32; 8],
    dsv_format: u32,
    sample_desc: DxgiSampleDesc,
    node_mask: u32,
    cached_pso: D3D12CachedPipelineState,
    flags: u32,
    _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12SubresourceFootprint {
    format: u32,
    width: u32,
    height: u32,
    depth: u32,
    row_pitch: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12PlacedSubresourceFootprint {
    offset: u64,
    footprint: D3D12SubresourceFootprint,
    _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
union D3D12TextureCopyUnion {
    placed_footprint: D3D12PlacedSubresourceFootprint,
    subresource_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12TextureCopyLocation {
    resource: *mut c_void,
    ty: i32,
    _pad: u32,
    u: D3D12TextureCopyUnion,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12VertexBufferView {
    buffer_location: u64,
    size_in_bytes: u32,
    stride_in_bytes: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12IndexBufferView {
    buffer_location: u64,
    size_in_bytes: u32,
    format: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12Viewport {
    top_left_x: f32,
    top_left_y: f32,
    width: f32,
    height: f32,
    min_depth: f32,
    max_depth: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3D12Range {
    begin: usize,
    end: usize,
}

// Compile-time ABI assertions verified directly against Windows SDK 10.0.26100.0 (MSVC x64)
const _: () = assert!(size_of::<D3D12CommandQueueDesc>() == 16);
const _: () = assert!(size_of::<D3D12DescriptorHeapDesc>() == 16);
const _: () = assert!(size_of::<D3D12HeapProperties>() == 20);
const _: () = assert!(size_of::<D3D12ResourceDesc>() == 56);
const _: () = assert!(size_of::<D3D12ClearValueDepth>() == 20);
const _: () = assert!(size_of::<D3D12ResourceBarrier>() == 32);
const _: () = assert!(size_of::<D3D12ShaderResourceViewDesc>() == 40);
const _: () = assert!(size_of::<D3D12DepthStencilViewDesc>() == 24);
const _: () = assert!(size_of::<D3D12RootSignatureDesc>() == 40);
const _: () = assert!(size_of::<D3D12RootParameter>() == 32);
const _: () = assert!(size_of::<D3D12DescriptorRange>() == 20);
const _: () = assert!(size_of::<D3D12StaticSamplerDesc>() == 52);
const _: () = assert!(size_of::<D3D12InputElementDesc>() == 32);
const _: () = assert!(size_of::<D3D12BlendDesc>() == 328);
const _: () = assert!(size_of::<D3D12RasterizerDesc>() == 44);
const _: () = assert!(size_of::<D3D12DepthStencilDesc>() == 52);
const _: () = assert!(size_of::<D3D12GraphicsPipelineStateDesc>() == 656);
const _: () = assert!(size_of::<D3D12TextureCopyLocation>() == 48);
const _: () = assert!(size_of::<D3D12VertexBufferView>() == 16);
const _: () = assert!(size_of::<D3D12IndexBufferView>() == 16);
const _: () = assert!(size_of::<D3D12Viewport>() == 24);
const _: () = assert!(size_of::<DxgiSwapChainDesc1>() == 48);

// ============================================================================
// Minimal Verified COM Vtable Call Helpers
// ============================================================================

#[inline]
unsafe fn vtbl_slot(obj: *mut c_void, slot: usize) -> usize {
    let vtbl = unsafe { *(obj as *const *const usize) };
    unsafe { *vtbl.add(slot) }
}

#[inline]
unsafe fn com_query_interface(obj: *mut c_void, iid: &Guid) -> *mut c_void {
    if obj.is_null() {
        return null_mut();
    }
    let f: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
        unsafe { std::mem::transmute(vtbl_slot(obj, 0)) };
    let mut out = null_mut();
    if unsafe { f(obj, iid, &mut out) } >= 0 {
        out
    } else {
        null_mut()
    }
}

#[inline]
unsafe fn com_release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 =
            unsafe { std::mem::transmute(vtbl_slot(obj, 2)) };
        unsafe { f(obj) };
    }
}

#[inline]
unsafe fn queue_get_device(queue: *mut c_void) -> *mut c_void {
    let f: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
        unsafe { std::mem::transmute(vtbl_slot(queue, 7)) };
    let mut dev = null_mut();
    if unsafe { f(queue, &IID_ID3D12_DEVICE, &mut dev) } >= 0 {
        dev
    } else {
        null_mut()
    }
}

#[inline]
unsafe fn queue_get_desc(queue: *mut c_void) -> D3D12CommandQueueDesc {
    // MSVC _WIN32 COM struct-return ABI: hidden out-pointer in RDX!
    let f: unsafe extern "system" fn(
        *mut c_void,
        *mut D3D12CommandQueueDesc,
    ) -> *mut D3D12CommandQueueDesc = unsafe { std::mem::transmute(vtbl_slot(queue, 18)) };
    let mut out: D3D12CommandQueueDesc = unsafe { zeroed() };
    unsafe { f(queue, &mut out) };
    out
}

#[inline]
unsafe fn queue_signal(queue: *mut c_void, fence: *mut c_void, val: u64) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u64) -> i32 =
        unsafe { std::mem::transmute(vtbl_slot(queue, 14)) };
    unsafe { f(queue, fence, val) }
}

#[inline]
unsafe fn swapchain_get_device(sc: *mut c_void) -> *mut c_void {
    let f: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
        unsafe { std::mem::transmute(vtbl_slot(sc, 7)) };
    let mut dev = null_mut();
    if unsafe { f(sc, &IID_ID3D12_DEVICE, &mut dev) } >= 0 {
        dev
    } else {
        null_mut()
    }
}

#[inline]
unsafe fn swapchain_get_buffer(sc: *mut c_void, index: u32) -> *mut c_void {
    let f: unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> i32 =
        unsafe { std::mem::transmute(vtbl_slot(sc, 9)) };
    let mut out = null_mut();
    if unsafe { f(sc, index, &IID_ID3D12_RESOURCE, &mut out) } >= 0 {
        out
    } else {
        null_mut()
    }
}

#[inline]
unsafe fn swapchain_get_desc1(sc: *mut c_void) -> Result<DxgiSwapChainDesc1, i32> {
    let f: unsafe extern "system" fn(*mut c_void, *mut DxgiSwapChainDesc1) -> i32 =
        unsafe { std::mem::transmute(vtbl_slot(sc, 18)) };
    let mut desc: DxgiSwapChainDesc1 = unsafe { zeroed() };
    let hr = unsafe { f(sc, &mut desc) };
    if hr >= 0 { Ok(desc) } else { Err(hr) }
}

#[inline]
unsafe fn swapchain3_get_current_back_buffer_index(sc3: *mut c_void) -> u32 {
    let f: unsafe extern "system" fn(*mut c_void) -> u32 =
        unsafe { std::mem::transmute(vtbl_slot(sc3, 36)) };
    unsafe { f(sc3) }
}

#[inline]
unsafe fn heap_cpu_start(heap: *mut c_void) -> D3D12CpuDescriptorHandle {
    let f: unsafe extern "system" fn(
        *mut c_void,
        *mut D3D12CpuDescriptorHandle,
    ) -> *mut D3D12CpuDescriptorHandle = unsafe { std::mem::transmute(vtbl_slot(heap, 9)) };
    let mut out = D3D12CpuDescriptorHandle { ptr: 0 };
    unsafe { f(heap, &mut out) };
    out
}

#[inline]
unsafe fn heap_gpu_start(heap: *mut c_void) -> D3D12GpuDescriptorHandle {
    let f: unsafe extern "system" fn(
        *mut c_void,
        *mut D3D12GpuDescriptorHandle,
    ) -> *mut D3D12GpuDescriptorHandle = unsafe { std::mem::transmute(vtbl_slot(heap, 10)) };
    let mut out = D3D12GpuDescriptorHandle { ptr: 0 };
    unsafe { f(heap, &mut out) };
    out
}

#[inline]
unsafe fn resource_map(res: *mut c_void) -> Result<*mut u8, i32> {
    let f: unsafe extern "system" fn(*mut c_void, u32, *const D3D12Range, *mut *mut c_void) -> i32 =
        unsafe { std::mem::transmute(vtbl_slot(res, 8)) };
    let read_none = D3D12Range { begin: 0, end: 0 };
    let mut mapped = null_mut();
    let hr = unsafe { f(res, 0, &read_none, &mut mapped) };
    if hr >= 0 && !mapped.is_null() {
        Ok(mapped as *mut u8)
    } else {
        Err(hr)
    }
}

#[inline]
unsafe fn resource_unmap(res: *mut c_void) {
    let f: unsafe extern "system" fn(*mut c_void, u32, *const D3D12Range) =
        unsafe { std::mem::transmute(vtbl_slot(res, 9)) };
    unsafe { f(res, 0, null()) };
}

#[inline]
unsafe fn resource_gpu_va(res: *mut c_void) -> u64 {
    let f: unsafe extern "system" fn(*mut c_void) -> u64 =
        unsafe { std::mem::transmute(vtbl_slot(res, 11)) };
    unsafe { f(res) }
}

#[inline]
unsafe fn fence_completed_value(fence: *mut c_void) -> u64 {
    let f: unsafe extern "system" fn(*mut c_void) -> u64 =
        unsafe { std::mem::transmute(vtbl_slot(fence, 8)) };
    unsafe { f(fence) }
}

#[inline]
unsafe fn fence_set_event_on_completion(fence: *mut c_void, val: u64, ev: HANDLE) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, u64, HANDLE) -> i32 =
        unsafe { std::mem::transmute(vtbl_slot(fence, 9)) };
    unsafe { f(fence, val, ev) }
}

#[inline]
unsafe fn blob_ptr_len(blob: *mut c_void) -> (*const c_void, usize) {
    let f_ptr: unsafe extern "system" fn(*mut c_void) -> *const c_void =
        unsafe { std::mem::transmute(vtbl_slot(blob, 3)) };
    let f_len: unsafe extern "system" fn(*mut c_void) -> usize =
        unsafe { std::mem::transmute(vtbl_slot(blob, 4)) };
    (unsafe { f_ptr(blob) }, unsafe { f_len(blob) })
}

// ============================================================================
// Global Hook & Renderer State
// ============================================================================

type FnPresent = unsafe extern "system" fn(*mut c_void, u32, u32) -> i32;
type FnPresent1 = unsafe extern "system" fn(*mut c_void, u32, u32, *const c_void) -> i32;
type FnResizeBuffers = unsafe extern "system" fn(*mut c_void, u32, u32, u32, u32, u32) -> i32;
type FnResizeBuffers1 = unsafe extern "system" fn(
    *mut c_void,
    u32,
    u32,
    u32,
    u32,
    u32,
    *const u32,
    *const *mut c_void,
) -> i32;
type FnExecuteCommandLists = unsafe extern "system" fn(*mut c_void, u32, *const *mut c_void);

type FnD3D12CreateDevice =
    unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> i32;
type FnD3D12SerializeRootSignature = unsafe extern "system" fn(
    *const D3D12RootSignatureDesc,
    u32,
    *mut *mut c_void,
    *mut *mut c_void,
) -> i32;
type FnCreateDxgiFactory1 = unsafe extern "system" fn(*const Guid, *mut *mut c_void) -> i32;

static INSTALL_STARTED: AtomicBool = AtomicBool::new(false);
static HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);
static RENDERER_READY: AtomicBool = AtomicBool::new(false);

static ORIG_PRESENT: AtomicUsize = AtomicUsize::new(0);
static ORIG_PRESENT1: AtomicUsize = AtomicUsize::new(0);
static ORIG_RESIZE_BUFFERS: AtomicUsize = AtomicUsize::new(0);
static ORIG_RESIZE_BUFFERS1: AtomicUsize = AtomicUsize::new(0);
static ORIG_EXEC_CMD_LISTS: AtomicUsize = AtomicUsize::new(0);
static FN_SERIALIZE_ROOT_SIG: AtomicUsize = AtomicUsize::new(0);

static TARGET_DEVICE: AtomicUsize = AtomicUsize::new(0);
static SEEN_SWAPCHAIN: AtomicUsize = AtomicUsize::new(0);
static CAPTURED_DIRECT_QUEUE: AtomicUsize = AtomicUsize::new(0);
static CAPTURED_QUEUE_DEVICE: AtomicUsize = AtomicUsize::new(0);

static OCUM_ASSETS: OnceLock<OcumAssets> = OnceLock::new();
static RENDERER: Mutex<Option<D3D12OcumRenderer>> = Mutex::new(None);
static INIT_FAILED_LOGGED: AtomicBool = AtomicBool::new(false);
static FIRST_DRAW_LOGGED: AtomicBool = AtomicBool::new(false);
static SKIP_QUEUE_LOGGED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static IN_PRESENT: Cell<bool> = const { Cell::new(false) };
    static IN_RESIZE: Cell<bool> = const { Cell::new(false) };
}

struct ReentryGuard(&'static std::thread::LocalKey<Cell<bool>>);
impl Drop for ReentryGuard {
    fn drop(&mut self) {
        self.0.with(|c| c.set(false));
    }
}

/// Returns true once OCum D3D12 hooks are active and the live swapchain + DIRECT queue are ready.
pub fn is_ready() -> bool {
    RENDERER_READY.load(Ordering::Relaxed)
        || (HOOKS_INSTALLED.load(Ordering::Relaxed)
            && SEEN_SWAPCHAIN.load(Ordering::Relaxed) != 0
            && CAPTURED_DIRECT_QUEUE.load(Ordering::Relaxed) != 0)
}

/// Spawns a non-blocking background thread that loads `climax\ocum\` assets and attaches universal
/// D3D12 / DXGI hooks once `d3d12.dll` and `dxgi.dll` are initialized by VODKA or LARP.
pub fn install() {
    if INSTALL_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("visf-ocum-d3d12".to_owned())
        .spawn(install_worker);
}

fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn install_worker() {
    match load_ocum_assets() {
        Ok((dir, assets)) => {
            tracing::info!(
                "intimacy[ocum_d3d12]: loaded OCum Ascended assets from {} (DropL={}i DropM={}i DropS={}i, 3x {}x{} RGBA8)",
                dir.display(),
                assets.meshes[0].index_count,
                assets.meshes[1].index_count,
                assets.meshes[2].index_count,
                assets.textures[0].width,
                assets.textures[0].height,
            );
            let _ = OCUM_ASSETS.set(assets);
        }
        Err(e) => {
            tracing::error!("intimacy[ocum_d3d12]: failed to load OCum assets: {e}");
            return;
        }
    }

    let d3d12_w = wide_z("d3d12.dll");
    let dxgi_w = wide_z("dxgi.dll");
    let mut h_d3d12 = null_mut();
    let mut h_dxgi = null_mut();

    // Wait up to 90s for VODKA/LARP to load d3d12.dll + dxgi.dll.
    for _ in 0..900 {
        h_d3d12 = unsafe { GetModuleHandleW(d3d12_w.as_ptr()) };
        h_dxgi = unsafe { GetModuleHandleW(dxgi_w.as_ptr()) };
        if !h_d3d12.is_null() && !h_dxgi.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if h_d3d12.is_null() || h_dxgi.is_null() {
        tracing::error!("intimacy[ocum_d3d12]: timed out waiting for d3d12.dll + dxgi.dll");
        return;
    }

    // Give VODKA/Streamline/LARP a brief moment to complete initial swapchain setup.
    std::thread::sleep(Duration::from_millis(1500));

    let p_create_dev = unsafe { GetProcAddress(h_d3d12, b"D3D12CreateDevice\0".as_ptr()) };
    let p_ser_rs = unsafe { GetProcAddress(h_d3d12, b"D3D12SerializeRootSignature\0".as_ptr()) };
    let p_create_fac = unsafe { GetProcAddress(h_dxgi, b"CreateDXGIFactory1\0".as_ptr()) };
    let (Some(p_create_dev), Some(p_ser_rs), Some(p_create_fac)) =
        (p_create_dev, p_ser_rs, p_create_fac)
    else {
        tracing::error!("intimacy[ocum_d3d12]: missing D3D12/DXGI exports");
        return;
    };

    FN_SERIALIZE_ROOT_SIG.store(p_ser_rs as usize, Ordering::Release);

    match discover_and_patch_vtables(
        unsafe { std::mem::transmute::<_, FnD3D12CreateDevice>(p_create_dev) },
        unsafe { std::mem::transmute::<_, FnCreateDxgiFactory1>(p_create_fac) },
    ) {
        Ok(has_sc3) => {
            HOOKS_INSTALLED.store(true, Ordering::Release);
            tracing::info!(
                "intimacy[ocum_d3d12]: universal D3D12/DXGI hooks installed (Present, Present1, ResizeBuffers{}, ExecuteCommandLists)",
                if has_sc3 { ", ResizeBuffers1" } else { "" }
            );
        }
        Err(e) => {
            tracing::error!("intimacy[ocum_d3d12]: hook install failed: {e}");
        }
    }
}

unsafe fn patch_vtable_slot(
    vtbl: *mut usize,
    slot: usize,
    hook: usize,
    orig_store: &AtomicUsize,
) -> Result<(), String> {
    let slot_ptr = unsafe { vtbl.add(slot) };
    let cur = unsafe { std::ptr::read_volatile(slot_ptr) };
    if cur == hook {
        return Ok(());
    }
    let mut old: PAGE_PROTECTION_FLAGS = 0;
    if unsafe {
        VirtualProtect(
            slot_ptr as *const c_void,
            size_of::<usize>(),
            PAGE_READWRITE,
            &mut old,
        )
    } == 0
    {
        return Err(format!("VirtualProtect failed on vtbl[{slot}]"));
    }
    orig_store.store(cur, Ordering::Release);
    unsafe { std::ptr::write_volatile(slot_ptr, hook) };
    let mut ignored: PAGE_PROTECTION_FLAGS = 0;
    unsafe { VirtualProtect(slot_ptr as *const c_void, size_of::<usize>(), old, &mut ignored) };
    Ok(())
}

fn discover_and_patch_vtables(
    create_device: FnD3D12CreateDevice,
    create_factory1: FnCreateDxgiFactory1,
) -> Result<bool, String> {
    let cls_w = wide_z("STATIC");
    let title_w = wide_z("visf_ocum_dummy");
    let hwnd: HWND = unsafe {
        CreateWindowExW(
            0,
            cls_w.as_ptr(),
            title_w.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            64,
            64,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        )
    };
    if hwnd.is_null() {
        return Err("CreateWindowExW failed for dummy HWND".to_owned());
    }

    let mut dev = null_mut();
    let hr = unsafe { create_device(null_mut(), D3D_FEATURE_LEVEL_11_0, &IID_ID3D12_DEVICE, &mut dev) };
    if hr < 0 || dev.is_null() {
        unsafe { DestroyWindow(hwnd) };
        return Err(format!("dummy D3D12CreateDevice failed (hr={hr:#x})"));
    }

    let q_desc = D3D12CommandQueueDesc {
        ty: D3D12_COMMAND_LIST_TYPE_DIRECT,
        priority: 0,
        flags: 0,
        node_mask: 0,
    };
    let mut queue = null_mut();
    let f_create_q: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12CommandQueueDesc,
        *const Guid,
        *mut *mut c_void,
    ) -> i32 = unsafe { std::mem::transmute(vtbl_slot(dev, 8)) };
    let hr = unsafe { f_create_q(dev, &q_desc, &IID_ID3D12_COMMAND_QUEUE, &mut queue) };
    if hr < 0 || queue.is_null() {
        unsafe {
            com_release(dev);
            DestroyWindow(hwnd);
        }
        return Err(format!("dummy CreateCommandQueue failed (hr={hr:#x})"));
    }

    let mut factory = null_mut();
    let hr = unsafe { create_factory1(&IID_IDXGI_FACTORY2, &mut factory) };
    if hr < 0 || factory.is_null() {
        unsafe {
            com_release(queue);
            com_release(dev);
            DestroyWindow(hwnd);
        }
        return Err(format!("dummy CreateDXGIFactory1 failed (hr={hr:#x})"));
    }

    let sc_desc = DxgiSwapChainDesc1 {
        width: 64,
        height: 64,
        format: DXGI_FORMAT_R8G8B8A8_UNORM,
        stereo: 0,
        sample_desc: DxgiSampleDesc { count: 1, quality: 0 },
        buffer_usage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        buffer_count: 2,
        scaling: 0,
        swap_effect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
        alpha_mode: 0,
        flags: 0,
    };
    let mut sc = null_mut();
    let f_create_sc: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        HWND,
        *const DxgiSwapChainDesc1,
        *const c_void,
        *mut c_void,
        *mut *mut c_void,
    ) -> i32 = unsafe { std::mem::transmute(vtbl_slot(factory, 15)) };
    let hr = unsafe { f_create_sc(factory, queue, hwnd, &sc_desc, null(), null_mut(), &mut sc) };
    if hr < 0 || sc.is_null() {
        unsafe {
            com_release(factory);
            com_release(queue);
            com_release(dev);
            DestroyWindow(hwnd);
        }
        return Err(format!("dummy CreateSwapChainForHwnd failed (hr={hr:#x})"));
    }

    let sc3 = unsafe { com_query_interface(sc, &IID_IDXGI_SWAP_CHAIN3) };
    let has_sc3 = !sc3.is_null();
    let sc_vtbl = unsafe { *((if has_sc3 { sc3 } else { sc }) as *const *mut usize) };
    let q_vtbl = unsafe { *(queue as *const *mut usize) };

    // Release all dummy COM objects BEFORE patching vtables so teardown never invokes our hooks.
    unsafe {
        if !sc3.is_null() {
            com_release(sc3);
        }
        com_release(sc);
        com_release(factory);
        com_release(queue);
        com_release(dev);
        DestroyWindow(hwnd);
    }

    unsafe {
        patch_vtable_slot(
            q_vtbl,
            10,
            hook_execute_command_lists as *const () as usize,
            &ORIG_EXEC_CMD_LISTS,
        )?;
        patch_vtable_slot(
            sc_vtbl,
            8,
            hook_present as *const () as usize,
            &ORIG_PRESENT,
        )?;
        patch_vtable_slot(
            sc_vtbl,
            22,
            hook_present1 as *const () as usize,
            &ORIG_PRESENT1,
        )?;
        patch_vtable_slot(
            sc_vtbl,
            13,
            hook_resize_buffers as *const () as usize,
            &ORIG_RESIZE_BUFFERS,
        )?;
        if has_sc3 {
            patch_vtable_slot(
                sc_vtbl,
                39,
                hook_resize_buffers1 as *const () as usize,
                &ORIG_RESIZE_BUFFERS1,
            )?;
        }
    }

    Ok(has_sc3)
}

// ============================================================================
// COM Vtable Hook Callbacks
// ============================================================================

unsafe extern "system" fn hook_execute_command_lists(
    queue: *mut c_void,
    num_lists: u32,
    lists: *const *mut c_void,
) {
    let q_addr = queue as usize;
    if q_addr != CAPTURED_DIRECT_QUEUE.load(Ordering::Relaxed) && !queue.is_null() {
        let desc = unsafe { queue_get_desc(queue) };
        if desc.ty == D3D12_COMMAND_LIST_TYPE_DIRECT {
            let dev = unsafe { queue_get_device(queue) };
            if !dev.is_null() {
                let dev_addr = dev as usize;
                unsafe { com_release(dev) };
                let target_dev = TARGET_DEVICE.load(Ordering::Relaxed);
                if target_dev == 0 || dev_addr == target_dev {
                    CAPTURED_QUEUE_DEVICE.store(dev_addr, Ordering::Relaxed);
                    CAPTURED_DIRECT_QUEUE.store(q_addr, Ordering::Release);
                }
            }
        }
    }
    let orig: FnExecuteCommandLists =
        unsafe { std::mem::transmute(ORIG_EXEC_CMD_LISTS.load(Ordering::Acquire)) };
    unsafe { orig(queue, num_lists, lists) };
}

fn on_present_common(swap_chain: *mut c_void) {
    if swap_chain.is_null() {
        return;
    }

    // Record the presenting swapchain's ID3D12Device once so ExecuteCommandLists locks onto the
    // exact matching DIRECT queue (ignoring copy/compute queues or auxiliary devices).
    if SEEN_SWAPCHAIN.load(Ordering::Relaxed) != swap_chain as usize {
        let dev = unsafe { swapchain_get_device(swap_chain) };
        if !dev.is_null() {
            let dev_addr = dev as usize;
            unsafe { com_release(dev) };
            TARGET_DEVICE.store(dev_addr, Ordering::Release);
            SEEN_SWAPCHAIN.store(swap_chain as usize, Ordering::Release);
            if CAPTURED_QUEUE_DEVICE.load(Ordering::Relaxed) != dev_addr {
                CAPTURED_DIRECT_QUEUE.store(0, Ordering::Release);
            }
            if let Ok(desc) = unsafe { swapchain_get_desc1(swap_chain) } {
                tracing::info!(
                    "intimacy[ocum_d3d12]: attached to live swapchain {}x{} fmt={} buffers={} dev={:#x}",
                    desc.width,
                    desc.height,
                    desc.format,
                    desc.buffer_count,
                    dev_addr
                );
            }
        }
    }

    // Zero-overhead idle fast path: 1 relaxed atomic bool load when no cum visuals are live.
    if !crate::climax::has_active_visuals() {
        return;
    }

    let Some(cam) = crate::camera::live_camera() else {
        return;
    };
    let Some(assets) = OCUM_ASSETS.get() else { return };
    let extents = assets.meshes.each_ref().map(|m| m.extent);
    let Some(batch) = crate::climax::snapshot_render_batch(&cam, &extents) else {
        return;
    };

    let queue_addr = CAPTURED_DIRECT_QUEUE.load(Ordering::Acquire);
    let queue_dev = CAPTURED_QUEUE_DEVICE.load(Ordering::Relaxed);
    let target_dev = TARGET_DEVICE.load(Ordering::Relaxed);
    if queue_addr == 0 || target_dev == 0 || queue_dev != target_dev {
        if !SKIP_QUEUE_LOGGED.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                "intimacy[ocum_d3d12]: waiting for matching DIRECT queue (queue={queue_addr:#x} qdev={queue_dev:#x} target_dev={target_dev:#x})"
            );
        }
        return;
    }

    let Ok(mut guard) = RENDERER.try_lock() else {
        return;
    };
    match render_overlay(
        &mut guard,
        swap_chain,
        queue_addr as *mut c_void,
        &cam,
        &batch,
    ) {
        Ok(()) => {
            if !FIRST_DRAW_LOGGED.swap(true, Ordering::Relaxed) {
                let m_tot: usize = batch.meshes.iter().map(Vec::len).sum();
                tracing::info!(
                    "intimacy[ocum_d3d12]: first placement batch submitted (meshes={m_tot}, sprites={})",
                    batch.sprites.len()
                );
            }
        }
        Err(e) => {
            if !INIT_FAILED_LOGGED.swap(true, Ordering::Relaxed) {
                tracing::error!("intimacy[ocum_d3d12]: render_overlay failed: {e}");
            }
        }
    }
}

unsafe extern "system" fn hook_present(
    swap_chain: *mut c_void,
    sync_interval: u32,
    flags: u32,
) -> i32 {
    let _guard = enter_present(flags);
    if _guard.is_some() {
        on_present_common(swap_chain);
    }
    let orig: FnPresent = unsafe { std::mem::transmute(ORIG_PRESENT.load(Ordering::Acquire)) };
    unsafe { orig(swap_chain, sync_interval, flags) }
}

fn enter_present(flags: u32) -> Option<ReentryGuard> {
    const DXGI_PRESENT_TEST: u32 = 1;
    // Present1 may call Present internally. Hold the guard until the original returns.
    if flags & DXGI_PRESENT_TEST != 0 || IN_PRESENT.with(|c| c.replace(true)) {
        return None;
    }
    Some(ReentryGuard(&IN_PRESENT))
}

unsafe extern "system" fn hook_present1(
    swap_chain: *mut c_void,
    sync_interval: u32,
    present_flags: u32,
    present_params: *const c_void,
) -> i32 {
    let _guard = enter_present(present_flags);
    if _guard.is_some() {
        on_present_common(swap_chain);
    }
    let orig: FnPresent1 = unsafe { std::mem::transmute(ORIG_PRESENT1.load(Ordering::Acquire)) };
    unsafe { orig(swap_chain, sync_interval, present_flags, present_params) }
}

fn on_resize_common(swap_chain: *mut c_void) {
    if let Ok(mut guard) = RENDERER.lock() {
        if let Some(r) = guard.as_mut() {
            if r.swap_chain == swap_chain {
                r.release_swapchain_targets();
            }
        }
    }
}

unsafe extern "system" fn hook_resize_buffers(
    swap_chain: *mut c_void,
    buffer_count: u32,
    width: u32,
    height: u32,
    new_format: u32,
    flags: u32,
) -> i32 {
    let entered = IN_RESIZE.with(|c| {
        if c.get() {
            false
        } else {
            c.set(true);
            true
        }
    });
    if entered {
        let _guard = ReentryGuard(&IN_RESIZE);
        on_resize_common(swap_chain);
    }
    let orig: FnResizeBuffers =
        unsafe { std::mem::transmute(ORIG_RESIZE_BUFFERS.load(Ordering::Acquire)) };
    unsafe { orig(swap_chain, buffer_count, width, height, new_format, flags) }
}

unsafe extern "system" fn hook_resize_buffers1(
    swap_chain: *mut c_void,
    buffer_count: u32,
    width: u32,
    height: u32,
    format: u32,
    flags: u32,
    creation_node_mask: *const u32,
    present_queues: *const *mut c_void,
) -> i32 {
    let entered = IN_RESIZE.with(|c| {
        if c.get() {
            false
        } else {
            c.set(true);
            true
        }
    });
    if entered {
        let _guard = ReentryGuard(&IN_RESIZE);
        on_resize_common(swap_chain);
    }
    let orig: FnResizeBuffers1 =
        unsafe { std::mem::transmute(ORIG_RESIZE_BUFFERS1.load(Ordering::Acquire)) };
    unsafe {
        orig(
            swap_chain,
            buffer_count,
            width,
            height,
            format,
            flags,
            creation_node_mask,
            present_queues,
        )
    }
}

// ============================================================================
// D3D12 OCum Renderer Implementation
// ============================================================================

struct MeshGpuSpan {
    vb_view: D3D12VertexBufferView,
    ib_view: D3D12IndexBufferView,
    index_count: u32,
}

struct D3D12OcumRenderer {
    device: *mut c_void,
    swap_chain: *mut c_void,
    swap_chain3: *mut c_void,
    queue: *mut c_void,

    root_sig: *mut c_void,
    pso_mesh: *mut c_void,
    pso_sprite: *mut c_void,
    pso_rtv_format: u32,

    srv_heap: *mut c_void,
    dsv_heap: *mut c_void,
    rtv_heap: *mut c_void,
    rtv_inc: u32,

    static_geo_buf: *mut c_void,
    mesh_spans: [MeshGpuSpan; 3],
    textures: [*mut c_void; 3],

    upload_buf: *mut c_void,
    upload_mapped: *mut u8,
    upload_gpu_va: u64,

    cmd_list: *mut c_void,
    allocators: Vec<*mut c_void>,
    fence_values: Vec<u64>,
    fence: *mut c_void,
    fence_event: HANDLE,
    next_fence: u64,

    backbuffers: Vec<*mut c_void>,
    depth_tex: *mut c_void,
    width: u32,
    height: u32,
    bb_valid: bool,
    frame_counter: u64,
}

// SAFETY: All accesses are serialized behind `RENDERER: Mutex<Option<D3D12OcumRenderer>>`.
unsafe impl Send for D3D12OcumRenderer {}

impl Drop for D3D12OcumRenderer {
    fn drop(&mut self) {
        self.release_swapchain_targets();
        unsafe {
            for a in self.allocators.drain(..) {
                com_release(a);
            }
            if !self.upload_buf.is_null() {
                resource_unmap(self.upload_buf);
                com_release(self.upload_buf);
            }
            for t in self.textures {
                com_release(t);
            }
            com_release(self.static_geo_buf);
            com_release(self.cmd_list);
            com_release(self.fence);
            if !self.fence_event.is_null() {
                CloseHandle(self.fence_event);
            }
            com_release(self.dsv_heap);
            com_release(self.srv_heap);
            com_release(self.pso_sprite);
            com_release(self.pso_mesh);
            com_release(self.root_sig);
            com_release(self.swap_chain3);
            com_release(self.device);
        }
    }
}

impl D3D12OcumRenderer {
    fn wait_fence_value(&self, val: u64) {
        if val == 0 || self.fence.is_null() {
            return;
        }
        unsafe {
            if fence_completed_value(self.fence) < val {
                let _ = fence_set_event_on_completion(self.fence, val, self.fence_event);
                WaitForSingleObject(self.fence_event, INFINITE);
            }
        }
    }

    fn wait_gpu_idle(&mut self) {
        if self.queue.is_null() || self.fence.is_null() {
            return;
        }
        self.next_fence = self.next_fence.wrapping_add(1);
        let target = self.next_fence;
        if unsafe { queue_signal(self.queue, self.fence, target) } >= 0 {
            self.wait_fence_value(target);
        }
    }

    fn release_swapchain_targets(&mut self) {
        self.wait_gpu_idle();
        for bb in self.backbuffers.drain(..) {
            unsafe { com_release(bb) };
        }
        if !self.depth_tex.is_null() {
            unsafe { com_release(self.depth_tex) };
            self.depth_tex = null_mut();
        }
        if !self.rtv_heap.is_null() {
            unsafe { com_release(self.rtv_heap) };
            self.rtv_heap = null_mut();
        }
        self.bb_valid = false;
    }

    fn create(
        swap_chain: *mut c_void,
        queue: *mut c_void,
        assets: &OcumAssets,
    ) -> Result<Self, String> {
        let device = unsafe { swapchain_get_device(swap_chain) };
        if device.is_null() {
            return Err("swapchain GetDevice(ID3D12Device) failed".to_owned());
        }
        let swap_chain3 = unsafe { com_query_interface(swap_chain, &IID_IDXGI_SWAP_CHAIN3) };
        if swap_chain3.is_null() {
            unsafe { com_release(device) };
            return Err("swapchain QueryInterface(IDXGISwapChain3) failed".to_owned());
        }

        let sc_desc = unsafe { swapchain_get_desc1(swap_chain3) }.map_err(|hr| {
            unsafe {
                com_release(swap_chain3);
                com_release(device);
            }
            format!("GetDesc1 failed hr={hr:#x}")
        })?;

        let root_sig = create_root_signature(device)?;
        let (pso_mesh, pso_sprite) = create_psos(device, root_sig, sc_desc.format)?;

        // Shader-visible CBV/SRV heap for t0 (CumDrops4x4), t1 (DecalCumSplash), t2 (DecalCumSplash_n)
        let srv_heap = create_descriptor_heap(
            device,
            D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            3,
            D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
        )?;
        let dsv_heap = create_descriptor_heap(
            device,
            D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
            1,
            D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
        )?;
        let rtv_inc = get_descriptor_inc(device, D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
        let srv_inc = get_descriptor_inc(device, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);

        // Fence + event for GPU sync
        let fence = create_fence(device)?;
        let fence_event = unsafe { CreateEventW(null(), 0, 0, null()) };
        if fence_event.is_null() {
            return Err("CreateEventW failed".to_owned());
        }

        // Per-frame upload buffer (MAX_BACKBUFFERS slots)
        let upload_size = (MAX_BACKBUFFERS * FRAME_UPLOAD_STRIDE) as u64;
        let upload_buf = create_buffer(
            device,
            D3D12_HEAP_TYPE_UPLOAD,
            upload_size,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )?;
        let upload_mapped =
            unsafe { resource_map(upload_buf) }.map_err(|hr| format!("Map upload hr={hr:#x}"))?;
        let upload_gpu_va = unsafe { resource_gpu_va(upload_buf) };

        // Create per-frame command allocators + graphics command list
        let num_slots = (sc_desc.buffer_count as usize).clamp(2, MAX_BACKBUFFERS);
        let mut allocators = Vec::with_capacity(num_slots);
        for _ in 0..num_slots {
            allocators.push(create_command_allocator(device)?);
        }
        let cmd_list = create_command_list(device, allocators[0])?;

        // Upload static OCum meshes + 3 textures into DEFAULT heap via one-time copy cmdlist
        let (static_geo_buf, mesh_spans, textures) = upload_static_assets(
            device,
            queue,
            allocators[0],
            cmd_list,
            fence,
            fence_event,
            srv_heap,
            srv_inc,
            assets,
        )?;

        let mut renderer = Self {
            device,
            swap_chain,
            swap_chain3,
            queue,
            root_sig,
            pso_mesh,
            pso_sprite,
            pso_rtv_format: sc_desc.format,
            srv_heap,
            dsv_heap,
            rtv_heap: null_mut(),
            rtv_inc,
            static_geo_buf,
            mesh_spans,
            textures,
            upload_buf,
            upload_mapped,
            upload_gpu_va,
            cmd_list,
            allocators,
            fence_values: vec![0; num_slots],
            fence,
            fence_event,
            next_fence: 1,
            backbuffers: Vec::new(),
            depth_tex: null_mut(),
            width: 0,
            height: 0,
            bb_valid: false,
            frame_counter: 0,
        };
        renderer.rebind_swapchain_targets()?;
        RENDERER_READY.store(true, Ordering::Release);
        tracing::info!(
            "intimacy[ocum_d3d12]: GPU renderer initialized ({}x{}, fmt={}, {} backbuffers)",
            renderer.width,
            renderer.height,
            renderer.pso_rtv_format,
            renderer.backbuffers.len()
        );
        Ok(renderer)
    }

    fn rebind_swapchain_targets(&mut self) -> Result<(), String> {
        self.release_swapchain_targets();
        let desc = unsafe { swapchain_get_desc1(self.swap_chain3) }
            .map_err(|hr| format!("rebind GetDesc1 failed hr={hr:#x}"))?;
        if desc.width == 0 || desc.height == 0 || desc.buffer_count == 0 {
            return Err("swapchain has zero dimensions".to_owned());
        }
        let count = (desc.buffer_count as usize).min(MAX_BACKBUFFERS);
        while self.allocators.len() < count {
            self.allocators.push(create_command_allocator(self.device)?);
            self.fence_values.push(0);
        }

        if desc.format != self.pso_rtv_format {
            let (new_mesh, new_sprite) = create_psos(self.device, self.root_sig, desc.format)?;
            unsafe {
                com_release(self.pso_mesh);
                com_release(self.pso_sprite);
            }
            self.pso_mesh = new_mesh;
            self.pso_sprite = new_sprite;
            self.pso_rtv_format = desc.format;
        }

        let rtv_heap = create_descriptor_heap(
            self.device,
            D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
            count as u32,
            D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
        )?;
        let rtv_base = unsafe { heap_cpu_start(rtv_heap) };
        let f_create_rtv: unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *const c_void,
            D3D12CpuDescriptorHandle,
        ) = unsafe { std::mem::transmute(vtbl_slot(self.device, 20)) };

        let mut bbs = Vec::with_capacity(count);
        for i in 0..count {
            let bb = unsafe { swapchain_get_buffer(self.swap_chain3, i as u32) };
            if bb.is_null() {
                for b in bbs {
                    unsafe { com_release(b) };
                }
                unsafe { com_release(rtv_heap) };
                return Err(format!("GetBuffer({i}) failed"));
            }
            let h = D3D12CpuDescriptorHandle {
                ptr: rtv_base.ptr + i * (self.rtv_inc as usize),
            };
            unsafe { f_create_rtv(self.device, bb, null(), h) };
            bbs.push(bb);
        }

        // Create matching D32_FLOAT self-occlusion depth texture
        let depth_tex = create_depth_texture(self.device, desc.width, desc.height)?;
        let dsv_desc = D3D12DepthStencilViewDesc {
            format: DXGI_FORMAT_D32_FLOAT,
            view_dimension: D3D12_DSV_DIMENSION_TEXTURE2D,
            flags: 0,
            mip_slice: 0,
            _pad: [0; 2],
        };
        let dsv_handle = unsafe { heap_cpu_start(self.dsv_heap) };
        let f_create_dsv: unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *const D3D12DepthStencilViewDesc,
            D3D12CpuDescriptorHandle,
        ) = unsafe { std::mem::transmute(vtbl_slot(self.device, 21)) };
        unsafe { f_create_dsv(self.device, depth_tex, &dsv_desc, dsv_handle) };

        self.rtv_heap = rtv_heap;
        self.backbuffers = bbs;
        self.depth_tex = depth_tex;
        self.width = desc.width;
        self.height = desc.height;
        self.bb_valid = true;
        Ok(())
    }

    fn draw_batch(
        &mut self,
        queue: *mut c_void,
        cam: &LiveCamera,
        batch: &OcumRenderBatch,
    ) -> Result<(), String> {
        self.queue = queue;
        if !self.bb_valid {
            self.rebind_swapchain_targets()?;
        }
        let bb_idx = unsafe { swapchain3_get_current_back_buffer_index(self.swap_chain3) } as usize;
        if bb_idx >= self.backbuffers.len() || bb_idx >= self.allocators.len() {
            return Err(format!("invalid backbuffer index {bb_idx} for {} targets", self.backbuffers.len()));
        }

        // Wait for any previous OCum command list using this backbuffer slot's allocator/upload slice.
        self.wait_fence_value(self.fence_values[bb_idx]);

        let alloc = self.allocators[bb_idx];
        let f_alloc_reset: unsafe extern "system" fn(*mut c_void) -> i32 =
            unsafe { std::mem::transmute(vtbl_slot(alloc, 8)) };
        let hr = unsafe { f_alloc_reset(alloc) };
        if hr < 0 {
            return Err(format!("CommandAllocator::Reset failed hr={hr:#x}"));
        }
        let f_cl_reset: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32 =
            unsafe { std::mem::transmute(vtbl_slot(self.cmd_list, 10)) };
        let hr = unsafe { f_cl_reset(self.cmd_list, alloc, null_mut()) };
        if hr < 0 {
            return Err(format!("CommandList::Reset failed hr={hr:#x}"));
        }

        // Populate per-frame upload slice (camera-relative coordinates for sub-mm precision everywhere)
        let slot_off = bb_idx * FRAME_UPLOAD_STRIDE;
        let aspect = (self.width as f32) / (self.height.max(1) as f32);
        self.frame_counter = self.frame_counter.wrapping_add(1);
        let cb = FrameCbGpu {
            view_proj: cam.view_proj_cam_relative(aspect),
            cam_pos: [0.0, 0.0, 0.0, (self.frame_counter as f32) * (1.0 / 60.0)],
            // Warm upper-front key light direction (normalized) + ambient fill
            light_dir: [0.35, 0.25, 0.90, 0.45],
        };
        unsafe {
            std::ptr::write(
                self.upload_mapped.add(slot_off + OFF_FRAME_CB) as *mut FrameCbGpu,
                cb,
            );
        }

        // Pack 3D mesh instances contiguously across DropL, DropM, DropS
        let mut mesh_ranges = [(0usize, 0usize); 3];
        let mut mesh_cursor = 0usize;
        let mesh_dst = unsafe { self.upload_mapped.add(slot_off + OFF_MESH_INST) as *mut MeshInstanceGpu };
        for (m_idx, list) in batch.meshes.iter().enumerate() {
            let start = mesh_cursor;
            let take = list.len().min(MAX_MESH_INSTANCES.saturating_sub(mesh_cursor));
            if take > 0 {
                unsafe {
                    std::ptr::copy_nonoverlapping(list.as_ptr(), mesh_dst.add(start), take);
                }
                mesh_cursor += take;
            }
            mesh_ranges[m_idx] = (start, take);
        }

        let sprite_count = batch.sprites.len().min(MAX_SPRITE_INSTANCES);
        if sprite_count > 0 {
            let sprite_dst = unsafe {
                self.upload_mapped.add(slot_off + OFF_SPRITE_INST) as *mut SpriteInstanceGpu
            };
            unsafe {
                std::ptr::copy_nonoverlapping(batch.sprites.as_ptr(), sprite_dst, sprite_count);
            }
        }

        let cl = self.cmd_list;
        let bb = self.backbuffers[bb_idx];
        let rtv_base = unsafe { heap_cpu_start(self.rtv_heap) };
        let rtv = D3D12CpuDescriptorHandle {
            ptr: rtv_base.ptr + bb_idx * (self.rtv_inc as usize),
        };
        let dsv = unsafe { heap_cpu_start(self.dsv_heap) };

        // Transition backbuffer PRESENT -> RENDER_TARGET
        cmd_barrier(
            cl,
            bb,
            D3D12_RESOURCE_STATE_PRESENT,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );

        unsafe {
            let f_om_rt: unsafe extern "system" fn(
                *mut c_void,
                u32,
                *const D3D12CpuDescriptorHandle,
                i32,
                *const D3D12CpuDescriptorHandle,
            ) = std::mem::transmute(vtbl_slot(cl, 46));
            f_om_rt(cl, 1, &rtv, 0, &dsv);

            let f_clear_dsv: unsafe extern "system" fn(
                *mut c_void,
                D3D12CpuDescriptorHandle,
                u32,
                f32,
                u8,
                u32,
                *const D3D12Rect,
            ) = std::mem::transmute(vtbl_slot(cl, 47));
            f_clear_dsv(cl, dsv, D3D12_CLEAR_FLAG_DEPTH, 1.0, 0, 0, null());

            let vp = D3D12Viewport {
                top_left_x: 0.0,
                top_left_y: 0.0,
                width: self.width as f32,
                height: self.height as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            let sc = D3D12Rect {
                left: 0,
                top: 0,
                right: self.width as i32,
                bottom: self.height as i32,
            };
            let f_vp: unsafe extern "system" fn(*mut c_void, u32, *const D3D12Viewport) =
                std::mem::transmute(vtbl_slot(cl, 21));
            let f_sc: unsafe extern "system" fn(*mut c_void, u32, *const D3D12Rect) =
                std::mem::transmute(vtbl_slot(cl, 22));
            f_vp(cl, 1, &vp);
            f_sc(cl, 1, &sc);

            let f_set_heaps: unsafe extern "system" fn(*mut c_void, u32, *const *mut c_void) =
                std::mem::transmute(vtbl_slot(cl, 28));
            f_set_heaps(cl, 1, &self.srv_heap);

            let f_set_rs: unsafe extern "system" fn(*mut c_void, *mut c_void) =
                std::mem::transmute(vtbl_slot(cl, 30));
            f_set_rs(cl, self.root_sig);

            let f_set_cbv: unsafe extern "system" fn(*mut c_void, u32, u64) =
                std::mem::transmute(vtbl_slot(cl, 38));
            f_set_cbv(cl, 0, self.upload_gpu_va + (slot_off + OFF_FRAME_CB) as u64);

            let f_set_tbl: unsafe extern "system" fn(*mut c_void, u32, D3D12GpuDescriptorHandle) =
                std::mem::transmute(vtbl_slot(cl, 32));
            f_set_tbl(cl, 1, heap_gpu_start(self.srv_heap));

            let f_set_topo: unsafe extern "system" fn(*mut c_void, u32) =
                std::mem::transmute(vtbl_slot(cl, 20));
            f_set_topo(cl, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);

            let f_set_pso: unsafe extern "system" fn(*mut c_void, *mut c_void) =
                std::mem::transmute(vtbl_slot(cl, 25));
            let f_set_vb: unsafe extern "system" fn(
                *mut c_void,
                u32,
                u32,
                *const D3D12VertexBufferView,
            ) = std::mem::transmute(vtbl_slot(cl, 44));
            let f_set_ib: unsafe extern "system" fn(*mut c_void, *const D3D12IndexBufferView) =
                std::mem::transmute(vtbl_slot(cl, 43));
            let f_draw_idx: unsafe extern "system" fn(*mut c_void, u32, u32, u32, i32, u32) =
                std::mem::transmute(vtbl_slot(cl, 13));
            let f_draw_inst: unsafe extern "system" fn(*mut c_void, u32, u32, u32, u32) =
                std::mem::transmute(vtbl_slot(cl, 12));

            // 1. Draw 3D sculpted OCum glob/rope meshes (`DropL`, `DropM`, `DropS`)
            if mesh_cursor > 0 {
                f_set_pso(cl, self.pso_mesh);
                let inst_vb = D3D12VertexBufferView {
                    buffer_location: self.upload_gpu_va + (slot_off + OFF_MESH_INST) as u64,
                    size_in_bytes: (mesh_cursor * size_of::<MeshInstanceGpu>()) as u32,
                    stride_in_bytes: size_of::<MeshInstanceGpu>() as u32,
                };
                for (m_idx, &(start, count)) in mesh_ranges.iter().enumerate() {
                    if count == 0 {
                        continue;
                    }
                    let span = &self.mesh_spans[m_idx];
                    let vbs = [span.vb_view, inst_vb];
                    f_set_vb(cl, 0, 2, vbs.as_ptr());
                    f_set_ib(cl, &span.ib_view);
                    f_draw_idx(cl, span.index_count, count as u32, 0, 0, start as u32);
                }
            }

            // 2. Draw depth-sorted droplets (`CumDrops4x4`) + sticky splatters (`DecalCumSplash`)
            if sprite_count > 0 {
                f_set_pso(cl, self.pso_sprite);
                let sprite_vb = D3D12VertexBufferView {
                    buffer_location: self.upload_gpu_va + (slot_off + OFF_SPRITE_INST) as u64,
                    size_in_bytes: (sprite_count * size_of::<SpriteInstanceGpu>()) as u32,
                    stride_in_bytes: size_of::<SpriteInstanceGpu>() as u32,
                };
                f_set_vb(cl, 0, 1, &sprite_vb);
                f_draw_inst(cl, 6, sprite_count as u32, 0, 0);
            }
        }

        // Transition backbuffer RENDER_TARGET -> PRESENT
        cmd_barrier(
            cl,
            bb,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            D3D12_RESOURCE_STATE_PRESENT,
        );

        let f_close: unsafe extern "system" fn(*mut c_void) -> i32 =
            unsafe { std::mem::transmute(vtbl_slot(cl, 9)) };
        let hr = unsafe { f_close(cl) };
        if hr < 0 {
            return Err(format!("CommandList::Close failed hr={hr:#x}"));
        }

        // Submit directly via ORIGINAL ExecuteCommandLists so we never re-enter our hook.
        let orig_exec: FnExecuteCommandLists =
            unsafe { std::mem::transmute(ORIG_EXEC_CMD_LISTS.load(Ordering::Acquire)) };
        let list_arr = [cl];
        unsafe { orig_exec(queue, 1, list_arr.as_ptr()) };

        self.next_fence = self.next_fence.wrapping_add(1);
        let fv = self.next_fence;
        if unsafe { queue_signal(queue, self.fence, fv) } >= 0 {
            self.fence_values[bb_idx] = fv;
        }
        Ok(())
    }
}

fn render_overlay(
    slot: &mut Option<D3D12OcumRenderer>,
    swap_chain: *mut c_void,
    queue: *mut c_void,
    cam: &LiveCamera,
    batch: &OcumRenderBatch,
) -> Result<(), String> {
    if let Some(r) = slot.as_ref() {
        if r.swap_chain != swap_chain {
            *slot = None;
        }
    }
    if slot.is_none() {
        let assets = OCUM_ASSETS
            .get()
            .ok_or_else(|| "OCum assets not loaded".to_owned())?;
        *slot = Some(D3D12OcumRenderer::create(swap_chain, queue, assets)?);
    }
    if let Some(r) = slot.as_mut() {
        r.draw_batch(queue, cam, batch)?;
    }
    Ok(())
}

// ============================================================================
// D3D12 Resource Creation Helpers
// ============================================================================

fn cmd_barrier(cl: *mut c_void, resource: *mut c_void, before: u32, after: u32) {
    let barrier = D3D12ResourceBarrier {
        ty: 0, // TRANSITION
        flags: 0,
        transition: D3D12ResourceTransitionBarrier {
            resource,
            subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
            state_before: before,
            state_after: after,
        },
    };
    let f: unsafe extern "system" fn(*mut c_void, u32, *const D3D12ResourceBarrier) =
        unsafe { std::mem::transmute(vtbl_slot(cl, 26)) };
    unsafe { f(cl, 1, &barrier) };
}

fn create_descriptor_heap(
    device: *mut c_void,
    ty: i32,
    num: u32,
    flags: u32,
) -> Result<*mut c_void, String> {
    let desc = D3D12DescriptorHeapDesc {
        ty,
        num_descriptors: num,
        flags,
        node_mask: 0,
    };
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12DescriptorHeapDesc,
        *const Guid,
        *mut *mut c_void,
    ) -> i32 = unsafe { std::mem::transmute(vtbl_slot(device, 14)) };
    let mut out = null_mut();
    let hr = unsafe { f(device, &desc, &IID_ID3D12_DESCRIPTOR_HEAP, &mut out) };
    if hr >= 0 && !out.is_null() {
        Ok(out)
    } else {
        Err(format!("CreateDescriptorHeap(ty={ty}) failed hr={hr:#x}"))
    }
}

fn get_descriptor_inc(device: *mut c_void, ty: i32) -> u32 {
    let f: unsafe extern "system" fn(*mut c_void, i32) -> u32 =
        unsafe { std::mem::transmute(vtbl_slot(device, 15)) };
    unsafe { f(device, ty) }
}

fn create_command_allocator(device: *mut c_void) -> Result<*mut c_void, String> {
    let f: unsafe extern "system" fn(*mut c_void, i32, *const Guid, *mut *mut c_void) -> i32 =
        unsafe { std::mem::transmute(vtbl_slot(device, 9)) };
    let mut out = null_mut();
    let hr = unsafe {
        f(
            device,
            D3D12_COMMAND_LIST_TYPE_DIRECT,
            &IID_ID3D12_COMMAND_ALLOCATOR,
            &mut out,
        )
    };
    if hr >= 0 && !out.is_null() {
        Ok(out)
    } else {
        Err(format!("CreateCommandAllocator failed hr={hr:#x}"))
    }
}

fn create_command_list(device: *mut c_void, alloc: *mut c_void) -> Result<*mut c_void, String> {
    let f: unsafe extern "system" fn(
        *mut c_void,
        u32,
        i32,
        *mut c_void,
        *mut c_void,
        *const Guid,
        *mut *mut c_void,
    ) -> i32 = unsafe { std::mem::transmute(vtbl_slot(device, 12)) };
    let mut out = null_mut();
    let hr = unsafe {
        f(
            device,
            0,
            D3D12_COMMAND_LIST_TYPE_DIRECT,
            alloc,
            null_mut(),
            &IID_ID3D12_GRAPHICS_COMMAND_LIST,
            &mut out,
        )
    };
    if hr >= 0 && !out.is_null() {
        Ok(out)
    } else {
        Err(format!("CreateCommandList failed hr={hr:#x}"))
    }
}

fn create_fence(device: *mut c_void) -> Result<*mut c_void, String> {
    let f: unsafe extern "system" fn(*mut c_void, u64, u32, *const Guid, *mut *mut c_void) -> i32 =
        unsafe { std::mem::transmute(vtbl_slot(device, 36)) };
    let mut out = null_mut();
    let hr = unsafe { f(device, 0, 0, &IID_ID3D12_FENCE, &mut out) };
    if hr >= 0 && !out.is_null() {
        Ok(out)
    } else {
        Err(format!("CreateFence failed hr={hr:#x}"))
    }
}

fn create_buffer(
    device: *mut c_void,
    heap_ty: i32,
    size_bytes: u64,
    initial_state: u32,
) -> Result<*mut c_void, String> {
    let heap = D3D12HeapProperties {
        ty: heap_ty,
        cpu_page_property: 0,
        memory_pool_preference: 0,
        creation_node_mask: 1,
        visible_node_mask: 1,
    };
    let desc = D3D12ResourceDesc {
        dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        alignment: 0,
        width: size_bytes,
        height: 1,
        depth_or_array_size: 1,
        mip_levels: 1,
        format: DXGI_FORMAT_UNKNOWN,
        sample_desc: DxgiSampleDesc { count: 1, quality: 0 },
        layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        flags: D3D12_RESOURCE_FLAG_NONE,
    };
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12HeapProperties,
        u32,
        *const D3D12ResourceDesc,
        u32,
        *const c_void,
        *const Guid,
        *mut *mut c_void,
    ) -> i32 = unsafe { std::mem::transmute(vtbl_slot(device, 27)) };
    let mut out = null_mut();
    let hr = unsafe {
        f(
            device,
            &heap,
            0,
            &desc,
            initial_state,
            null(),
            &IID_ID3D12_RESOURCE,
            &mut out,
        )
    };
    if hr >= 0 && !out.is_null() {
        Ok(out)
    } else {
        Err(format!("CreateCommittedResource(buf {size_bytes}) failed hr={hr:#x}"))
    }
}

fn create_texture_2d(device: *mut c_void, width: u32, height: u32,format:u32,mips:u16) -> Result<*mut c_void, String> {
    let heap = D3D12HeapProperties {
        ty: D3D12_HEAP_TYPE_DEFAULT,
        cpu_page_property: 0,
        memory_pool_preference: 0,
        creation_node_mask: 1,
        visible_node_mask: 1,
    };
    let desc = D3D12ResourceDesc {
        dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        alignment: 0,
        width: width as u64,
        height,
        depth_or_array_size: 1,
        mip_levels:mips,
        format,
        sample_desc: DxgiSampleDesc { count: 1, quality: 0 },
        layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        flags: D3D12_RESOURCE_FLAG_NONE,
    };
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12HeapProperties,
        u32,
        *const D3D12ResourceDesc,
        u32,
        *const c_void,
        *const Guid,
        *mut *mut c_void,
    ) -> i32 = unsafe { std::mem::transmute(vtbl_slot(device, 27)) };
    let mut out = null_mut();
    let hr = unsafe {
        f(
            device,
            &heap,
            0,
            &desc,
            D3D12_RESOURCE_STATE_COPY_DEST,
            null(),
            &IID_ID3D12_RESOURCE,
            &mut out,
        )
    };
    if hr >= 0 && !out.is_null() {
        Ok(out)
    } else {
        Err(format!("CreateCommittedResource(tex {width}x{height}) failed hr={hr:#x}"))
    }
}

fn create_depth_texture(
    device: *mut c_void,
    width: u32,
    height: u32,
) -> Result<*mut c_void, String> {
    let heap = D3D12HeapProperties {
        ty: D3D12_HEAP_TYPE_DEFAULT,
        cpu_page_property: 0,
        memory_pool_preference: 0,
        creation_node_mask: 1,
        visible_node_mask: 1,
    };
    let desc = D3D12ResourceDesc {
        dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        alignment: 0,
        width: width as u64,
        height,
        depth_or_array_size: 1,
        mip_levels: 1,
        format: DXGI_FORMAT_D32_FLOAT,
        sample_desc: DxgiSampleDesc { count: 1, quality: 0 },
        layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        flags: D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
    };
    let clear = D3D12ClearValueDepth {
        format: DXGI_FORMAT_D32_FLOAT,
        depth_stencil: D3D12DepthStencilValue {
            depth: 1.0,
            stencil: 0,
            _pad: [0; 3],
        },
        _pad_union: [0; 2],
    };
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12HeapProperties,
        u32,
        *const D3D12ResourceDesc,
        u32,
        *const D3D12ClearValueDepth,
        *const Guid,
        *mut *mut c_void,
    ) -> i32 = unsafe { std::mem::transmute(vtbl_slot(device, 27)) };
    let mut out = null_mut();
    let hr = unsafe {
        f(
            device,
            &heap,
            0,
            &desc,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            &clear,
            &IID_ID3D12_RESOURCE,
            &mut out,
        )
    };
    if hr >= 0 && !out.is_null() {
        Ok(out)
    } else {
        Err(format!("CreateCommittedResource(depth {width}x{height}) failed hr={hr:#x}"))
    }
}

fn create_root_signature(device: *mut c_void) -> Result<*mut c_void, String> {
    let p_ser = FN_SERIALIZE_ROOT_SIG.load(Ordering::Acquire);
    if p_ser == 0 {
        return Err("D3D12SerializeRootSignature unavailable".to_owned());
    }
    let serialize: FnD3D12SerializeRootSignature = unsafe { std::mem::transmute(p_ser) };

    let range = D3D12DescriptorRange {
        range_type: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        num_descriptors: 3,
        base_shader_register: 0, // t0..t2
        register_space: 0,
        offset_in_descriptors_from_table_start: 0,
    };
    let params = [
        D3D12RootParameter {
            parameter_type: D3D12_ROOT_PARAMETER_TYPE_CBV,
            _pad: 0,
            u: D3D12RootParamUnion {
                descriptor: D3D12RootDescriptor {
                    shader_register: 0, // b0
                    register_space: 0,
                    _pad: [0; 2],
                },
            },
            shader_visibility: D3D12_SHADER_VISIBILITY_ALL,
            _pad2: 0,
        },
        D3D12RootParameter {
            parameter_type: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            _pad: 0,
            u: D3D12RootParamUnion {
                table: D3D12RootDescriptorTable {
                    num_descriptor_ranges: 1,
                    _pad: 0,
                    descriptor_ranges: &range,
                },
            },
            shader_visibility: D3D12_SHADER_VISIBILITY_PIXEL,
            _pad2: 0,
        },
    ];
    let sampler = D3D12StaticSamplerDesc {
        filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
        address_u: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        address_v: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        address_w: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        mip_lod_bias: 0.0,
        max_anisotropy: 1,
        comparison_func: D3D12_COMPARISON_FUNC_NEVER,
        border_color: 0,
        min_lod: 0.0,
        max_lod: 16.0,
        shader_register: 0, // s0
        register_space: 0,
        shader_visibility: D3D12_SHADER_VISIBILITY_PIXEL,
    };
    let desc = D3D12RootSignatureDesc {
        num_parameters: params.len() as u32,
        _pad: 0,
        parameters: params.as_ptr(),
        num_static_samplers: 1,
        _pad2: 0,
        static_samplers: &sampler,
        flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
        _pad3: 0,
    };

    let mut blob = null_mut();
    let mut err_blob = null_mut();
    let hr = unsafe { serialize(&desc, D3D_ROOT_SIGNATURE_VERSION_1_0, &mut blob, &mut err_blob) };
    if !err_blob.is_null() {
        let (ep, _) = unsafe { blob_ptr_len(err_blob) };
        if !ep.is_null() {
            let msg = unsafe { CStr::from_ptr(ep as *const i8) }.to_string_lossy();
            tracing::warn!("intimacy[ocum_d3d12]: root sig msg: {msg}");
        }
        unsafe { com_release(err_blob) };
    }
    if hr < 0 || blob.is_null() {
        return Err(format!("D3D12SerializeRootSignature failed hr={hr:#x}"));
    }

    let (b_ptr, b_len) = unsafe { blob_ptr_len(blob) };
    let f_create_rs: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *const c_void,
        usize,
        *const Guid,
        *mut *mut c_void,
    ) -> i32 = unsafe { std::mem::transmute(vtbl_slot(device, 16)) };
    let mut rs = null_mut();
    let hr = unsafe { f_create_rs(device, 0, b_ptr, b_len, &IID_ID3D12_ROOT_SIGNATURE, &mut rs) };
    unsafe { com_release(blob) };
    if hr >= 0 && !rs.is_null() {
        Ok(rs)
    } else {
        Err(format!("CreateRootSignature failed hr={hr:#x}"))
    }
}

fn default_alpha_blend_desc() -> D3D12BlendDesc {
    let mut b: D3D12BlendDesc = unsafe { zeroed() };
    b.render_target[0] = D3D12RenderTargetBlendDesc {
        blend_enable: 1,
        logic_op_enable: 0,
        src_blend: D3D12_BLEND_SRC_ALPHA,
        dest_blend: D3D12_BLEND_INV_SRC_ALPHA,
        blend_op: D3D12_BLEND_OP_ADD,
        src_blend_alpha: D3D12_BLEND_ONE,
        dest_blend_alpha: D3D12_BLEND_INV_SRC_ALPHA,
        blend_op_alpha: D3D12_BLEND_OP_ADD,
        logic_op: 0,
        render_target_write_mask: 0x0F,
        _pad: [0; 3],
    };
    b
}

fn default_rasterizer_desc() -> D3D12RasterizerDesc {
    D3D12RasterizerDesc {
        fill_mode: D3D12_FILL_MODE_SOLID,
        cull_mode: D3D12_CULL_MODE_NONE,
        front_counter_clockwise: 0,
        depth_bias: 0,
        depth_bias_clamp: 0.0,
        slope_scaled_depth_bias: 0.0,
        depth_clip_enable: 1,
        multisample_enable: 0,
        antialiased_line_enable: 0,
        forced_sample_count: 0,
        conservative_raster: 0,
    }
}

fn create_psos(
    device: *mut c_void,
    root_sig: *mut c_void,
    rtv_format: u32,
) -> Result<(*mut c_void, *mut c_void), String> {
    let f_create_pso: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12GraphicsPipelineStateDesc,
        *const Guid,
        *mut *mut c_void,
    ) -> i32 = unsafe { std::mem::transmute(vtbl_slot(device, 10)) };

    // 1. 3D Mesh PSO (`vs_mesh` + `ps_mesh`, depth test + write enabled)
    let mesh_elems = [
        D3D12InputElementDesc {
            semantic_name: b"POSITION\0".as_ptr(),
            semantic_index: 0,
            format: DXGI_FORMAT_R32G32B32_FLOAT,
            input_slot: 0,
            aligned_byte_offset: 0,
            input_slot_class: 0,
            instance_data_step_rate: 0,
        },
        D3D12InputElementDesc {
            semantic_name: b"NORMAL\0".as_ptr(),
            semantic_index: 0,
            format: DXGI_FORMAT_R32G32B32_FLOAT,
            input_slot: 0,
            aligned_byte_offset: 12,
            input_slot_class: 0,
            instance_data_step_rate: 0,
        },
        D3D12InputElementDesc {
            semantic_name: b"TEXCOORD\0".as_ptr(),
            semantic_index: 0,
            format: DXGI_FORMAT_R32G32_FLOAT,
            input_slot: 0,
            aligned_byte_offset: 24,
            input_slot_class: 0,
            instance_data_step_rate: 0,
        },
        D3D12InputElementDesc {
            semantic_name: b"TEXCOORD\0".as_ptr(),
            semantic_index: 1,
            format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            input_slot: 1,
            aligned_byte_offset: 0,
            input_slot_class: 1,
            instance_data_step_rate: 1,
        },
        D3D12InputElementDesc {
            semantic_name: b"TEXCOORD\0".as_ptr(),
            semantic_index: 2,
            format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            input_slot: 1,
            aligned_byte_offset: 16,
            input_slot_class: 1,
            instance_data_step_rate: 1,
        },
        D3D12InputElementDesc {
            semantic_name: b"TEXCOORD\0".as_ptr(),
            semantic_index: 3,
            format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            input_slot: 1,
            aligned_byte_offset: 32,
            input_slot_class: 1,
            instance_data_step_rate: 1,
        },
        D3D12InputElementDesc {
            semantic_name: b"TEXCOORD\0".as_ptr(),
            semantic_index: 4,
            format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            input_slot: 1,
            aligned_byte_offset: 48,
            input_slot_class: 1,
            instance_data_step_rate: 1,
        },
    ];

    let mut mesh_desc: D3D12GraphicsPipelineStateDesc = unsafe { zeroed() };
    mesh_desc.root_signature = root_sig;
    mesh_desc.vs = D3D12ShaderBytecode {
        bytecode: VS_MESH_DXBC.as_ptr() as *const c_void,
        length: VS_MESH_DXBC.len(),
    };
    mesh_desc.ps = D3D12ShaderBytecode {
        bytecode: PS_MESH_DXBC.as_ptr() as *const c_void,
        length: PS_MESH_DXBC.len(),
    };
    mesh_desc.blend_state = default_alpha_blend_desc();
    mesh_desc.sample_mask = u32::MAX;
    mesh_desc.rasterizer_state = default_rasterizer_desc();
    let default_stencil_op = D3D12DepthStencilOpDesc {
        stencil_fail_op: 1,       // KEEP
        stencil_depth_fail_op: 1, // KEEP
        stencil_pass_op: 1,       // KEEP
        stencil_func: 8,          // ALWAYS
    };
    mesh_desc.depth_stencil_state = D3D12DepthStencilDesc {
        depth_enable: 1,
        depth_write_mask: 1, // ALL
        depth_func: D3D12_COMPARISON_FUNC_LESS_EQUAL,
        stencil_enable: 0,
        stencil_read_mask: 0xFF,
        stencil_write_mask: 0xFF,
        _pad: [0; 2],
        front_face: default_stencil_op,
        back_face: default_stencil_op,
    };
    mesh_desc.input_layout = D3D12InputLayoutDesc {
        elements: mesh_elems.as_ptr(),
        num_elements: mesh_elems.len() as u32,
        _pad: 0,
    };
    mesh_desc.primitive_topology_type = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
    mesh_desc.num_render_targets = 1;
    mesh_desc.rtv_formats[0] = rtv_format;
    mesh_desc.dsv_format = DXGI_FORMAT_D32_FLOAT;
    mesh_desc.sample_desc = DxgiSampleDesc { count: 1, quality: 0 };

    let mut pso_mesh = null_mut();
    let hr = unsafe { f_create_pso(device, &mesh_desc, &IID_ID3D12_PIPELINE_STATE, &mut pso_mesh) };
    if hr < 0 || pso_mesh.is_null() {
        return Err(format!("CreateGraphicsPipelineState(mesh fmt={rtv_format}) failed hr={hr:#x}"));
    }

    // 2. Sprite PSO (`vs_sprite` + `ps_sprite`, depth test ON, depth write OFF)
    let sprite_elems = [
        D3D12InputElementDesc {
            semantic_name: b"TEXCOORD\0".as_ptr(),
            semantic_index: 0,
            format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            input_slot: 0,
            aligned_byte_offset: 0,
            input_slot_class: 1,
            instance_data_step_rate: 1,
        },
        D3D12InputElementDesc {
            semantic_name: b"TEXCOORD\0".as_ptr(),
            semantic_index: 1,
            format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            input_slot: 0,
            aligned_byte_offset: 16,
            input_slot_class: 1,
            instance_data_step_rate: 1,
        },
        D3D12InputElementDesc {
            semantic_name: b"TEXCOORD\0".as_ptr(),
            semantic_index: 2,
            format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            input_slot: 0,
            aligned_byte_offset: 32,
            input_slot_class: 1,
            instance_data_step_rate: 1,
        },
        D3D12InputElementDesc {
            semantic_name: b"TEXCOORD\0".as_ptr(),
            semantic_index: 3,
            format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            input_slot: 0,
            aligned_byte_offset: 48,
            input_slot_class: 1,
            instance_data_step_rate: 1,
        },
        D3D12InputElementDesc {
            semantic_name: b"TEXCOORD\0".as_ptr(),
            semantic_index: 4,
            format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            input_slot: 0,
            aligned_byte_offset: 64,
            input_slot_class: 1,
            instance_data_step_rate: 1,
        },
    ];

    let mut sprite_desc = mesh_desc;
    sprite_desc.vs = D3D12ShaderBytecode {
        bytecode: VS_SPRITE_DXBC.as_ptr() as *const c_void,
        length: VS_SPRITE_DXBC.len(),
    };
    sprite_desc.ps = D3D12ShaderBytecode {
        bytecode: PS_SPRITE_DXBC.as_ptr() as *const c_void,
        length: PS_SPRITE_DXBC.len(),
    };
    sprite_desc.depth_stencil_state.depth_write_mask = 0; // ZERO (read-only depth vs 3D ropes)
    sprite_desc.input_layout = D3D12InputLayoutDesc {
        elements: sprite_elems.as_ptr(),
        num_elements: sprite_elems.len() as u32,
        _pad: 0,
    };

    let mut pso_sprite = null_mut();
    let hr =
        unsafe { f_create_pso(device, &sprite_desc, &IID_ID3D12_PIPELINE_STATE, &mut pso_sprite) };
    if hr < 0 || pso_sprite.is_null() {
        unsafe { com_release(pso_mesh) };
        return Err(format!(
            "CreateGraphicsPipelineState(sprite fmt={rtv_format}) failed hr={hr:#x}"
        ));
    }

    Ok((pso_mesh, pso_sprite))
}

#[allow(clippy::too_many_arguments)]
fn upload_static_assets(
    device: *mut c_void,
    queue: *mut c_void,
    _alloc: *mut c_void,
    cmd_list: *mut c_void,
    fence: *mut c_void,
    fence_event: HANDLE,
    srv_heap: *mut c_void,
    srv_inc: u32,
    assets: &OcumAssets,
) -> Result<(*mut c_void, [MeshGpuSpan; 3], [*mut c_void; 3]), String> {
    // 1. Lay out static mesh buffer (`DropL`, `DropM`, `DropS` VBs + IBs, 16-byte aligned).
    let mut geo_total = 0usize;
    let mut geo_offsets = [(0usize, 0usize); 3];
    for (i, m) in assets.meshes.iter().enumerate() {
        let vb_off = (geo_total + 15) & !15;
        let ib_off = (vb_off + m.vertex_bytes.len() + 15) & !15;
        geo_offsets[i] = (vb_off, ib_off);
        geo_total = (ib_off + m.index_bytes.len() + 15) & !15;
    }

    // 2. Lay out texture staging offsets (512-byte placement alignment, 256-byte row pitch alignment).
    let mut staging_total = (geo_total + 511) & !511;
    let mut tex_staging:[Vec<(usize,u32,u32,u32)>;3]=Default::default();
    let formats=[DXGI_FORMAT_R8G8B8A8_UNORM,DXGI_FORMAT_BC7_UNORM,DXGI_FORMAT_R8G8B8A8_UNORM];
    for (i,t) in assets.textures.iter().enumerate(){
        for m in 0..if i==1 {7}else{1}{
            let row=(t.width>>m)*4; // BC7 is 16 bytes per 4x4 block
            let rows=(t.height>>m)/if i==1{4}else{1};
            let pitch=(row+255)&!255;
            let off=(staging_total+511)&!511;
            tex_staging[i].push((off,pitch,row,rows));
            staging_total=off+(pitch*rows) as usize;
        }
    }

    let staging_buf = create_buffer(
        device,
        D3D12_HEAP_TYPE_UPLOAD,
        staging_total as u64,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )?;
    let static_geo_buf = create_buffer(
        device,
        D3D12_HEAP_TYPE_DEFAULT,
        geo_total as u64,
        D3D12_RESOURCE_STATE_COPY_DEST,
    )?;
    let mut textures = [null_mut(); 3];
    for (i, t) in assets.textures.iter().enumerate() {
        textures[i] = create_texture_2d(device,t.width,t.height,formats[i],tex_staging[i].len() as u16)?;
    }

    // Fill staging buffer on CPU
    let mapped = unsafe { resource_map(staging_buf) }
        .map_err(|hr| format!("Map staging failed hr={hr:#x}"))?;
    for (i, m) in assets.meshes.iter().enumerate() {
        let (vb_off, ib_off) = geo_offsets[i];
        unsafe {
            std::ptr::copy_nonoverlapping(
                m.vertex_bytes.as_ptr(),
                mapped.add(vb_off),
                m.vertex_bytes.len(),
            );
            std::ptr::copy_nonoverlapping(
                m.index_bytes.as_ptr(),
                mapped.add(ib_off),
                m.index_bytes.len(),
            );
        }
    }
    for (i, t) in assets.textures.iter().enumerate() {
        let data=if i==1{&t.bc7}else{&t.rgba};
        let mut cursor=0;
        for &(off,pitch,row,rows) in &tex_staging[i]{
            for y in 0..rows as usize{
                let end=cursor+row as usize;
                let src=&data[cursor..end];
                unsafe{std::ptr::copy_nonoverlapping(src.as_ptr(),mapped.add(off+y*pitch as usize),src.len())};
                cursor=end;
            }
        }
    }
    unsafe { resource_unmap(staging_buf) };

    // Record one-time copies (`cmd_list` was just created open on `alloc`).
    let f_copy_buf: unsafe extern "system" fn(*mut c_void, *mut c_void, u64, *mut c_void, u64, u64) =
        unsafe { std::mem::transmute(vtbl_slot(cmd_list, 15)) };
    unsafe { f_copy_buf(cmd_list, static_geo_buf, 0, staging_buf, 0, geo_total as u64) };
    cmd_barrier(
        cmd_list,
        static_geo_buf,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    );

    let f_copy_tex: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12TextureCopyLocation,
        u32,
        u32,
        u32,
        *const D3D12TextureCopyLocation,
        *const c_void,
    ) = unsafe { std::mem::transmute(vtbl_slot(cmd_list, 16)) };

    let srv_base = unsafe { heap_cpu_start(srv_heap) };
    let f_create_srv: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const D3D12ShaderResourceViewDesc,
        D3D12CpuDescriptorHandle,
    ) = unsafe { std::mem::transmute(vtbl_slot(device, 18)) };

    for (i, t) in assets.textures.iter().enumerate() {
        for (m,&(base_off,row_pitch,_,_)) in tex_staging[i].iter().enumerate(){
        let dst_loc = D3D12TextureCopyLocation {
            resource: textures[i],
            ty: 0, // SUBRESOURCE_INDEX
            _pad: 0,
            u: D3D12TextureCopyUnion { subresource_index: m as u32 },
        };
        let src_loc = D3D12TextureCopyLocation {
            resource: staging_buf,
            ty: 1, // PLACED_FOOTPRINT
            _pad: 0,
            u: D3D12TextureCopyUnion {
                placed_footprint: D3D12PlacedSubresourceFootprint {
                    offset: base_off as u64,
                    footprint: D3D12SubresourceFootprint {
                        format: formats[i],
                        width: t.width>>m,
                        height: t.height>>m,
                        depth: 1,
                        row_pitch,
                    },
                    _pad: 0,
                },
            },
        };
        unsafe { f_copy_tex(cmd_list, &dst_loc, 0, 0, 0, &src_loc, null()) };
        }
        cmd_barrier(
            cmd_list,
            textures[i],
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
        );

        let srv_desc = D3D12ShaderResourceViewDesc {
            format: formats[i],
            view_dimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            shader_4_component_mapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            _pad: 0,
            tex2d: D3D12Tex2dSrv {
                most_detailed_mip: 0,
                mip_levels: tex_staging[i].len() as u32,
                plane_slice: 0,
                resource_min_lod_clamp: 0.0,
                _pad: [0; 2],
            },
        };
        let h = D3D12CpuDescriptorHandle {
            ptr: srv_base.ptr + i * (srv_inc as usize),
        };
        unsafe { f_create_srv(device, textures[i], &srv_desc, h) };
    }

    let f_close: unsafe extern "system" fn(*mut c_void) -> i32 =
        unsafe { std::mem::transmute(vtbl_slot(cmd_list, 9)) };
    let hr = unsafe { f_close(cmd_list) };
    if hr < 0 {
        unsafe { com_release(staging_buf) };
        return Err(format!("upload cmdlist Close failed hr={hr:#x}"));
    }

    let orig_exec: FnExecuteCommandLists =
        unsafe { std::mem::transmute(ORIG_EXEC_CMD_LISTS.load(Ordering::Acquire)) };
    let lists = [cmd_list];
    unsafe { orig_exec(queue, 1, lists.as_ptr()) };

    // Wait for upload completion before releasing temporary staging buffer.
    if unsafe { queue_signal(queue, fence, 1) } >= 0 {
        unsafe {
            if fence_completed_value(fence) < 1 {
                let _ = fence_set_event_on_completion(fence, 1, fence_event);
                WaitForSingleObject(fence_event, INFINITE);
            }
        }
    }
    unsafe { com_release(staging_buf) };

    let geo_va = unsafe { resource_gpu_va(static_geo_buf) };
    let mesh_spans = std::array::from_fn(|i| {
        let (vb_off, ib_off) = geo_offsets[i];
        MeshGpuSpan {
            vb_view: D3D12VertexBufferView {
                buffer_location: geo_va + vb_off as u64,
                size_in_bytes: assets.meshes[i].vertex_bytes.len() as u32,
                stride_in_bytes: 32,
            },
            ib_view: D3D12IndexBufferView {
                buffer_location: geo_va + ib_off as u64,
                size_in_bytes: assets.meshes[i].index_bytes.len() as u32,
                format: DXGI_FORMAT_R16_UINT,
            },
            index_count: assets.meshes[i].index_count,
        }
    });

    Ok((static_geo_buf, mesh_spans, textures))
}

#[cfg(test)]
#[path = "placement_gpu_test.rs"]
mod placement_gpu_test;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_presents_and_nested_presents_never_submit() {
        assert!(enter_present(1).is_none());
        let outer = enter_present(0).unwrap();
        assert!(enter_present(0).is_none());
        drop(outer);
        assert!(enter_present(0).is_some());
    }

    #[test]
    fn bundled_ocum_assets_and_shaders_load_cleanly() {
        assert!(VS_MESH_DXBC.len() > 256 && &VS_MESH_DXBC[0..4] == b"DXBC");
        assert!(PS_MESH_DXBC.len() > 256 && &PS_MESH_DXBC[0..4] == b"DXBC");
        assert!(VS_SPRITE_DXBC.len() > 256 && &VS_SPRITE_DXBC[0..4] == b"DXBC");
        assert!(PS_SPRITE_DXBC.len() > 256 && &PS_SPRITE_DXBC[0..4] == b"DXBC");

        let ocum_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("climax")
            .join("ocum");
        let assets = load_ocum_assets_from_dir(&ocum_dir)
            .expect("bundled OCum Ascended binary meshes & textures must parse");
        assert_eq!(assets.meshes[0].index_count, 576 * 3); // DropL
        assert_eq!(assets.meshes[1].index_count, 384 * 3); // DropM
        assert_eq!(assets.meshes[2].index_count, 288 * 3); // DropS
        for m in &assets.meshes {
            assert!(m.extent.tip.y > 0.0 && m.extent.length > m.extent.tip.y);
            assert_eq!(m.vertex_bytes.len() % 32, 0);
            assert_eq!(m.index_bytes.len(), (m.index_count as usize) * 2);
        }
        for t in &assets.textures {
            assert_eq!(t.width, 256);
            assert_eq!(t.height, 256);
            assert_eq!(t.rgba.len(), 256 * 256 * 4);
        }
    }
}
