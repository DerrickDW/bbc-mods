mod sidebar {include!("sidebar.rs");}
use sidebar::COUNT as SCRIPT_COUNT;
fn sidebar_rows()->&'static std::sync::Mutex<sidebar::Sidebar> {
    static ROWS:std::sync::OnceLock<std::sync::Mutex<sidebar::Sidebar>>=std::sync::OnceLock::new();
    ROWS.get_or_init(Default::default)
}
pub fn pause_request(op:u32,slot:u32,generation:u32)->i32 {
    if op==1 && (INJECT_DISABLED.load(Ordering::Acquire) ||
        [&ORIG_PAGE_HOST_ENTER,&ORIG_PAGE_HOST_EXIT,&ORIG_TEXT_LOOKUP,&ORIG_LAUNCH_NODE_EXEC]
        .iter().any(|f|f.load(Ordering::Acquire)==0)) {return -1;}
    sidebar_rows().lock().map_or(-1,|mut rows|rows.request(op,slot,generation))
}
unsafe fn insert_script_buttons(
    base:usize, stack:*mut c_void, settings:*mut c_void, text:*mut c_void,
    existing:[*mut c_void;SCRIPT_COUNT], mut position:u32
)->u32 {
    let Ok(mut state)=sidebar_rows().lock() else {return 0;};
    let routes=state.refresh();
    drop(state);
    let mut added=0;
    for (i,route) in routes.into_iter().enumerate() {
        if route==0 {continue;}
        let mut button=existing[i];
        if button.is_null() {
            if INJECT_DISABLED.load(Ordering::Acquire) {break;}
            button=unsafe {clone_settings_button(base,stack,settings,text,sidebar::LABEL+i as u32,position)};
            if button.is_null(){break;}
            added+=1;
        }
        let mut keys=Vec::new();
        unsafe {collect_keys(base,button,0,&mut keys)};
        if let Ok(mut rows)=sidebar_rows().lock() {rows.show(i,route,keys);}
        tracing::info!("BBCVIHook native pause slot {} added",i+1);
        position+=1;
    }
    added
}
