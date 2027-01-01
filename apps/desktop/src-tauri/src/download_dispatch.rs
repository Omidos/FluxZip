//! Linux download review adapter; child of jobs_dispatch, shares the actual
//! JobRegistry and native selection guard with copy/legacy writes.
use super::{JobDispatch,SelectionGuard,MAX_VISIBLE_COPY_JOBS,public_snapshot};
use crate::download_engine::{self,AuthorizedTarget,Control,DownloadError,Progress,Source,Stage,linux_target::LinuxTarget};
use crate::jobs::{Access,JobError,JobLease,JobRegistry,JobSnapshot,Phase,Resource};
use serde::Serialize;
use std::sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}};

#[derive(Debug)]
pub(crate) enum DownloadDispatchError {
    Registry(JobError), Engine(DownloadError), Unavailable,
}
impl From<JobError> for DownloadDispatchError {
    fn from(error:JobError)->Self{Self::Registry(error)}
}
impl From<DownloadError> for DownloadDispatchError {
    fn from(error:DownloadError)->Self{Self::Engine(error)}
}
type Result<T>=std::result::Result<T,DownloadDispatchError>;

enum RequestSource {
    Public(Source),
    #[cfg(feature="webdav-review")]
    WebDav(crate::webdav_engine::SelectedFile),
}
struct Request{source:RequestSource,target:LinuxTarget}
pub(super) struct OwnedDownload{
    owner:String,
    internal_id:String,
    request:Mutex<Option<Request>>,
}
pub(crate) struct PreparedDownload{
    registry:Arc<JobRegistry>,
    busy:Arc<AtomicBool>,
    owner:String,
    nonce:[u8;16],
    internal_id:String,
    request:Option<Request>,
}
impl Drop for PreparedDownload{
    fn drop(&mut self){
        if self.request.is_some(){
            let _=self.registry.cancel(&self.internal_id);
            let _=self.registry.forget_terminal(&self.internal_id);
        }
    }
}
#[derive(Clone,Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct DownloadReceipt{
    pub bytes:u64,
    pub sha256:String,
    pub directory_synced:bool,
}
impl From<download_engine::Receipt> for DownloadReceipt{
    fn from(r:download_engine::Receipt)->Self{
        Self{bytes:r.bytes,sha256:r.sha256.iter().map(|b|format!("{b:02x}")).collect(),directory_synced:r.directory_synced}
    }
}
struct TerminalRequest{registry:Arc<JobRegistry>,entry:Arc<OwnedDownload>}
impl TerminalRequest{
    fn release(&self){
        if self.registry.snapshot(&self.entry.internal_id).is_ok_and(|s|matches!(s.phase,Phase::Done|Phase::Failed|Phase::Cancelled)){
            if let Ok(mut request)=self.entry.request.lock(){request.take();}
        }
    }
}
impl Drop for TerminalRequest{fn drop(&mut self){self.release();}}

