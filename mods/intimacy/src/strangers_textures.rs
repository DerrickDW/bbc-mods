//! Phone art supplied by the mod to the title's own DirectStorage queues.
//! The stock archive is opened read-only to identify the exact texture ranges.
//! No installed game or runner file is ever rewritten.
use crate::strangers::{self, CAPACITY, SLOT_TEX};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

const ICON: u64 = 0x7F76_BAFA_77B6_7264;
const PHOTO_BYTES: usize = 512 * 1024 / 2;
const ICON_BYTES: usize = 128 * 128;
const EMPTY: &[u8; PHOTO_BYTES] = include_bytes!("../assets/strangers/empty-card.bc1");
const APP: &[u8; ICON_BYTES] = include_bytes!("../assets/strangers/app-icon.bc7");
const ICON_SLOT: usize = CAPACITY + 1;
const COUNT: usize = CAPACITY + 2;

// The queues retain borrowed memory asynchronously. Publish one immutable
// allocation per slot until process exit (at most 31 * 256 KiB). On deletion
// hide the old bytes immediately and retire that slot until next launch.
struct Picture {
    data: OnceLock<Box<[u8]>>,
    hidden: AtomicBool,
}
impl Picture {
    const fn new() -> Self {
        Self {
            data: OnceLock::new(),
            hidden: AtomicBool::new(false),
        }
    }
    fn bytes(&self) -> Option<&[u8]> {
        if self.hidden.load(Ordering::Acquire) {
            None
        } else {
            self.data.get().map(|d| d.as_ref())
        }
    }
}
static PHOTOS: [Picture; CAPACITY] = [const { Picture::new() }; CAPACITY];

fn portrait_path(dir: &Path, slot: usize) -> PathBuf {
    dir.join(format!("portrait-{slot:02}.bc1"))
}

fn read_portrait(path: &Path) -> Option<Box<[u8]>> {
    let mut f = File::open(path).ok()?;
    if f.metadata().ok()?.len() != PHOTO_BYTES as u64 {
        return None;
    }
    let mut data = vec![0; PHOTO_BYTES];
    f.read_exact(&mut data).ok()?;
    Some(data.into_boxed_slice())
}

fn write_portrait(dir: &Path, slot: usize, data: &[u8]) -> io::Result<()> {
    if data.len() != PHOTO_BYTES || slot >= CAPACITY {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        "portrait-{slot:02}-{}-{}.tmp",
        std::process::id(),
        crate::now_ms()
    ));
    let mut file = File::options().write(true).create_new(true).open(&tmp)?;
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, portrait_path(dir, slot))
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn load(slot: usize) {
    if let (Some(dir), Some(pic)) = (strangers::dir(), PHOTOS.get(slot))
        && let Some(data) = read_portrait(&portrait_path(&dir, slot))
    {
        let _ = pic.data.set(data);
    }
}

pub fn has_photo(slot: usize) -> bool {
    PHOTOS.get(slot).is_some_and(|p| p.bytes().is_some())
}

pub fn store(slot: usize, data: &[u8]) -> bool {
    let (Some(dir), Some(pic)) = (strangers::dir(), PHOTOS.get(slot)) else {
        return false;
    };
    if pic.data.get().is_some() {
        return false;
    }
    if let Err(e) = write_portrait(&dir, slot, data) {
        tracing::warn!("intimacy/strangers: could not save portrait {slot}: {e}");
        return false;
    }
    if pic.data.set(data.into()).is_err() {
        return false;
    }
    pic.hidden.store(false, Ordering::Release);
    true
}

pub fn clear(slot: usize) -> bool {
    let (Some(dir), Some(pic)) = (strangers::dir(), PHOTOS.get(slot)) else {
        return false;
    };
    match fs::remove_file(portrait_path(&dir, slot)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return false,
        _ => {}
    }
    pic.hidden.store(true, Ordering::Release);
    true
}

