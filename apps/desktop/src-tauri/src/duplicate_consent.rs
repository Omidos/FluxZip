//! One-shot native folder-selection authority; never accepts renderer paths.
use std::{sync::{Arc,Mutex},time::{Duration,Instant}};
pub(crate) struct Selection<T> {
    token: Option<String>, expires: Instant, picking: Option<u64>,
    generation:u64, slots: [Option<T>;2],
}
impl<T> Default for Selection<T> {
    fn default()->Self {Self{token:None,expires:Instant::now(),picking:None,generation:0,slots:[None,None]}}
}
impl<T> Selection<T> {
    fn check(&mut self,window:&str,token:&str)->Result<(),String>{
        if self.token.is_some() && Instant::now()>=self.expires {self.token=None;self.slots=[None,None]}
        if window!="main" || self.token.as_deref()!=Some(token) {return Err("Selection expired or denied.".into())} Ok(())
    }
    pub fn begin(&mut self,window:&str)->Result<String,String>{
        if window!="main" || self.picking.is_some() {return Err("Selection unavailable; close the previous native picker and try again.".into())}
        let mut bytes=[0u8;24];getrandom::fill(&mut bytes).map_err(|_|"Secure random unavailable.")?;
        let token=bytes.iter().map(|b|format!("{b:02x}")).collect::<String>();
        self.token=Some(token.clone());self.expires=Instant::now()+Duration::from_secs(300);self.slots=[None,None];Ok(token)
    }
    pub fn start(&mut self,window:&str,token:&str,slot:usize)->Result<u64,String>{
        self.check(window,token)?;
        if self.picking.is_some()||slot>1{return Err("Picker unavailable.".into())}
        let next=self.generation.checked_add(1).ok_or("Picker generation exhausted.")?;
        self.generation=next;self.picking=Some(next);self.slots[slot]=None;Ok(next)
    }
    fn abandon(&mut self,id:u64){
        if self.picking==Some(id){self.picking=None}
    }
    pub fn finish(&mut self,window:&str,token:&str,slot:usize,id:u64,value:Option<T>)->Result<(),String>{
        if self.picking!=Some(id){return Err("Stale native picker.".into())}
        self.abandon(id);self.check(window,token)?;
        if slot>1{return Err("Invalid selection.".into())}self.slots[slot]=value;Ok(())
    }
    pub fn clear(&mut self,window:&str,token:&str,slot:usize)->Result<(),String>{
        self.check(window,token)?;if self.picking.is_some()||slot>1{return Err("Picker unavailable.".into())}self.slots[slot]=None;Ok(())
    }
    pub fn consume(&mut self,window:&str,token:&str)->Result<Vec<T>,String>{
        self.check(window,token)?;if self.picking.is_some()||self.slots[0].is_none(){return Err("Choose a folder first.".into())}
        self.token=None;Ok(self.slots.iter_mut().filter_map(Option::take).collect())
    }
    pub fn revoke(&mut self,window:&str,token:&str)->bool{
        if window!="main" || self.token.as_deref()!=Some(token){return false}
        // Keep the native picker lease until its worker returns or unwinds;
        // never allow two overlapping physical pickers after renderer revoke.
        self.token=None;self.slots=[None,None];true
    }
}
/// Move this lease into the blocking worker before awaiting its response.
/// Drop covers worker panic/early return and abandoned IPC futures; a stale
/// worker cannot finish or clear a newer generation.
pub(crate) struct Picker<T>{
    selection:Arc<Mutex<Selection<T>>>, window:String,token:String,slot:usize,id:u64,
}
impl<T> Picker<T>{
    pub fn start(selection:Arc<Mutex<Selection<T>>>,window:&str,token:&str,slot:usize)->Result<Self,String>{
        let id=selection.lock().map_err(|_|"Selection unavailable.")?.start(window,token,slot)?;
        Ok(Self{selection,window:window.to_owned(),token:token.to_owned(),slot,id})
    }
    pub fn finish(self,value:Option<T>)->Result<(),String>{
        self.selection.lock().map_err(|_|"Selection unavailable.")?.finish(&self.window,&self.token,self.slot,self.id,value)
    }
}
impl<T> Drop for Picker<T>{
    fn drop(&mut self){if let Ok(mut selection)=self.selection.lock(){selection.abandon(self.id)}}
}
#[cfg(test)]
mod tests {
 use super::*;
 #[test] fn one_shot_and_window(){let mut s=Selection::default();let t=s.begin("main").unwrap();assert!(s.start("other",&t,0).is_err());assert!(s.start("main","forged",0).is_err());let id=s.start("main",&t,0).unwrap();s.finish("main",&t,0,id,Some(42)).unwrap();assert_eq!(s.consume("main",&t).unwrap(),vec![42]);assert!(s.consume("main",&t).is_err());}
 #[test] fn revoked_during_picker(){let mut s=Selection::<u8>::default();let t=s.begin("main").unwrap();let id=s.start("main",&t,0).unwrap();assert!(s.revoke("main",&t));assert!(s.begin("main").is_err());assert!(s.finish("main",&t,0,id,Some(1)).is_err());assert!(s.consume("main",&t).is_err());assert!(s.begin("main").is_ok());}
 #[test] fn cancelled_and_expiry(){let mut s=Selection::<u8>::default();let t=s.begin("main").unwrap();let id=s.start("main",&t,0).unwrap();s.finish("main",&t,0,id,None).unwrap();assert!(s.consume("main",&t).is_err());s.expires=Instant::now();assert!(s.start("main",&t,0).is_err());assert!(s.begin("main").is_ok());}
 #[test] fn dropped_worker_recovers(){let s=Arc::new(Mutex::new(Selection::<u8>::default()));let t=s.lock().unwrap().begin("main").unwrap();let picker=Picker::start(s.clone(),"main",&t,0).unwrap();drop(picker);let next=s.lock().unwrap().begin("main").unwrap();assert_ne!(t,next);assert!(Picker::start(s.clone(),"main",&next,0).is_ok());}
 #[test] fn stale_generation_cannot_clear_new_picker(){let mut s=Selection::<u8>::default();let t=s.begin("main").unwrap();let old=s.start("main",&t,0).unwrap();s.abandon(old);let next=s.start("main",&t,0).unwrap();assert_ne!(old,next);s.abandon(old);assert!(s.finish("main",&t,0,old,Some(7)).is_err());assert!(s.consume("main",&t).is_err());s.finish("main",&t,0,next,Some(9)).unwrap();assert_eq!(s.consume("main",&t).unwrap(),vec![9]);}
 #[test] fn worker_panic_recovers(){let s=Arc::new(Mutex::new(Selection::<u8>::default()));let t=s.lock().unwrap().begin("main").unwrap();let picker=Picker::start(s.clone(),"main",&t,0).unwrap();let handle=std::thread::spawn(move||{let _picker=picker;panic!("synthetic worker panic")});assert!(handle.join().is_err());assert!(s.lock().unwrap().begin("main").is_ok());}
 #[test] fn detached_worker_finishes_and_revoke_stays_final(){
    let s=Arc::new(Mutex::new(Selection::<u8>::default()));let t=s.lock().unwrap().begin("main").unwrap();
    let picker=Picker::start(s.clone(),"main",&t,0).unwrap();
    let (release,wait)=std::sync::mpsc::channel();let (done,completed)=std::sync::mpsc::channel();
    let handle=std::thread::spawn(move||{wait.recv().unwrap();done.send(picker.finish(Some(4)).is_err()).unwrap()});
    // Dropping the outer handle mirrors an abandoned response/future.
    drop(handle);assert!(s.lock().unwrap().revoke("main",&t));assert!(s.lock().unwrap().begin("main").is_err());
    release.send(()).unwrap();assert!(completed.recv_timeout(Duration::from_secs(2)).unwrap());
    let mut state=s.lock().unwrap();assert!(state.consume("main",&t).is_err());assert!(state.begin("main").is_ok());
 }
 #[test] fn expired_picker_drops_old_selection(){let s=Arc::new(Mutex::new(Selection::<u8>::default()));let t=s.lock().unwrap().begin("main").unwrap();let picker=Picker::start(s.clone(),"main",&t,0).unwrap();s.lock().unwrap().expires=Instant::now();assert!(picker.finish(Some(4)).is_err());let mut state=s.lock().unwrap();let fresh=state.begin("main").unwrap();assert_ne!(fresh,t);assert!(state.consume("main",&fresh).is_err());}
}
