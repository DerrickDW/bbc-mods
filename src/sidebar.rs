// A row's route changes every time the owner re-registers, even with the same label.
pub const COUNT:usize=8;
pub const LABEL:u32=0xbbc7_1600;
#[derive(Default)]
struct Row {
    generation:u32, route:u32, selected:bool, pass:bool,
    keys: Vec<(u32,u32)>,
}
#[derive(Default)]
pub struct Sidebar { rows:[Row;COUNT], serial:u32 }
impl Sidebar {
    pub fn request(&mut self, op:u32, slot:u32, generation:u32)->i32 {
        if generation==0 || !(1..=COUNT as u32).contains(&slot) {return -1;}
        let row=&mut self.rows[slot as usize-1];
        if op==1 && row.generation==0 && self.serial<=u32::MAX-4 {
            row.generation=generation;
            row.route=4+self.serial;
            self.serial+=1;
            return (LABEL+slot-1) as i32;
        }
        if row.generation!=generation {return -1;}
        match op {
            2=>{*row=Row::default();1}
            3=>std::mem::take(&mut row.selected) as i32,
            4|5=>{row.pass=op==4;1}
            _=>-1
        }
    }
    pub fn refresh(&mut self)->[u32;COUNT] {
        std::array::from_fn(|i| {self.rows[i].keys.clear();self.rows[i].route})
    }
    pub fn show(&mut self, i:usize, route:u32, keys:Vec<(u32,u32)>) {
        if route!=0 && self.rows[i].route==route {self.rows[i].keys=keys;}
    }
    pub fn lookup(&self, key:(u32,u32))->Option<u32> {
        let mut matched=self.rows.iter().filter(|row|row.keys.contains(&key));
        let route=matched.next()?.route;
        matched.next().is_none().then_some(route)
    }
    pub fn click(&mut self, route:u32)->bool {
        if route<4 {return false;}
        let Some(row)=self.rows.iter_mut().find(|r|r.route==route && !r.keys.is_empty()) else {return false;};
        row.selected=true;
        !row.pass
    }
}
#[test]
fn late_click_cannot_reach_a_replacement() {
    let mut ui=Sidebar::default();
    assert_eq!(ui.request(1,1,42) as u32,LABEL);
    let route=ui.refresh()[0];
    assert!(!ui.click(route));
    ui.show(0,route,vec![(10,1)]);
    assert_eq!(ui.lookup((10,1)),Some(route));
    assert!(ui.click(route));
    assert_eq!(ui.request(3,1,99),-1);
    assert_eq!(ui.request(3,1,42),1);
    assert_eq!(ui.request(3,1,42),0);
    assert!(ui.click(route));
    assert_eq!(ui.request(4,1,42),1);
    assert!(!ui.click(route));
    assert_eq!(ui.request(3,1,42),1);
    assert_eq!(ui.request(5,1,42),1);
    assert!(ui.click(route));
    ui.request(2,1,42);
    ui.request(1,1,43);
    ui.show(0,route,vec![(10,1)]);
    assert_eq!(ui.lookup((10,1)),None);
    assert!(!ui.click(route));
    assert_eq!(ui.request(3,1,43),0);
}
#[test]
fn ambiguous_keys_and_stale_routes_do_not_dispatch() {
    let mut ui=Sidebar::default();
    for i in 1..=8 {assert_eq!(ui.request(1,i,1) as u32,LABEL+i-1);}
    assert_eq!(ui.request(1,9,1),-1);
    let routes=ui.refresh();
    for (i,r) in routes.into_iter().enumerate(){ui.show(i,r,vec![(0,1),(1,i as u32)]);}
    assert_eq!(ui.lookup((0,1)),None);
    assert_eq!(ui.lookup((1,3)),Some(routes[3]));
    ui.refresh();
    assert!(!ui.click(routes[3]));
    assert!(!ui.click(0));
}