#[derive(Copy, Clone, Default, Debug)]
struct Chunk {
    start: u64,
    packed: u32,
    padded: u32,
    slot: usize,
}
type Table = [Chunk; COUNT];

fn word(f: &mut File) -> Option<u32> {
    let mut b = [0; 4];
    f.read_exact(&mut b).ok()?;
    Some(u32::from_le_bytes(b))
}

// Same RDS5 and ETPF layout as the existing Pester patcher. Resolve by
// texture hash and geometry so stock and patched physical offsets both work.
fn index(path: &Path) -> Option<Table> {
    use std::collections::HashMap;
    let mut f = File::open(path).ok()?;
    let length = f.metadata().ok()?.len();
    if word(&mut f)? != u32::from_le_bytes(*b"RDS5") {
        return None;
    }
    let n = word(&mut f)? as usize;
    if !(4..=200000).contains(&n) {
        return None;
    }
    f.seek(SeekFrom::Start(16)).ok()?;
    let etpf = (word(&mut f)? as u64) << 8;
    if etpf < 24 + 8 * n as u64 || etpf >= length {
        return None;
    }
    f.seek(SeekFrom::Start(24)).ok()?;
    let mut bytes = vec![0u8; n * 8];
    f.read_exact(&mut bytes).ok()?;
    let mut chunks = HashMap::new();
    let (mut start, mut v) = (etpf, 0u64);
    // Each boundary ends one chunk and describes the next chunk's encoding.
    let mut encoding = (0u32, 0u32);
    for pair in bytes.chunks_exact(8).take(n - 1) {
        let a = u32::from_le_bytes(pair[..4].try_into().ok()?);
        let b = u32::from_le_bytes(pair[4..].try_into().ok()?);
        let end = ((a & 0x03ff_ffff) as u64) << 8;
        let vend = (((b & 0x000f_ffff) as u64) << 14) + (((a >> 30) as u64) << 12);
        if end <= start || end > length || vend <= v {
            return None;
        }
        if encoding.0 == 8 {
            let padded = u32::try_from(end - start).ok()?;
            let packed = padded.checked_sub(encoding.1)?;
            chunks.insert(
                v,
                (
                    vend - v,
                    Chunk {
                        start,
                        packed,
                        padded,
                        slot: 0,
                    },
                ),
            );
        }
        encoding = ((a >> 26) & 15, b >> 20);
        start = end;
        v = vend;
    }
    if start != length {
        return None;
    }
    f.seek(SeekFrom::Start(etpf)).ok()?;
    if word(&mut f)? != u32::from_le_bytes(*b"ETPF") {
        return None;
    }
    f.seek(SeekFrom::Current(4)).ok()?;
    let count = word(&mut f)? as usize;
    if !(1..=200000).contains(&count) {
        return None;
    }
    f.seek(SeekFrom::Current(4)).ok()?;
    let mut desc = vec![0u8; count * 24];
    f.read_exact(&mut desc).ok()?;
    let (records, hashes) = desc.split_at(count * 16);
    let mut table = [Chunk::default(); COUNT];
    for (entry, hash) in records.chunks_exact(16).zip(hashes.chunks_exact(8)) {
        let key = u64::from_le_bytes(hash.try_into().ok()?);
        let slot = if key == ICON {
            ICON_SLOT
        } else if let Some(i) = SLOT_TEX.iter().position(|&k| k == key) {
            i
        } else {
            continue;
        };
        let d0 = u32::from_le_bytes(entry[..4].try_into().ok()?);
        let d1 = u32::from_le_bytes(entry[4..8].try_into().ok()?);
        let d2 = u32::from_le_bytes(entry[8..12].try_into().ok()?);
        let (size, mut chunk) = *chunks.get(&(((d2 & 0x001f_ffff) as u64) << 12))?;
        let dimensions = ((d0 & 0x3fff) + 1, ((d0 >> 14) & 0x3fff) + 1, d1, size);
        let expected = if slot == ICON_SLOT {
            (128, 128, 0x01200310, ICON_BYTES as u64)
        } else {
            (512, 1024, 0x00200239, PHOTO_BYTES as u64)
        };
        if dimensions != expected || table[slot].start != 0 || chunk.packed == 0 {
            return None;
        }
        chunk.slot = slot;
        table[slot] = chunk;
    }
    table.sort_by_key(|t| t.start);
    if table[0].start == 0 || table.windows(2).any(|w| w[0].start == w[1].start) {
        return None;
    }
    Some(table)
}

