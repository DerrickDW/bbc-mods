// Only fixed-width ids and counters cross between the UI and script threads.
use std::sync::Mutex;
use std::time::{Duration,Instant};

pub const COUNT:usize=9;
const BASE:u32=0xBBC7_0100;
pub const fn tile(slot:usize)->u32 { BASE+slot as u32 }
pub const fn label(slot:usize)->u32 { BASE+0x100+slot as u32 }
#[derive(Default)]
pub struct Routes {
    slots:u32,
    visible:u32,
    clicked:u32,
    focus:Option<usize>,
    generation:i32,
    last:u32,
    native:[Option<(u32,u64,i32)>;COUNT],
    selected:Option<(u32,u32)>,
    watch:[Option<(u32,Instant,i32)>;16],
}
pub static ROUTES:Mutex<Routes>=Mutex::new(Routes{slots:0,visible:0,clicked:0,focus:None,watch:[None;16],
    generation:0,last:0,native:[None;COUNT],selected:None});
impl Routes {
    pub fn custom(&mut self,op:u32,id:u32,icon:u64)->i32 {
        match op {
            4=>return self.generation,
            5=>return self.last as i32,
            6=>return self.selected.map_or(0,|e|e.0) as i32,
            7=>return self.selected.take().map_or(0,|e|e.1) as i32,
            8=>{
                for entry in &mut self.native { *entry=None; }
                self.selected=None;
                return 1;
            },
            9=>return self.native.iter().enumerate().fold(0,|mask,(i,n)|if n.is_some(){mask|(1<<i)}else{mask}),
            _=>()
        }
        if id==0 || id.wrapping_sub(BASE)<COUNT as u32 {return -1;}
        if let Some(slot)=self.native.iter_mut().find(|n|n.is_some_and(|t|t.0==id)) {
            match op {
                1=>{slot.as_mut().unwrap().1=icon;return 1;},
                2=>{*slot=None;return 1;},
                3=>return slot.unwrap().2,
                _=>return -1,
            }
        }
        if op==1 {
            for i in (0..COUNT).rev() {
                if self.slots&(1<<i)==0 && self.native[i].is_none() {
                    self.native[i]=Some((id,icon,0));return 1;
                }
            }
        }
        -1
    }
    pub fn layout(&self)->[Option<(u32,u64,i32)>;COUNT] {self.native}
    pub fn record(&mut self,i:usize,id:u32) {
        if let Some(t)=&mut self.native[i] {
            if t.0==id {t.2=t.2.saturating_add(1);}
        }
    }
    pub fn native_press(&mut self,value:u32,direct:bool)->bool {
        let id=if direct {value} else {self.last};
        if id==0 || !self.native.iter().flatten().any(|t|t.0==id && t.2>0) {return false;}
        self.selected=Some((id,value));true
    }
    pub fn request(&mut self,op:u32,arg:u32)->i32 {
        if op==0 {return 1;}
        if op==8 {return self.watch.len() as i32;}
        if arg==0 {return -1;}
        if (4..=6).contains(&op) {
            let existing = self.watch.iter().position(|v|v.is_some_and(|(key,_,_)|key==arg));
            if op==4 {
                let Some(i)=existing.or_else(||self.watch.iter().position(Option::is_none)) else {return -1;};
                let count=self.watch[i].map_or(0,|v|v.2);
                self.watch[i]=Some((arg,Instant::now(),count));
                return 1;
            }
            let Some(i)=existing else {return -1;};
            let count=self.watch[i].map_or(0,|v|v.2);
            self.watch[i]=if op==5 {Some((arg,Instant::now(),0))} else {None};
            return count;
        }
        if arg>COUNT as u32 {return -1;}
        let i=(arg-1) as usize;
        let bit=1u32<<i;
        match op {
            1 if self.native[i].is_none() => {self.slots|=bit;label(i) as i32},
            2 => {
                self.slots&=!bit; self.visible&=!bit; self.clicked&=!bit;
                if self.focus==Some(i) {self.focus=None;}
                0
            },
            3 => {let v=self.clicked&bit;self.clicked&=!bit;i32::from(v!=0)},
            7 => i32::from(self.visible&bit!=0),
            _ => -1,
        }
    }
    pub fn refresh(&mut self)->u32 {
        self.generation=self.generation.wrapping_add(1)&i32::MAX;
        self.visible=0;self.focus=None;self.last=0;self.slots
    }
    pub fn shown(&mut self,i:usize) {self.visible|=self.slots&(1<<i);}
    pub fn select(&mut self,event:u32,value:u32)->bool {
        // A concrete object/key takes precedence over the general event.
        // One physical press can increment at most one owner's counter.
        for code in [value,event] {
            for (key,time,n) in self.watch.iter_mut().flatten() {
                if *key==code && time.elapsed()<Duration::from_secs(1) {
                    *n=n.saturating_add(1);return true;
                }
            }
        }
        false
    }
    fn slot(&self,value:u32)->Option<usize> {
        let i=value.wrapping_sub(BASE) as usize;
        (i<COUNT && self.visible&(1<<i)!=0).then_some(i)
    }
    pub fn focus(&mut self,value:u32)->(bool,Option<u32>) {
        self.last=value;
        let previous=self.focus.is_some();
        self.focus=self.slot(value);
        (previous,self.focus.map(label))
    }
    pub fn click(&mut self,direct:Option<u32>)->bool {
        let item=match direct {Some(id)=>self.slot(id),None=>self.focus};
        if let Some(i)=item {self.clicked|=1<<i;self.focus=None;true} else {false}
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn plugins_share_the_grid() {
        let mut state=Routes::default();
        state.request(1,1);
        assert_eq!(state.custom(1,77,11),1);
        assert_eq!(state.custom(1,77,22),1);
        assert_eq!(state.request(1,9),-1);
        assert_eq!(state.refresh(),1);
        assert_eq!(state.layout()[8],Some((77,22,0)));
        assert!(!state.native_press(77,true));
        state.record(8,77);state.focus(77);
        assert_eq!(state.custom(4,0,0),1);assert_eq!(state.custom(5,0,0),77);
        assert!(state.native_press(123,false));
        assert_eq!(state.custom(6,0,0),77);assert_eq!(state.custom(7,0,0),123);
        assert_eq!(state.custom(6,0,0),0);
        assert_eq!(state.custom(3,77,0),1);
        assert_eq!(state.custom(2,77,0),1);
        assert_eq!(state.custom(3,77,0),-1);
        assert_eq!(state.request(1,9) as u32,label(8));
    }
    #[test] fn two_clients_and_one_press() {
        let mut s=Routes::default();
        assert_eq!(s.request(1,1) as u32,label(0));
        s.request(1,2);assert_eq!(s.refresh(),3);
        s.shown(0);s.shown(1);
        assert_eq!(s.focus(tile(1)),(false,Some(label(1))));
        assert!(s.click(None));assert!(!s.click(None));
        assert_eq!(s.request(3,1),0);assert_eq!(s.request(3,2),1);
        assert_eq!(s.request(3,2),0);assert!(s.click(Some(tile(0))));
        s.request(2,1);assert!(!s.click(Some(tile(0))));assert_eq!(s.request(3,1),0);
        s.request(4,55);assert!(!s.select(1,56));assert!(s.select(0,55));
        assert_eq!(s.request(5,55),1);assert_eq!(s.request(5,55),0);
        s.request(6,55);assert!(!s.select(55,0));
        s.request(4,55);s.watch[0].as_mut().unwrap().1-=Duration::from_secs(2);
        assert!(!s.select(55,0));
        assert_eq!(s.request(1,10),-1);
    }
    #[test]
    fn independent_controls_never_deliver_twice() {
        let mut s=Routes::default();
        for key in 1..=16 {assert_eq!(s.request(4,key),1);}
        assert_eq!(s.request(4,17),-1);
        assert!(s.select(1,2));
        assert_eq!(s.request(5,1),0);
        assert_eq!(s.request(5,2),1);
        assert_eq!(s.request(5,2),0);
        assert!(s.select(1,0));
        assert_eq!(s.request(4,1),1);
        assert_eq!(s.request(5,1),1);
        assert_eq!(s.request(6,2),0);
        assert_eq!(s.request(4,17),1);
        assert_eq!(s.request(5,2),-1);
        assert!(!s.select(2,0));
        assert!(s.select(17,17));
        assert_eq!(s.request(5,17),1);
    }
}
