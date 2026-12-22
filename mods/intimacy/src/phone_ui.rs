// Compiled in the BBC host's existing home-screen module. The bridge owns its
// own data model and never borrows another app's tile or state.
use crate::phone_state as routes;
type ModelRow=HomeTileData;
const SCRIPT_ROOT:u32=0xBBC7_0001;
const fn field(i:usize)->u32 {0xBBC7_0200+i as u32}
const BLANK_ROW:ModelRow=ModelRow{
    cellphone_app_id:0,is_app_enabled:1,app_tiled_tex_id:TEX_APP_ICON_STRANGERS,
    notification_visible:0,trigger_pulse_anim:0,_pad:[0;6],
};
unsafe fn row_type()->u64 {
    unsafe {core::ptr::read_unaligned(core::ptr::addr_of!((*ROOT_BLOB.get()).m_home_tile.structure_ptr))}
}
fn assign_row(row:&mut ModelRow,i:usize) {row.cellphone_app_id=routes::tile(i);}
include!("row_model.rs");
pub unsafe fn script_tiles(b:usize,creator:usize,container:usize) {
    let Ok(mut state)=routes::ROUTES.lock() else {return;};
    let slots=state.refresh();
    let native=state.layout();
    drop(state);
    if (slots==0 && native.iter().all(Option::is_none)) || !unsafe {bind_script_rows(b)} {return;}
    for i in 0..routes::COUNT {
        if slots&(1<<i)==0 && native[i].is_none() {continue;}
        let Some(before)=(unsafe {rd::<u32>(container+0x16C)}) else {break;};
        if before>=24 {break;}
        // Update only our own stable row on the UI thread during home fill.
        let mut row=BLANK_ROW;
        if let Some((id,icon,_))=native[i] {
            row.cellphone_app_id=id;
            if icon!=0 {row.app_tiled_tex_id=icon;}
        } else {assign_row(&mut row,i);}
        unsafe {(*SCRIPT_DATA.get())[i]=row;}
        unsafe {inject_at_root(b,creator,container,SCRIPT_ROOT,field(i))};
        if unsafe {rd::<u32>(container+0x16C)}==Some(before+1) {
            if let Ok(mut s)=routes::ROUTES.lock(){
                if let Some((id,_,_))=native[i] {s.record(i,id);} else {s.shown(i);}
            }
            tracing::info!("BBCVIHook native phone slot {} added",i+1);
        }
    }
}
pub fn script_input(event:u32,value:u32)->bool {
    let Ok(mut state)=routes::ROUTES.lock() else {return false;};
    if state.select(event,value) {return true;}
    if event==EV_TYPE_ITEM_FOCUSED {
        let (previous,banner)=state.focus(value);
        drop(state);
        if banner.is_some() {
            clear_tile_focus();
            crate::fappages::clear_tile_focus();
            crate::fappages::set_custom_home_banner(banner);
            return true;
        }
        if previous {crate::fappages::set_custom_home_banner(None);}
        return false;
    }
    let launch=matches!(event,EV_LAUNCH_FOCUSED_CI|EV_LAUNCH_FOCUSED_CS)
        || matches!(value,EV_LAUNCH_FOCUSED_CI|EV_LAUNCH_FOCUSED_CS);
    if (launch || event==EV_TYPE_ITEM_SELECTED) && state.native_press(value,!launch) {return true;}
    if (launch || event==EV_TYPE_ITEM_SELECTED) && state.click((!launch).then_some(value)) {
        drop(state);
        crate::fappages::set_custom_home_banner(None);
        return true;
    }
    false
}