fn pixels(slot: usize) -> &'static [u8] {
    if slot == ICON_SLOT {
        return APP;
    }
    PHOTOS.get(slot).and_then(Picture::bytes).unwrap_or(EMPTY)
}

// The title uses the Xbox 0x48-byte DSTORAGE_REQUEST ABI. Both runtimes
// support uncompressed memory sources, preserving destination and queue order.
#[derive(Clone, Copy)]
#[repr(C)]
struct Request {
    options: u64,
    destination: usize,
    page_offset: u64,
    destination_size: u32,
    source: usize,
    offset: u64,
    source_size: u32,
    intermediate_size: u32,
    tag: u64,
    name: usize,
}
const _: () = assert!(size_of::<Request>() == 0x48 && std::mem::offset_of!(Request, source) == 0x20);
const ZLIB: u64 = 1;
const MEMORY: u64 = 1 << 22;

fn substitute(table: &Table, input: &Request) -> Option<Request> {
    if input.options != ZLIB || input.destination == 0 || input.source == 0 {
        return None;
    }
    let item = table.get(table.binary_search_by_key(&input.offset, |t| t.start).ok()?)?;
    if input.source_size != item.packed && input.source_size != item.padded {
        return None;
    }
    let data = pixels(item.slot);
    if input.destination_size as usize != data.len() {
        return None;
    }
    Some(Request {
        options: MEMORY,
        source: data.as_ptr() as usize,
        offset: 0,
        source_size: input.destination_size,
        intermediate_size: 0,
        ..*input
    })
}

const UI_ARCHIVE: &str = r"data\ttdb\ui\ttdb_ui.ttpf";

fn is_ui(path: &str) -> bool {
    let path = path.replace('/', "\\").to_ascii_lowercase();
    let path = path
        .strip_prefix("g:")
        .unwrap_or(&path)
        .trim_start_matches('\\')
        .trim_start_matches(".\\");
    path == UI_ARCHIVE
}

// Only the mapped title's XCRDAPI import is redirected. Do not patch system
// or runner code. Both runners use the same factory, file and core queue methods.
const FACTORY_IMPORT: usize = 0x06793FB8;
const IMPORT_NAME: usize = 0x06797388;
const IMPORT_THUNK: usize = 0x06792B40;
type Out = *mut usize;
type GetFactory = unsafe extern "system" fn(*const u8, Out) -> i32;
type Open = unsafe extern "system" fn(usize, *const u16, *const u8, Out) -> i32;
type Create = unsafe extern "system" fn(usize, *const u8, *const u8, Out) -> i32;
type Enqueue = unsafe extern "system" fn(usize, *const Request);

#[repr(C)]
struct FactoryView {
    methods: usize,
    area: &'static str,
}
struct Factory {
    original: usize,
    view: FactoryView,
    open: Open,
    create: Create,
}
struct QueueMethods {
    original: usize,
    methods: [usize; 16],
    enqueue: Enqueue,
}
static GET: OnceLock<GetFactory> = OnceLock::new();
static TABLE: OnceLock<Table> = OnceLock::new();
static FACTORY: OnceLock<Factory> = OnceLock::new();
static QUEUE: OnceLock<QueueMethods> = OnceLock::new();
static UI_FILE: OnceLock<[usize; 8]> = OnceLock::new();
static GAME_UI: OnceLock<PathBuf> = OnceLock::new();
static INSTALLED: AtomicBool = AtomicBool::new(false);

