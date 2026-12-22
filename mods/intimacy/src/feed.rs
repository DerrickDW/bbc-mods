// Only token, number of buttons, and answer cross the UI/script boundary.
// The UI never calls script code or writes the companion dialog's choice.
use std::sync::atomic::{AtomicU64,Ordering};

pub struct Dialog(AtomicU64);
impl Dialog {
    pub const fn new()->Self { Self(AtomicU64::new(0)) }
    pub fn active(&self)->bool {self.0.load(Ordering::Acquire)!=0}
    pub fn reserve(&self, token:u32, buttons:u32)->bool {
        token!=0 && (1..=3).contains(&buttons) &&
            self.0.compare_exchange(0, ((token as u64)<<32) | ((buttons as u64)<<8),
                                    Ordering::AcqRel,Ordering::Acquire).is_ok()
    }
    pub fn release(&self, token:u32)->bool {
        self.0.fetch_update(Ordering::AcqRel,Ordering::Acquire,
            |s|(token!=0 && s>>32==token as u64).then_some(0)).is_ok()
    }
    pub fn answer(&self, token:u32)->u32 {
        let state=self.0.load(Ordering::Acquire);
        if state>>32==token as u64 {state as u32 & 255} else {0}
    }
    // The host's second physical button is Option. Back is the last
    // answer on a two-button dialog, the third on a three-button dialog.
    pub fn input(&self, button:u32)->bool {
        let state=self.0.load(Ordering::Acquire);
        if state==0 {return false;}
        let count=(state>>8)&255;
        let slot=match button {
            1=>1, 2 if count==3=>2, 3 if count>=2=>count, _=>return false,
        };
        if state&255!=0 {return true;}
        match self.0.compare_exchange(state,state|slot,Ordering::AcqRel,Ordering::Acquire) {
            Ok(_)=>true, Err(now)=>now>>32==state>>32
        }
    }
}
#[repr(C)]
pub struct Request {
    pub duration_ms:u32,
    pub buttons:u32,
    pub lines:[[u8;256];5],
}
impl Request {
    pub fn text(&self,i:usize)->Option<&str> {
        let l=self.lines.get(i)?;
        let end=l.iter().position(|x|*x==0)?;
        std::str::from_utf8(&l[..end]).ok()
    }
    pub fn valid(&self)->bool {
        self.buttons<=3 && (1..=300000).contains(&self.duration_ms)
            && (0..2+self.buttons as usize).all(|i|self.text(i).is_some_and(|s|i<2 || !s.is_empty()))
            && !(self.lines[0][0]==0 && self.lines[1][0]==0)
    }
}

#[test]
fn stock_buttons_and_other_owners_are_isolated() {
    let d=Dialog::new();
    assert!(!d.input(1) && !d.reserve(1,4) && !d.reserve(0,3));
    assert!(d.reserve(1,3) && d.active());
    assert!(!d.reserve(2,1));
    assert!(!d.input(0) && d.input(2) && d.input(3));
    assert_eq!(d.answer(1),2);
    assert_eq!(d.answer(2),0);
    assert!(!d.release(2) && d.release(1));
    assert!(!d.input(1) && !d.active());
}
#[test]
fn visible_buttons_map_to_one_based_slots() {
    let d=Dialog::new();
    for (token,count,button,answer) in [(1,1,1,1),(2,2,3,2),(3,3,3,3),(4,3,1,1)] {
        assert!(d.reserve(token,count));
        if count<3 {assert!(!d.input(2));}
        if count==1 {assert!(!d.input(3));}
        assert!(d.input(button));
        assert_eq!(d.answer(token),answer);
        assert!(d.release(token));
    }
}
#[test]
fn reject_empty_invalid_or_unterminated_labels() {
    assert_eq!(std::mem::size_of::<Request>(),1288);
    let mut r=Request{duration_ms:2000,buttons:1,lines:[[0;256];5]};
    assert!(!r.valid());
    r.lines[1][0]=b'A';
    r.lines[2][0]=b'B';
    assert!(r.valid());
    r.lines[1][0]=0xff;
    assert!(!r.valid());
    r.lines[1]=[b'a';256];
    assert!(!r.valid());
}
