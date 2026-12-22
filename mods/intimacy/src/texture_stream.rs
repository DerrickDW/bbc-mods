//! Optional BBC texture client on the host's existing title storage queue.
//! Input is an opened title file identifier. No files are modified here.
use std::{collections::HashMap,ffi::{CString,c_char},sync::{Mutex,OnceLock}};
pub type Lookup = unsafe extern "C" fn(*const c_char,u64,u32,u32)->*const u8;
static CLIENT: OnceLock<Lookup> = OnceLock::new();
static FILES: OnceLock<Mutex<HashMap<usize,CString>>> = OnceLock::new();

pub fn register(client: Option<Lookup>) -> bool {
    client.is_some_and(|f|CLIENT.set(f).is_ok() || CLIENT.get().is_some_and(|old|std::ptr::fn_addr_eq(*old,f)))
}

pub fn opened(id:usize,path:&str){
    if id==0{return;}
    let name=path.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut files=FILES.get_or_init(Default::default).lock().unwrap_or_else(|p|p.into_inner());
    // A new non-texture file can reuse a previous file object's address.
    files.remove(&id);
    if files.len()<4096 && name.len()>5 && name.len()<=255
        && name.to_ascii_lowercase().ends_with(".ttpf") && let Ok(label)=CString::new(name) {
        files.insert(id,label);
    }
}
pub fn lookup(id:usize,options:u64,offset:u64,stored:u32,size:u32)->Option<usize>{
    // Only ordinary file-to-buffer requests. Compression flags on the original
    // read are irrelevant because the replacement has already been decoded.
    if id==0 || options & !31 != 0 || stored==0 || size==0 || offset.checked_add(stored.into()).is_none(){return None;}
    let callback=CLIENT.get()?;
    let files=FILES.get()?.lock().ok()?;
    let name=files.get(&id)?;
    // The BBC adapter retains every loaned allocation until shutdown. Lookup
    // has no user callbacks and never calls back into the storage system.
    let data=unsafe{callback(name.as_ptr(),offset,stored,size)};
    (!data.is_null()).then_some(data as usize)
}

#[cfg(test)]
mod tests{
    use super::*;
    static PIXELS:[u8;4]=[1,2,3,4];
    unsafe extern "C" fn sample(name:*const c_char,offset:u64,stored:u32,size:u32)->*const u8{
        let name=unsafe{std::ffi::CStr::from_ptr(name)};
        if name.to_bytes()==b"ttdb_cars.ttpf" && offset==0x100000010 && stored==3 && size==4 {PIXELS.as_ptr()} else {std::ptr::null()}
    }
    #[test] fn route_and_reuse(){
        opened(1,r"G:\data\ttdb\vehicles\ttdb_cars.ttpf");
        assert!(register(Some(sample)));
        assert_eq!(lookup(1,3,0x100000010,3,4),Some(PIXELS.as_ptr() as usize));
        assert_eq!(lookup(1,1,0x100000010,3,5),None);
        assert_eq!(lookup(1,1<<22,0x100000010,3,4),None);
        opened(1,"data/names.dat");
        assert_eq!(lookup(1,1,0x100000010,3,4),None);
    }
}