pub fn ready() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

fn in_runner(address: usize) -> bool {
    use windows_sys::Win32::System::{
        LibraryLoader::GetModuleHandleW,
        Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, VirtualQuery},
    };
    let mut info = MEMORY_BASIC_INFORMATION::default();
    unsafe {
        VirtualQuery(address as _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) != 0
            && info.State == MEM_COMMIT
            && info.AllocationBase == GetModuleHandleW(std::ptr::null())
    }
}

pub fn install(base: usize) {
    if let Err(reason) = try_install(base) {
        tracing::warn!("intimacy/strangers: phone art disabled: {reason}");
    }
}

fn run_game_dir(args: impl IntoIterator<Item = OsString>) -> Option<PathBuf> {
    let mut args = args.into_iter().skip(1).take_while(|arg| arg != "--");
    args.find(|arg| arg.eq_ignore_ascii_case("run"))?;
    let exe = PathBuf::from(args.next()?);
    if !exe
        .file_name()?
        .eq_ignore_ascii_case("game_scarlett_master.exe")
    {
        return None;
    }
    Some(exe.parent()?.to_owned())
}

fn game_dir_line(text: &str) -> Option<&str> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.trim_matches('"'))
        .filter(|line| !line.is_empty())
}

fn ui_archive(dir: &Path) -> Option<PathBuf> {
    let path = std::path::absolute(dir.join(UI_ARCHIVE)).ok()?;
    path.is_file().then_some(path)
}

fn launcher_ui(bin: &Path) -> Option<PathBuf> {
    let home = bin.parent().filter(|_| {
        bin.file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("bin") || s.eq_ignore_ascii_case("native"))
    });
    home.into_iter().chain([bin]).find_map(|dir| {
        fs::read_to_string(dir.join("game-dir.txt"))
            .ok()
            .and_then(|text| ui_archive(&dir.join(game_dir_line(&text)?)))
            .or_else(|| {
                let cfg = fs::read_to_string(dir.join("launcher-config.json")).ok()?;
                let game = crate::keybinds::extract_json_str_field(&cfg, "gameDir")?;
                ui_archive(&dir.join(game.trim()))
            })
    })
}

fn try_install(base: usize) -> Result<(), String> {
    let path = run_game_dir(std::env::args_os())
        .as_deref()
        .and_then(ui_archive)
        .or_else(|| {
            let dir = std::env::var_os("LARP_GAME_DIR").filter(|p| !p.is_empty())?;
            ui_archive(Path::new(&dir))
        })
        .or_else(|| launcher_ui(std::env::current_exe().ok()?.parent()?))
        .ok_or("phone UI archive unavailable via run, LARP_GAME_DIR or launcher configuration")?;
    tracing::info!(path = %path.display(), "intimacy/strangers: located phone UI archive");
    let table = index(&path).ok_or("unrecognized UI texture layout")?;
    // The same supported title build and base are required by the VISF hooks.
    // Verify the original import name and its bound provider before installing.
    unsafe {
        if crate::rva::rd::<usize>(base + IMPORT_THUNK) != Some(IMPORT_NAME - 2)
            || crate::rva::rd::<[u8; 19]>(base + IMPORT_NAME) != Some(*b"DStorageGetFactory\0")
        {
            return Err("unrecognized title import".into());
        }
        let address = crate::rva::rd::<usize>(base + FACTORY_IMPORT).ok_or("missing title import")?;
        if !in_runner(address) {
            return Err("unsupported storage provider".into());
        }
        TABLE.set(table).map_err(|_| "already initialized")?;
        let _ = GAME_UI.set(path);
        let _ = GET.set(std::mem::transmute::<usize, GetFactory>(address));
        bbc_mods::host::write_slot(base + FACTORY_IMPORT, get_factory as *const () as usize)?;
    }
    INSTALLED.store(true, Ordering::Release);
    tracing::info!("intimacy/strangers: 33 native phone texture ranges indexed");
    Ok(())
}