struct LeaseControl<'a>{lease:&'a JobLease}
fn map_gate(error:JobError)->DownloadError{
    if error==JobError::Cancelled{DownloadError::Cancelled}else{DownloadError::CommitDenied}
}
impl Control for LeaseControl<'_>{
    fn cancelled(&self)->bool{self.lease.token().is_cancelled()}
    fn progress(&self,p:Progress)->std::result::Result<(),DownloadError>{
        match p.stage{
            Stage::Receiving=>{self.lease.checkpoint(p.bytes).map_err(map_gate)?;}
            Stage::Verifying=>{
                self.lease.checkpoint(p.bytes).map_err(map_gate)?;
                self.lease.begin_verification().map_err(map_gate)?;
            }
            Stage::Committing=>return Err(DownloadError::CommitDenied),
        }
        Ok(())
    }
    fn begin_commit(&self)->std::result::Result<(),DownloadError>{
        self.lease.begin_commit().map_err(map_gate)?;Ok(())
    }
}
impl JobDispatch{
    /// Called only from the native picker worker. A URL may be explicitly
    /// entered by the user; native-selected target must never come from JSON.
    /// No DNS or connection is opened at preparation or confirmation.
    pub(crate) fn prepare_selected_download(&self,selection:&SelectionGuard,source:Source,target:LinuxTarget)
        ->Result<PreparedDownload>{
        self.prepare_transfer(selection,RequestSource::Public(source),target,None)
    }
    #[cfg(feature="webdav-review")]
    pub(crate) fn prepare_selected_webdav(&self,selection:&SelectionGuard,source:crate::webdav_engine::SelectedFile,target:LinuxTarget)->Result<PreparedDownload>{
        let length=source.size();
        self.prepare_transfer(selection,RequestSource::WebDav(source),target,length)
    }
    fn prepare_transfer(&self,selection:&SelectionGuard,source:RequestSource,target:LinuxTarget,total:Option<u64>)->Result<PreparedDownload>{
        self.validate_selection(selection).map_err(|_|DownloadDispatchError::Unavailable)?;
        selection.prepared.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire)
            .map_err(|_|DownloadDispatchError::Unavailable)?;
        target.ensure_current()?;
        let resource=Resource::local(target.parent_path(),Access::Write).map_err(|_|DownloadError::InvalidDestination)?;
        let internal_id=self.registry.register(vec![resource],total)?.id;
        Ok(PreparedDownload{registry:self.registry.clone(),busy:self.selection_busy.clone(),owner:selection.owner.clone(),nonce:selection.nonce,internal_id,request:Some(Request{source,target})})
    }
    /// Consumes the owner/nonce-bound provisional request only following an
    /// affirmative native confirmation. Public random cap is separate from
    /// registry identity and contains no URL or authorized destination path.
    pub(crate) fn confirm_selected_download(&self,selection:&SelectionGuard,mut prepared:PreparedDownload)
        ->Result<JobSnapshot>{
        self.validate_selection(selection).map_err(|_|DownloadDispatchError::Unavailable)?;
        if prepared.owner!=selection.owner||prepared.nonce!=selection.nonce||!Arc::ptr_eq(&prepared.busy,&selection.busy){
            return Err(DownloadDispatchError::Unavailable)
        }
        let mut bytes=[0u8;16];
        getrandom::fill(&mut bytes).map_err(|_|DownloadDispatchError::Unavailable)?;
        let cap:String=bytes.iter().map(|b|format!("{b:02x}")).collect();
        let snapshot=public_snapshot(self.registry.snapshot(&prepared.internal_id)?,&cap);
        if self.owned.lock().map_err(|_|DownloadDispatchError::Unavailable)?.contains_key(&cap){return Err(DownloadDispatchError::Unavailable)}
        let mut map=self.download_owned.lock().map_err(|_|DownloadDispatchError::Unavailable)?;
        if map.len()>=MAX_VISIBLE_COPY_JOBS||map.contains_key(&cap){return Err(DownloadDispatchError::Unavailable)}
        let request=prepared.request.take().ok_or(DownloadDispatchError::Unavailable)?;
        map.insert(cap,Arc::new(OwnedDownload{owner:prepared.owner.clone(),internal_id:prepared.internal_id.clone(),request:Mutex::new(Some(request))}));
        Ok(snapshot)
    }
    fn owned_download(&self,owner:&str,id:&str)->Result<Arc<OwnedDownload>>{
        let map=self.download_owned.lock().map_err(|_|DownloadDispatchError::Unavailable)?;
        Ok(map.get(id).filter(|e|e.owner==owner).ok_or(DownloadDispatchError::Unavailable)?.clone())
    }
    /// Busy leaves request queued. Successful start obtains the same precise
    /// registry namespace claim as copy jobs before consuming its only request.
    /// No replay and no raw path or URL in this call.
    pub(crate) fn run_download(&self,owner:&str,id:&str)->Result<DownloadReceipt>{
        let entry=self.owned_download(owner,id)?;
        let _release=TerminalRequest{registry:self.registry.clone(),entry:entry.clone()};
        let lease=self.registry.try_start(&entry.internal_id)?;
        let request=entry.request.lock().map_err(|_|DownloadDispatchError::Unavailable)?.take().ok_or(DownloadDispatchError::Unavailable)?;
        let control=LeaseControl{lease:&lease};
        let result=match request.source{
            RequestSource::Public(source)=>download_engine::download(source,&request.target,&control),
            #[cfg(feature="webdav-review")]
            RequestSource::WebDav(source)=>source.transfer(&request.target,&control),
        };
        match result{
            Ok(receipt)=>{lease.finish_success()?;Ok(receipt.into())}
            Err(DownloadError::Cancelled)=>{lease.finish_cancelled()?;Err(DownloadError::Cancelled.into())}
            Err(error)=>{lease.finish_failed()?;Err(error.into())}
        }
    }
    /// Same-owner reload recovery, read-only and opaque. No request URLs,
    /// targets or private registry identifiers cross the IPC boundary.
    pub(crate) fn list_downloads(&self,owner:&str)->Result<Vec<JobSnapshot>>{
        if owner!="main"{return Err(DownloadDispatchError::Unavailable)}
        let map=self.download_owned.lock().map_err(|_|DownloadDispatchError::Unavailable)?;
        map.iter().filter(|(_,entry)|entry.owner==owner)
            .map(|(cap,entry)|Ok(public_snapshot(self.registry.snapshot(&entry.internal_id)?,cap)))
            .collect()
    }
    pub(crate) fn snapshot_download(&self,owner:&str,id:&str)->Result<JobSnapshot>{
        let entry=self.owned_download(owner,id)?;
        Ok(public_snapshot(self.registry.snapshot(&entry.internal_id)?,id))
    }
    pub(crate) fn cancel_download(&self,owner:&str,id:&str)->Result<JobSnapshot>{
        let entry=self.owned_download(owner,id)?;
        let snapshot=self.registry.cancel(&entry.internal_id)?;
        TerminalRequest{registry:self.registry.clone(),entry}.release();
        Ok(public_snapshot(snapshot,id))
    }
    pub(crate) fn forget_download(&self,owner:&str,id:&str)->Result<()>{
        let mut map=self.download_owned.lock().map_err(|_|DownloadDispatchError::Unavailable)?;
        let entry=map.get(id).filter(|e|e.owner==owner).ok_or(DownloadDispatchError::Unavailable)?;
        self.registry.forget_terminal(&entry.internal_id)?;
        map.remove(id);Ok(())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::{fs,io::{Read,Write},net::{TcpListener,TcpStream},path::Path,thread,time::{Duration,Instant}};
    fn listener()->(TcpListener,Source){
        let s=TcpListener::bind("127.0.0.1:0").unwrap();
        let source=Source::loopback(&format!("http://{}/fixture",s.local_addr().unwrap())).unwrap();(s,source)
    }
    fn receive_request(stream:&mut TcpStream){
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut request=Vec::new();let mut b=[0];
        while request.len()<8192&&!request.ends_with(b"\r\n\r\n"){
            if stream.read(&mut b).unwrap_or(0)==0{break}request.push(b[0]);
        }
        let text=String::from_utf8_lossy(&request).to_lowercase();
        assert!(text.starts_with("get /fixture http/"));assert!(!text.contains("\nauthorization:")&&!text.contains("\ncookie:"));
    }
    fn prepare(dispatch:&JobDispatch,source:Source,path:&Path)->JobSnapshot{
        let guard=dispatch.begin_selection("main").unwrap();
        let prepared=dispatch.prepare_selected_download(&guard,source,LinuxTarget::from_native_selection(path).unwrap()).unwrap();
        dispatch.confirm_selected_download(&guard,prepared).unwrap()
    }
    fn no_network(s:&TcpListener){
        s.set_nonblocking(true).unwrap();assert_eq!(s.accept().unwrap_err().kind(),std::io::ErrorKind::WouldBlock);
        s.set_nonblocking(false).unwrap();
    }
    #[test]fn native_capability_no_fetch_before_run_and_shared_conflict(){
        let dir=tempfile::tempdir().unwrap();let target=dir.path().join("download");
        let (s,source)=listener();
        let dispatch=JobDispatch::default();
        let job=prepare(&dispatch,source,&target);
        no_network(&s);
        let restored=dispatch.clone().list_downloads("main").unwrap();
        assert_eq!(restored.len(),1);assert_eq!(restored[0].id,job.id);assert_eq!(restored[0].phase,Phase::Queued);
        assert!(dispatch.list_downloads("other").is_err());assert!(dispatch.list_copies("main").unwrap().is_empty());
        assert!(!serde_json::to_string(&restored).unwrap().contains("fixture"));no_network(&s);
        assert!(job.id.len()==32&&job.id.chars().all(|c|c.is_ascii_hexdigit()));
        assert!(matches!(dispatch.snapshot_download("other",&job.id),Err(DownloadDispatchError::Unavailable)));
        assert!(dispatch.snapshot("main",&job.id).is_err());
        let legacy=dispatch.reserve_legacy().unwrap();
        assert!(matches!(dispatch.run_download("main",&job.id),Err(DownloadDispatchError::Registry(JobError::Busy))));
        no_network(&s);drop(legacy);
        let write=dispatch.registry.register(vec![Resource::local(dir.path(),Access::Write).unwrap()],None).unwrap();
        let write_lease=dispatch.registry.try_start(&write.id).unwrap();
        assert!(matches!(dispatch.run_download("main",&job.id),Err(DownloadDispatchError::Registry(JobError::Busy))));
        no_network(&s);drop(write_lease);dispatch.registry.forget_terminal(&write.id).unwrap();
        let server=thread::spawn(move||{
            let(mut stream,_)=s.accept().unwrap();receive_request(&mut stream);
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello").unwrap();
        });
        let receipt=dispatch.run_download("main",&job.id).unwrap();server.join().unwrap();
        assert_eq!(receipt.bytes,5);assert_eq!(fs::read(target).unwrap(),b"hello");
        let snapshot=dispatch.snapshot_download("main",&job.id).unwrap();assert_eq!(snapshot.phase,Phase::Done);assert_eq!(snapshot.bytes,5);
        assert!(matches!(dispatch.run_download("main",&job.id),Err(DownloadDispatchError::Registry(JobError::InvalidPhase))));
        assert!(matches!(dispatch.cancel_download("main",&job.id),Err(DownloadDispatchError::Registry(JobError::TooLate))));
        assert!(dispatch.owned_download("main",&job.id).unwrap().request.lock().unwrap().is_none());
        dispatch.forget_download("main",&job.id).unwrap();
        assert!(dispatch.snapshot_download("main",&job.id).is_err());
        assert!(dispatch.list_downloads("main").unwrap().is_empty());
    }
    #[test]fn picker_nonce_cancel_stale_and_forgotten_keep_network_idle(){
        let parent=tempfile::tempdir().unwrap();let dir=parent.path().join("chosen");fs::create_dir(&dir).unwrap();
        let (s,source)=listener();let dispatch=JobDispatch::default();
        let one=dispatch.begin_selection("main").unwrap();
        let prepared=dispatch.prepare_selected_download(&one,source.clone(),LinuxTarget::from_native_selection(&dir.join("old")).unwrap()).unwrap();
        let internal=prepared.internal_id.clone();
        assert!(dispatch.begin_selection("main").is_err());
        drop(one);let two=dispatch.begin_selection("main").unwrap();
        assert!(matches!(dispatch.confirm_selected_download(&two,prepared),Err(DownloadDispatchError::Unavailable)));
        assert!(dispatch.registry.snapshot(&internal).is_err());drop(two);
        let queued=prepare(&dispatch,source.clone(),&dir.join("cancelled"));
        assert!(dispatch.forget_download("main",&queued.id).is_err());
        assert_eq!(dispatch.cancel_download("main",&queued.id).unwrap().phase,Phase::Cancelled);
        assert!(dispatch.owned_download("main",&queued.id).unwrap().request.lock().unwrap().is_none());
        dispatch.forget_download("main",&queued.id).unwrap();
        let stale=prepare(&dispatch,source,&dir.join("stale"));
        fs::rename(&dir,parent.path().join("original")).unwrap();fs::create_dir(&dir).unwrap();
        assert!(matches!(dispatch.run_download("main",&stale.id),Err(DownloadDispatchError::Registry(JobError::StaleResources))));
        assert_eq!(dispatch.snapshot_download("main",&stale.id).unwrap().phase,Phase::Failed);
        assert!(dispatch.owned_download("main",&stale.id).unwrap().request.lock().unwrap().is_none());
        no_network(&s);assert_eq!(fs::read_dir(&dir).unwrap().count(),0);
    }
    #[test]fn cancellation_releases_actual_anonymous_stage_and_keeps_lock_until_cleanup(){
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("cancelled");
        let(s,source)=listener();let dispatch=JobDispatch::default();let job=prepare(&dispatch,source,&path);
        let (signal,wait)=std::sync::mpsc::channel();
        let server=thread::spawn(move||{
            let(mut stream,_)=s.accept().unwrap();receive_request(&mut stream);
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 131072\r\nConnection: close\r\n\r\n").unwrap();
            stream.write_all(&vec![4u8;65536]).unwrap();
            // The test releases the second chunk only after requesting cancel.
            wait.recv_timeout(Duration::from_secs(4)).unwrap();
            let _=stream.write_all(&vec![5u8;65536]);
        });
        let d=dispatch.clone();let id=job.id.clone();
        let worker=thread::spawn(move||d.run_download("main",&id));
        let deadline=Instant::now()+Duration::from_secs(3);
        while dispatch.snapshot_download("main",&job.id).unwrap().bytes==0{
            assert!(Instant::now()<deadline);thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(dispatch.list_downloads("main").unwrap()[0].phase,Phase::Running);
        assert_eq!(dispatch.cancel_download("main",&job.id).unwrap().phase,Phase::Running);
        // No conflicting legacy operation can start while blocked worker holds
        // the registry lease. There is no named stage to remove or overwrite.
        assert!(matches!(dispatch.reserve_legacy(),Err(super::super::DispatchError::Registry(JobError::Busy))));
        signal.send(()).unwrap();
        server.join().unwrap();
        assert!(matches!(worker.join().unwrap(),Err(DownloadDispatchError::Engine(DownloadError::Cancelled))));
        assert_eq!(dispatch.snapshot_download("main",&job.id).unwrap().phase,Phase::Cancelled);
        assert!(!path.exists());assert_eq!(fs::read_dir(dir.path()).unwrap().count(),0);
        assert!(dispatch.reserve_legacy().is_ok());
    }
    #[test]fn combined_capacity_leaves_legacy_slot(){
        let dir=tempfile::tempdir().unwrap();let(s,source)=listener();
        let dispatch=JobDispatch::default();let mut ids=Vec::new();
        for n in 0..MAX_VISIBLE_COPY_JOBS{
            ids.push(prepare(&dispatch,source.clone(),&dir.path().join(format!("f{n}"))).id);
        }
        assert!(matches!(dispatch.begin_selection("main"),Err(super::super::DispatchError::Registry(JobError::Capacity))));
        assert!(dispatch.reserve_legacy().is_ok());
        for id in ids{dispatch.cancel_download("main",&id).unwrap();dispatch.forget_download("main",&id).unwrap();}
        assert!(dispatch.begin_selection("main").is_ok());no_network(&s);
    }
}
