use crate::contacts as routes;
type ModelRow=MandyContactData;
const SCRIPT_ROOT:u32=0xBBC7_1001;
const fn field(i:usize)->u32 {0xBBC7_1200+i as u32}
const BLANK_ROW:ModelRow=ModelRow{
    object_id:0, contact_name_label:0, contact_icon_tex_id:TEX_CONTACT_DEFAULT,
    new_contact_visible:0, _pad:[0;7],
};
unsafe fn row_type()->u64 {
    unsafe {core::ptr::read_unaligned(core::ptr::addr_of!((*ROOT_BLOB.get()).m_contact.structure_ptr))}
}
fn assign_row(row:&mut ModelRow,i:usize) {
    row.object_id=routes::id(i);
    row.contact_name_label=routes::label(i);
}
include!("row_model.rs");

unsafe fn script_contacts(b:usize,creator:usize,container:usize,slots:u32) {
    if slots==0 || !unsafe {bind_script_rows(b)} {return;}
    for i in 0..routes::COUNT {
        if slots&(1<<i)==0 {continue;}
        let Some(before)=(unsafe {rd::<u32>(container+0x16C)}) else {break;};
        if before>=256 {break;}
        unsafe {insert_at_root(b,creator,container,SCRIPT_ROOT,field(i),0,before,0)};
        if unsafe {rd::<u32>(container+0x16C)}==Some(before+1) {
            if let Ok(mut s)=routes::LIST.lock() {s.shown(i);}
            tracing::info!("BBCVIHook native contact slot {} added",i+1);
        }
    }
}
fn contact_input(event:u32,value:u32)->bool {
    let Ok(mut list)=routes::LIST.lock() else {return false;};
    if !IN_CONTACTS_SCREEN.load(Ordering::Acquire) || MANDY_CHAT_OPEN.load(Ordering::Acquire)
        || is_exit_event(event) || is_exit_event(value) {
        list.refresh();
        return false;
    }
    if event==EV_TYPE_ITEM_FOCUSED {
        if list.focus(value) { LAST_FOCUSED_OBJ_ID.store(0,Ordering::Release); }
        return false;
    }
    if event==EV_TYPE_ITEM_UNFOCUSED {return false;}
    let hotkey=is_accept_or_open_event(event) || is_accept_or_open_event(value);
    if event!=EV_TYPE_ITEM_SELECTED && !hotkey {return false;}
    let target=(event==EV_TYPE_ITEM_SELECTED && value!=0 && !is_accept_or_open_event(value)).then_some(value);
    if !list.select(target) {return false;}
    LAST_FOCUSED_OBJ_ID.store(0,Ordering::Release);
    tracing::info!("BBCVIHook native contact selected");
    true
}