unsafe extern "system" fn get_factory(iid: *const u8, out: Out) -> i32 {
    let Some(get) = GET.get() else { return -1 };
    let result = unsafe { get(iid, out) };
    if result < 0 || out.is_null() {
        return result;
    }
    unsafe {
        let object = *out;
        if object == 0 || !in_runner(object) {
            return result;
        }
        let table = *(object as *const usize);
        if !in_runner(table) || !in_runner(table + 15 * 8) {
            return result;
        }
        let mut methods = *(table as *const [usize; 16]);
        if !in_runner(methods[4]) || !in_runner(methods[10]) {
            return result;
        }
        let factory = FACTORY.get_or_init(|| {
            let open = std::mem::transmute::<usize, Open>(methods[4]);
            let create = std::mem::transmute::<usize, Create>(methods[10]);
            methods[4] = open_file as *const () as usize;
            methods[10] = create_queue as *const () as usize;
            // The factory is a singleton with process lifetime, like the runner's.
            static METHODS: OnceLock<[usize; 16]> = OnceLock::new();
            Factory {
                original: object,
                view: FactoryView {
                    methods: METHODS.get_or_init(|| methods).as_ptr() as usize,
                    area: "dstorage factory",
                },
                open,
                create,
            }
        });
        if object == factory.original {
            *out = std::ptr::addr_of!(factory.view) as usize;
        }
    }
    result
}

