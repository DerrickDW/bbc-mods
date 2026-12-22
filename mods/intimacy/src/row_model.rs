// Included once per UI module. The descriptor, static row storage and root
// ownership stay local to that module for the lifetime of the host.
#[repr(C,packed)]
struct ScriptBlob {
    flags:u8, n:u16, offsets:[u16;routes::COUNT],
    members:[ParMemberStructData;routes::COUNT],
}
static SCRIPT_NODE:SyncCell<SharedPtr16>=SyncCell::new(SharedPtr16{ptr:0,ctrl:0});
static SCRIPT_BLOB:SyncCell<ScriptBlob>=SyncCell::new(ScriptBlob {
    flags:0,n:routes::COUNT as u16,offsets:[0;routes::COUNT],
    members:[const {ParMemberStructData::new_embedded(0)};routes::COUNT],
});
static SCRIPT_DATA:SyncCell<[ModelRow;routes::COUNT]>=SyncCell::new([BLANK_ROW;routes::COUNT]);
static SCRIPT_STATIC:SyncCell<ParStructureStaticData<{routes::COUNT}>>=SyncCell::new(ParStructureStaticData{
    par_struct:0,blob_ptr:0,struct_name_hash:SCRIPT_ROOT,
    struct_size:core::mem::size_of::<[ModelRow;routes::COUNT]>() as u32,
    flags:0x0180,member_offsets:[0;routes::COUNT],
});
static SCRIPT_REGISTERED:AtomicBool=AtomicBool::new(false);
unsafe fn bind_script_rows(b:usize)->bool {
    if SCRIPT_REGISTERED.load(Ordering::Acquire) {return true;}
    if !ensure_registered_ui_thread() {return false;}
    let Some(mgr)=get_ui_datamodel_mgr(b) else {return false;};
    unsafe {
        let ps=row_type();
        if ps==0 {return false;}
        let blob=SCRIPT_BLOB.get();
        for i in 0..routes::COUNT {
            assign_row(&mut (*SCRIPT_DATA.get())[i],i);
            (*SCRIPT_STATIC.get()).member_offsets[i]=(i*core::mem::size_of::<ModelRow>()) as u32;
            let rel=core::mem::offset_of!(ScriptBlob,members)+i*core::mem::size_of::<ParMemberStructData>();
            core::ptr::write_unaligned(core::ptr::addr_of_mut!((*blob).offsets).cast::<u16>().add(i),rel as u16);
            let mut m=ParMemberStructData::new_embedded(field(i));
            m.structure_ptr=ps;
            core::ptr::write_unaligned(core::ptr::addr_of_mut!((*blob).members).cast::<ParMemberStructData>().add(i),m);
        }
        let Some(root)=register_par_structure(b,SCRIPT_STATIC.get(),blob.cast(),b+RVA_PAR_ATTR_BINDING_RW) else {return false;};
        if !bind_and_register_node(b,mgr,SCRIPT_ROOT,root,SCRIPT_DATA.get() as usize,SCRIPT_NODE.get()) {return false;}
    }
    SCRIPT_REGISTERED.store(true,Ordering::Release);
    true
}
