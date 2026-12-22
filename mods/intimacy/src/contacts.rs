//! Contact selection is captured on the UI thread and consumed on the script thread.
use std::sync::Mutex;

pub const COUNT: usize = 16;
pub const fn id(i: usize) -> u32 { 0xbbc7_1400 + i as u32 }
pub const fn label(i: usize) -> u32 { 0xbbc7_1500 + i as u32 }
#[derive(Default)]
pub struct List {
    slots: u32,
    visible: u32,
    picked: u32,
    focus: Option<usize>,
}
pub static LIST: Mutex<List> = Mutex::new(List{ slots:0, visible:0, picked:0, focus:None });

impl List {
    pub fn request(&mut self, op:u32, slot:u32) -> i32 {
        if !(1..=COUNT as u32).contains(&slot) { return -1; }
        let i = slot as usize - 1;
        let bit = 1<<i;
        match op {
            10 if self.slots & bit == 0 => {
                self.slots |= bit;
                label(i) as i32
            }
            11 if self.slots & bit != 0 => {
                self.slots &= !bit;
                self.visible &= !bit;
                self.picked &= !bit;
                if self.focus == Some(i) { self.focus = None; }
                1
            }
            12 if self.slots & bit != 0 => {
                let selected = self.picked & bit != 0;
                self.picked &= !bit;
                selected as i32
            }
            _ => -1,
        }
    }
    pub fn refresh(&mut self) -> u32 {
        self.focus = None;
        self.visible = 0;
        self.slots
    }
    pub fn shown(&mut self, i:usize) { self.visible |= self.slots & (1<<i); }
    fn find(&self, object:u32) -> Option<usize> {
        let i = object.wrapping_sub(id(0)) as usize;
        (i < COUNT && self.visible & (1<<i) != 0).then_some(i)
    }
    pub fn focus(&mut self, object:u32) -> bool {
        self.focus = self.find(object);
        self.focus.is_some()
    }
    pub fn select(&mut self, object:Option<u32>) -> bool {
        let slot = match object { Some(id) => self.find(id), None => self.focus };
        self.focus = None;
        if let Some(i) = slot { self.picked |= 1<<i; true } else { false }
    }
}
#[test]
fn contacts_are_isolated_and_only_visible_rows_consume() {
    let mut list=List::default();
    for slot in 1..=16 { assert_eq!(list.request(10,slot) as u32,label(slot as usize-1)); }
    for slot in [0,1,17,u32::MAX] { assert_eq!(list.request(10,slot),-1); }
    assert_eq!(list.refresh(),65535);
    assert!(!list.select(Some(id(4))));
    list.shown(15);
    list.shown(4);
    assert!(list.focus(id(15)));
    assert!(list.select(None));
    assert!(!list.select(None));
    assert_eq!(list.request(12,5),0);
    assert_eq!(list.request(12,16),1);
    assert_eq!(list.request(12,16),0);
    assert!(list.focus(id(4)));
    assert!(!list.focus(0x3426));
    assert!(!list.select(None));
}
#[test]
fn release_and_refresh_clear_stale_focus() {
    let mut list=List::default();
    list.request(10,1);
    list.shown(0);
    assert!(list.select(Some(id(0))));
    list.focus(id(0));
    list.request(11,1);
    assert_eq!(list.request(12,1),-1);
    list.request(10,1);
    assert_eq!(list.request(12,1),0);
    assert!(!list.select(None));
    assert!(!list.select(Some(id(0))));
    list.shown(0);
    list.focus(id(0));
    list.refresh();
    assert!(!list.select(None));
}