unsafe extern "system" fn open_file(_: usize, path: *const u16, iid: *const u8, out: Out) -> i32 {
    let Some(f) = FACTORY.get() else { return -1 };
    let hr = unsafe { (f.open)(f.original, path, iid, out) };
    if hr < 0 || out.is_null() || path.is_null() {
        return hr;
    }
    unsafe {
        let Some(n) = (0..32768).find(|&i| *path.add(i) == 0) else {
            return hr;
        };
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(path, n));
        crate::texture_stream::opened(*out,&name);
        if !is_ui(&name)
            && !GAME_UI.get().is_some_and(|p| {
                p.to_string_lossy()
                    .eq_ignore_ascii_case(name.trim_start_matches(r"\\?\"))
            })
        {
            return hr;
        }
        let file = *out as *mut usize;
        if file.is_null() || !in_runner(*file) || !in_runner(*file + 7 * 8) {
            return hr;
        }
        // Tag this new file with its own identical method table before returning
        // it. No retained handle, no pointer reuse, no changes to any other file.
        let methods = *(*file as *const [usize; 8]);
        let tag = UI_FILE.get_or_init(|| methods);
        if *tag == methods {
            *file = tag.as_ptr() as usize;
            tracing::info!("intimacy/strangers: title opened phone art");
        }
    }
    hr
}

unsafe extern "system" fn create_queue(_: usize, desc: *const u8, iid: *const u8, out: Out) -> i32 {
    let Some(f) = FACTORY.get() else { return -1 };
    let hr = unsafe { (f.create)(f.original, desc, iid, out) };
    if hr < 0 || out.is_null() || desc.is_null() {
        return hr;
    }
    unsafe {
        if desc.cast::<u64>().read_unaligned() != 0 {
            return hr;
        }
        let obj = *out as *mut usize;
        if obj.is_null() || !in_runner(*obj) || !in_runner(*obj + 11 * 8) {
            return hr;
        }
        let core = *(*obj as *const [usize; 12]);
        if !in_runner(core[3]) || !in_runner(core[11]) {
            return hr;
        }
        let queue = QUEUE.get_or_init(|| {
            let original = *obj;
            // LARP 1.2.5 has four trailing unsupported entries. VODKA and
            // newer LARP stop at 12. Never read past the shorter vtable.
            let mut methods = [core[11]; 16];
            methods[..12].copy_from_slice(&core);
            let enqueue = std::mem::transmute::<usize, Enqueue>(methods[3]);
            methods[3] = enqueue_request as *const () as usize;
            QueueMethods {
                original,
                methods,
                enqueue,
            }
        });
        if *obj == queue.original {
            *obj = queue.methods.as_ptr() as usize;
        }
    }
    hr
}

unsafe extern "system" fn enqueue_request(this: usize, request: *const Request) {
    let Some(queue) = QUEUE.get() else { return };
    if let Some(r)=unsafe{request.as_ref()}
        && r.destination!=0
        && let Some(bytes)=crate::texture_stream::lookup(r.source,r.options,r.offset,r.source_size,r.destination_size)
    {
        let decoded=Request{options:MEMORY,source:bytes,offset:0,source_size:r.destination_size,
                            intermediate_size:0,..*r};
        unsafe{(queue.enqueue)(this,&decoded)};
        return;
    }
    // SAFETY: requests and their file source are live during EnqueueRequest.
    // The runner copies a submitted request by value before returning.
    if let Some(r) = unsafe { request.as_ref() }
        && r.options == ZLIB
        && matches!(r.destination_size, 262144 | 16384)
        && r.source != 0
        && strangers::enabled()
        && let Some(tag) = UI_FILE.get()
        && unsafe { *(r.source as *const usize) } == tag.as_ptr() as usize
        && let Some(t) = TABLE.get()
        && let Some(edited) = substitute(t, r)
    {
        static SEEN: AtomicBool = AtomicBool::new(false);
        if !SEEN.swap(true, Ordering::Relaxed) {
            tracing::info!("intimacy/strangers: first native phone texture supplied");
        }
        unsafe { (queue.enqueue)(this, &edited) };
        return;
    }
    unsafe { (queue.enqueue)(this, request) };
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_uses_only_the_launcher_target() {
        let exe = r"D:\Мои игры\Game\GAME_SCARLETT_MASTER.EXE";
        assert_eq!(
            run_game_dir(
                ["larp.exe", "run", exe, "--execute", "--", "-skipToIIS"].map(OsString::from)
            ),
            Some(PathBuf::from(r"D:\Мои игры\Game"))
        );
        assert!(run_game_dir(["larp.exe", "--", "run", exe].map(OsString::from)).is_none());
        assert!(run_game_dir(["larp.exe", "run", "--", exe].map(OsString::from)).is_none());
        assert!(run_game_dir(["larp.exe", "run", "other.exe"].map(OsString::from)).is_none());
    }

    #[test]
    fn game_dir_supports_quoted_paths_and_comments() {
        assert_eq!(
            game_dir_line("\u{feff}# launcher\r\n\r\n  \"D:\\My Games\\Game\"  \r\n"),
            Some(r"D:\My Games\Game")
        );
        assert_eq!(game_dir_line("  # no game\r\n"), None);
        assert_eq!(game_dir_line("\"\""), None);
    }

    #[test]
    #[ignore = "requires a local Larp installation and game directory, read-only"]
    fn launcher_and_run_find_installed_archive() {
        let game = PathBuf::from(std::env::var_os("VISF_TEST_GAME").unwrap());
        let bin = PathBuf::from(std::env::var_os("VISF_TEST_LARP_BIN").unwrap());
        let expected = game.join(UI_ARCHIVE).canonicalize().unwrap();
        let args = [
            bin.join("larp.exe").into_os_string(),
            "run".into(),
            game.join("game_scarlett_master.exe").into_os_string(),
            "--execute".into(),
            "--".into(),
            "-skipToIIS".into(),
        ];
        let from_run = ui_archive(&run_game_dir(args).unwrap()).unwrap();
        assert_eq!(from_run.canonicalize().unwrap(), expected);
        assert_eq!(launcher_ui(&bin).unwrap().canonicalize().unwrap(), expected);
    }

    #[test]
    fn restrict_to_ui_archive() {
        assert!(is_ui(r"G:\.\data\ttdb\ui\ttdb_ui.ttpf"));
        assert!(is_ui(r"G:/DATA/TTDB/UI/TTDB_UI.TTPF"));
        for other in [
            r"T:\data\ttdb\ui\ttdb_ui.ttpf",
            r"G:\pack\data\ttdb\ui\ttdb_ui.ttpf",
            r"G:\data\ttdb\ui\ttdb_ui.ttpf.bbc-orig",
        ] {
            assert!(!is_ui(other));
        }
    }

    fn request(c: Chunk) -> Request {
        Request {
            source: 1,
            destination: 1,
            page_offset: 0,
            destination_size: pixels(c.slot).len() as u32,
            options: ZLIB,
            offset: c.start,
            source_size: c.packed,
            intermediate_size: 0,
            tag: 111,
            name: 0,
        }
    }

    #[test]
    fn queued_requests_keep_destination_tag_and_exact_bounds() {
        let t = std::array::from_fn(|slot| Chunk {
            start: 256 * (slot + 1) as u64,
            packed: 175,
            padded: 256,
            slot,
        });
        for item in t {
            let r = request(item);
            let s = substitute(&t, &r).unwrap();
            assert_eq!(
                (s.options, s.destination, s.source_size, s.offset, s.tag),
                (MEMORY, r.destination, r.destination_size, 0, r.tag)
            );
            assert_eq!(s.source, pixels(item.slot).as_ptr() as usize);
            for invalid in [
                Request { options: MEMORY, ..r },
                Request {
                    offset: r.offset + 1,
                    ..r
                },
                Request {
                    source_size: r.source_size - 1,
                    ..r
                },
                Request {
                    destination_size: r.destination_size - 1,
                    ..r
                },
                Request { destination: 0, ..r },
                Request { source: 0, ..r },
            ] {
                assert!(substitute(&t, &invalid).is_none())
            }
        }
    }

    #[test]
    fn per_contact_portrait_is_atomic_and_reloads() {
        let d = std::env::temp_dir().join(format!("visf-art-{}-{}", std::process::id(), crate::now_ms()));
        let bytes = vec![101u8; PHOTO_BYTES];
        let path = portrait_path(&d, 0);
        write_portrait(&d, 0, &bytes).unwrap();
        assert!(write_portrait(&d, 0, &bytes[1..]).is_err());
        assert!(write_portrait(&d, CAPACITY, &bytes).is_err());
        assert_eq!(read_portrait(&path).unwrap().as_ref(), bytes.as_slice());
        let pic = Picture::new();
        pic.data.set(read_portrait(&path).unwrap()).unwrap();
        let queued = pic.bytes().unwrap();
        pic.hidden.store(true, Ordering::Release);
        assert!(pic.bytes().is_none());
        assert_eq!(queued, bytes);
        fs::remove_file(path).unwrap();
        fs::remove_dir(d).unwrap();
    }

    #[test]
    #[ignore = "requires a local game directory, read-only"]
    fn original_and_patched_layouts() {
        let game = PathBuf::from(std::env::var_os("VISF_TEST_GAME").unwrap());
        for name in ["ttdb_ui.ttpf", "ttdb_ui.ttpf.bbc-orig"] {
            let path = game.join("data/ttdb/ui").join(name);
            let table = index(&path).expect("read UI table");
            let mut found = [false; COUNT];
            for c in table {
                assert!(!found[c.slot]);
                found[c.slot] = true;
                let s = substitute(&table, &request(c)).unwrap();
                assert_eq!(
                    s.source_size as usize,
                    if c.slot == ICON_SLOT { ICON_BYTES } else { PHOTO_BYTES }
                );
            }
            assert!(found.into_iter().all(|f| f));
        }
    }
}
