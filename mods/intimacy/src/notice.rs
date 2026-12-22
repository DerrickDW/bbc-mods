//! Posts only through the BBC host's existing title-checked feed helpers.
use crate::{feed::{Dialog,Request},native_ui,rva};
use std::{ffi::CString,sync::{Mutex,atomic::Ordering},time::{Duration,Instant}};

static DIALOG:Dialog=Dialog::new();
const LABEL:u32=0xbbc7_1800;
struct Entry {
    token:u32, handle:u32, deadline:Instant, modal:bool, answer:u32,
    // Keep title and body valid while the title owns the notification.
    _text:[CString;2]
}
static ITEMS:Mutex<Vec<Entry>>=Mutex::new(Vec::new());
pub fn occupied()->bool {DIALOG.active()}
pub fn input(button:u32)->bool {DIALOG.input(button)}

fn labels(request:Option<&Request>) {
    for i in 0..5 {
        bbc_mods::pause_entries::set_dynamic_label(LABEL+i as u32,request.and_then(|r|r.text(i)));
    }
}
fn close(item:&mut Entry) {
    if item.handle==0 {return;}
    if item.modal {
        unsafe {rva::dismiss_modal_dialog_locked(item.handle)};
        DIALOG.release(item.token);
        labels(None);
    } else if Instant::now()<item.deadline {
        unsafe {rva::dismiss_feed_toast_locked(item.handle)};
    }
    item.handle=0;
}

fn post(token:u32,r:&Request)->i32 {
    if !r.valid() {return -1;}
    {
        let items=ITEMS.lock().unwrap_or_else(|e|e.into_inner());
        if items.len()>=32 || items.iter().any(|n|n.token==token) {return -2;}
    }
    let text=[CString::new(r.text(0).unwrap_or("")).unwrap_or_default(),
              CString::new(r.text(1).unwrap_or("")).unwrap_or_default()];
    let modal=r.buttons>0;
    let ms=if modal {r.duration_ms} else {r.duration_ms.clamp(1500,15000)};
    let handle=if modal {
        if native_ui::ORIG_UI_EVENT_DISPATCH.load(Ordering::Acquire)==0 ||
            native_ui::is_modal_open() || !DIALOG.reserve(token,r.buttons) {return -2;}
        labels(Some(r));
        let option=if r.buttons==3 {LABEL+3} else {0};
        let back=if r.buttons>=2 {LABEL+1+r.buttons} else {0};
        let result=unsafe {rva::post_modal_dialog_locked(LABEL,LABEL+1,LABEL+2,option,back)};
        if result==0 { DIALOG.release(token); labels(None); }
        result
    } else {
        unsafe {rva::post_feed_toast_locked(&text[0],&text[1],ms as f32/1000.0)}
    };
    if handle==0 {return -3;}
    let deadline=Instant::now()+Duration::from_millis(ms as u64);
    ITEMS.lock().unwrap_or_else(|e|e.into_inner()).push(Entry{
        token,handle,deadline,modal,answer:0,_text:text
    });
    1
}

// Process a request only on the script callback thread, with the host frame
// guard still held. The dispatch hook only touches the atomic dialog state.
pub unsafe fn process(op:u32,token:u32,data:*const Request)->i32 {
    if !bbc_mods::frame::on_script_thread() || token==0 {return -3;}
    if op==1 {
        if data.is_null() {return -1;}
        return post(token,unsafe {&*data});
    }
    if op==5 {
        return ITEMS.lock().unwrap_or_else(|e|e.into_inner()).iter().find(|e|e.token==token)
            .map_or(0,|e|e.handle as i32);
    }
    if !(2..=4).contains(&op) {return -1;}
    let mut item={
        let mut items=ITEMS.lock().unwrap_or_else(|e|e.into_inner());
        let Some(i)=items.iter().position(|e|e.token==token) else {return -1;};
        items.swap_remove(i)
    };
    if op==2 || Instant::now()>=item.deadline {
        close(&mut item);
        return if op==2 {1} else {-1};
    }
    if item.modal && item.handle!=0 {
        item.answer=DIALOG.answer(token);
        if item.answer!=0 {close(&mut item);}
    }
    let result=if op==3 {std::mem::take(&mut item.answer)} else {1};
    ITEMS.lock().unwrap_or_else(|e|e.into_inner()).push(item);
    result as i32
}
