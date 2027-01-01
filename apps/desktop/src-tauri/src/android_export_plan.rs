//! Private staged extraction -> scoped Android publication. The provider owns
//! URI identity; never reconstruct an URI from a public path. No directory
//! deletion: SAF's "empty dir" implementation is check-then-deleteDocument.
use fluxzip_core::{ArchiveError,CancelToken,Result};
use std::{collections::{BTreeMap,BTreeSet},path::{Component,Path,PathBuf}};
use walkdir::WalkDir;

const MAX_ENTRIES:usize=100_000;
pub(super) fn safe_leaf(name:&str)->Result<&str>{
    if name.is_empty()||name=="."||name==".."||name.len()>255||name.contains(['/', '\\'])||name.chars().any(char::is_control){
        return Err(ArchiveError::InvalidInput("Invalid staged Android file name".into()))
    }
    Ok(name)
}
// android-fs 31.0.1 AFMediaStore intentionally does not use IS_PENDING
// on Android 10; callers must use the explicit system folder picker instead.
pub(super) fn pending_downloads_available(api_level:i32)->bool{api_level>=30}
fn check(token:&CancelToken)->Result<()>{if token.is_cancelled(){Err(ArchiveError::Cancelled)}else{Ok(())}}
#[derive(Debug)]
struct Item{relative:PathBuf,directory:bool}
#[derive(Debug)]
pub(super) struct ExportPlan{root:PathBuf,items:Vec<Item>}
impl ExportPlan{
    pub(super) fn scan(root:&Path,token:&CancelToken)->Result<Self>{
        check(token)?;
        if !std::fs::symlink_metadata(root)?.file_type().is_dir(){return Err(ArchiveError::InvalidInput("Invalid staged directory".into()))}
        let mut items=Vec::new();
        // Sort parent-first and keep a checked manifest; no late creation
        // after discovering a bad filename/link elsewhere in the archive.
        for item in WalkDir::new(root).min_depth(1).sort_by_file_name().follow_links(false){
            check(token)?;
            let item=item.map_err(|e|ArchiveError::Other(e.to_string()))?;
            if items.len()>=MAX_ENTRIES||item.depth()>128{return Err(ArchiveError::InvalidInput("Android export exceeds safe entry or depth limit".into()))}
            let rel=item.path().strip_prefix(root).map_err(|_|ArchiveError::InvalidInput("Invalid staged path".into()))?;
            for component in rel.components(){
                let Component::Normal(name)=component else{return Err(ArchiveError::InvalidInput("Invalid staged path".into()))};
                safe_leaf(name.to_str().ok_or_else(||ArchiveError::InvalidInput("Android export requires UTF-8 filenames".into()))?)?;
            }
            if !item.file_type().is_dir()&&!item.file_type().is_file(){return Err(ArchiveError::Unsupported("Links and special files cannot be exported".into()))}
            items.push(Item{relative:rel.into(),directory:item.file_type().is_dir()});
        }
        check(token)?;
        Ok(Self{root:root.to_owned(),items})
    }
    pub(super) fn empty(&self)->bool{self.items.is_empty()}
    pub(super) fn flat(&self)->bool{self.items.iter().all(|i|!i.directory&&i.relative.components().count()==1)}
}

// Native adapter: new object methods return the provider's actual URI. For
// documents inspect the exact selected/created parent before writing; never
// overwrite an existing URI supplied by a broken provider.
pub(super) trait Publisher {
    type Uri:Clone+Eq;
    fn same(&self,a:&Self::Uri,b:&Self::Uri)->bool{a==b}
    fn children(&self,parent:&Self::Uri)->Result<Vec<Self::Uri>>;
    fn create_dir(&self,parent:&Self::Uri,name:&str)->Result<Self::Uri>;
    fn create_file(&self,parent:Option<&Self::Uri>,name:&str)->Result<Self::Uri>;
    fn name(&self,uri:&Self::Uri)->Result<String>;
    fn write(&self,path:&Path,uri:&Self::Uri,token:&CancelToken)->Result<()>;
    fn publish(&self,uri:&Self::Uri)->Result<()>;
    fn remove_file(&self,uri:&Self::Uri)->Result<()>;
}
#[derive(Debug)]
pub(super) struct Published{pub(super) destination:PathBuf,pub(super) outputs:Vec<PathBuf>}
fn new_uri<P:Publisher>(p:&P,uri:&P::Uri,parent:Option<&P::Uri>,before:&[P::Uri],files:&[P::Uri],dirs:&[P::Uri])->Result<()>{
    if parent.is_some_and(|parent|p.same(parent,uri))||before.iter().chain(files).chain(dirs).any(|known|p.same(known,uri)){
        return Err(ArchiveError::InvalidInput("Provider returned an existing item; nothing is overwritten".into()))
    }
    if let Some(parent)=parent{
        // Confirm this new URI is a direct child of the exact selected/owned
        // directory. If provider confirmation fails, do not write/remove it.
        let uncertain=||ArchiveError::Other("Provider could not confirm the new item. It may remain for manual inspection; no unverified item is written or removed.".into());
        if !p.children(parent).map_err(|_|uncertain())?.iter().any(|child|p.same(child,uri)){return Err(uncertain())}
    }
    Ok(())
}
fn rollback<P:Publisher>(p:&P,files:&[P::Uri],dirs:&[P::Uri],err:ArchiveError)->ArchiveError{
    // Do not call remove_dir even on an allegedly empty content URI:
    // the pinned Android plugin's query + deleteDocument is non-atomic.
    let failed=files.iter().rev().filter(|uri|p.remove_file(uri).is_err()).count();
    if failed==0&&dirs.is_empty(){return err}
    ArchiveError::Other(format!("{err}. Cleanup: {failed} newly created file(s) could not be removed; {} newly created provider folder(s) were left in place for manual inspection to protect unrelated files.",dirs.len()))
}
pub(super) fn publish<P:Publisher>(p:&P,plan:&ExportPlan,root:Option<&P::Uri>,folder_name:&str,token:&CancelToken)->Result<Published>{
    if plan.empty(){return Err(ArchiveError::InvalidInput("The selection contains no files or folders to extract".into()))}
    if root.is_none()&&!plan.flat(){return Err(ArchiveError::InvalidInput("Choose a system folder to preserve archive directories in scoped Downloads".into()))}
    check(token)?;
    let mut files=Vec::new();
    let mut dirs=Vec::new();
    let result=(||->Result<Published>{
        let mut parents=BTreeMap::new();
        let base=if let Some(root)=root{
            let before=p.children(root)?;
            let uri=p.create_dir(root,safe_leaf(folder_name)?)?;
            new_uri(p,&uri,Some(root),&before,&files,&dirs)?;
            dirs.push(uri.clone()); // before get_name can fail
            let actual=p.name(&uri)?;
            let base=PathBuf::from(safe_leaf(&actual)?);
            parents.insert(PathBuf::new(),uri);
            base
        }else{PathBuf::from("Download")};
        let mut outputs=Vec::new();
        let mut public_names=BTreeSet::new();
        for item in &plan.items{
            check(token)?;
            let name=safe_leaf(item.relative.file_name().and_then(|n|n.to_str()).ok_or_else(||ArchiveError::InvalidInput("Invalid staged path".into()))?)?;
            let parent=if root.is_some(){Some(parents.get(item.relative.parent().unwrap_or(Path::new(""))).ok_or_else(||ArchiveError::InvalidInput("Missing staged parent".into()))?)}else{None};
            let before=if let Some(parent)=parent{p.children(parent)?}else{Vec::new()};
            if item.directory{
                let parent=parent.ok_or_else(||ArchiveError::InvalidInput("Choose a system folder".into()))?;
                let child=p.create_dir(parent,name)?;
                new_uri(p,&child,Some(parent),&before,&files,&dirs)?;
                dirs.push(child.clone());
                if p.name(&child)?!=name{return Err(ArchiveError::InvalidInput("Provider changed an archive folder name; choose another folder".into()))}
                parents.insert(item.relative.clone(),child);
            }else{
                let child=p.create_file(parent,name)?;
                new_uri(p,&child,parent,&before,&files,&dirs)?;
                files.push(child.clone());
                if root.is_some()&&p.name(&child)?!=name{return Err(ArchiveError::InvalidInput("Provider changed an archive filename; choose another folder".into()))}
                let src=plan.root.join(&item.relative);
                if !std::fs::symlink_metadata(&src)?.file_type().is_file(){return Err(ArchiveError::InvalidInput("Staged file changed".into()))}
                p.write(&src,&child,token)?;
            }
        }
        check(token)?;
        if root.is_none(){
            // All writes succeeded before the first pending file is published.
            // If publication or metadata lookup fails, remove all known URIs.
            for uri in &files{
                check(token)?;
                p.publish(uri)?;
                let actual=p.name(uri)?;
                let actual=safe_leaf(&actual)?;
                if !public_names.insert(actual.to_lowercase()){return Err(ArchiveError::InvalidInput("Provider returned duplicate Downloads names".into()))}
                outputs.push(base.join(actual));
            }
        }else{outputs.push(base.clone())}
        check(token)?;
        Ok(Published{destination:base,outputs})
    })();
    result.map_err(|e|rollback(p,&files,&dirs,e))
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::{cell::{Cell,RefCell},collections::BTreeMap,fs};
    #[derive(Debug,Clone)]
    struct Node{parent:Option<u32>,name:String,dir:bool,written:bool,pending:bool}
    struct Fake{
        nodes:RefCell<BTreeMap<u32,Node>>,next:Cell<u32>,writes:Cell<usize>,pubs:Cell<usize>,
        fail_write:usize,fail_publish:usize,reused:bool,cancel:bool,fail_remove:bool,wrong_parent:bool,
    }
    impl Fake{
        fn new()->Self{
            let mut n=BTreeMap::new();
            n.insert(1,Node{parent:None,name:"selected".into(),dir:true,written:false,pending:false});
            n.insert(2,Node{parent:None,name:"unrelated.txt".into(),dir:false,written:true,pending:false});
            n.insert(3,Node{parent:Some(1),name:"unrelated.txt".into(),dir:false,written:true,pending:false});
            Self{nodes:RefCell::new(n),next:Cell::new(4),writes:Cell::new(0),pubs:Cell::new(0),fail_write:0,fail_publish:0,reused:false,cancel:false,fail_remove:false,wrong_parent:false}
        }
        fn insert(&self,parent:Option<u32>,name:&str,dir:bool)->u32{
            let id=self.next.get();self.next.set(id+1);
            let name=if self.nodes.borrow().values().any(|n|n.parent==parent&&n.name==name){format!("{name}-new")}else{name.into()};
            self.nodes.borrow_mut().insert(id,Node{parent,name,dir,written:false,pending:parent.is_none()});id
        }
        fn untouched(&self){let n=self.nodes.borrow();assert!(n[&2].written&&n[&3].written)}
        fn owned_files(&self)->usize{self.nodes.borrow().iter().filter(|(k,n)|**k>3&&!n.dir).count()}
        fn owned_dirs(&self)->usize{self.nodes.borrow().iter().filter(|(k,n)|**k>3&&n.dir).count()}
    }
    impl Publisher for Fake{
        type Uri=u32;
        fn children(&self,p:&u32)->Result<Vec<u32>>{Ok(self.nodes.borrow().iter().filter(|(_,n)|n.parent==Some(*p)).map(|(k,_)|*k).collect())}
        fn create_dir(&self,p:&u32,name:&str)->Result<u32>{
            if self.reused{return Ok(3)}
            Ok(self.insert(Some(*p),name,true))
        }
        fn create_file(&self,p:Option<&u32>,name:&str)->Result<u32>{Ok(self.insert(if self.wrong_parent{Some(1)}else{p.copied()},name,false))}
        fn name(&self,u:&u32)->Result<String>{Ok(self.nodes.borrow()[u].name.clone())}
        fn write(&self,path:&Path,u:&u32,t:&CancelToken)->Result<()>{
            assert!(!fs::read(path)?.is_empty());self.writes.set(self.writes.get()+1);
            if self.cancel{t.cancel()}
            if self.writes.get()==self.fail_write{return Err(ArchiveError::Other("write failed".into()))}
            self.nodes.borrow_mut().get_mut(u).unwrap().written=true;Ok(())
        }
        fn publish(&self,u:&u32)->Result<()>{
            // No pending media file is committed until every staged write is done.
            assert!(self.nodes.borrow().iter().filter(|(k,n)|**k>3&&!n.dir).all(|(_,n)|n.written));
            self.pubs.set(self.pubs.get()+1);
            if self.pubs.get()==self.fail_publish{return Err(ArchiveError::Other("pending failed".into()))}
            self.nodes.borrow_mut().get_mut(u).unwrap().pending=false;Ok(())
        }
        fn remove_file(&self,u:&u32)->Result<()>{
            assert!(*u>3,"refused unrelated URI");
            assert!(!self.nodes.borrow()[u].dir,"never delete provider dirs");
            if self.fail_remove{return Err(ArchiveError::Other("provider refused cleanup".into()))}
            self.nodes.borrow_mut().remove(u);Ok(())
        }
    }
    fn fixtures(nested:bool)->tempfile::TempDir{
        let d=tempfile::tempdir().unwrap();
        fs::write(d.path().join("unrelated.txt"),b"a").unwrap();
        if nested{
            fs::create_dir(d.path().join("sub")).unwrap();
            fs::write(d.path().join("sub/b"),b"b").unwrap();
            fs::create_dir(d.path().join("empty")).unwrap();
        }else{fs::write(d.path().join("second.txt"),b"b").unwrap()}
        d
    }
    #[test]fn pending_downloads_requires_api_30_or_newer(){
        for old in [-1,0,28,29]{assert!(!pending_downloads_available(old),"API {old} must use system picker")}
        for supported in [30,31,34,35]{assert!(pending_downloads_available(supported),"API {supported} may use scoped pending Downloads")}
    }
    #[test]fn complete_flat_export_records_actual_names_and_no_folders(){
        let d=fixtures(false);let t=CancelToken::new();let plan=ExportPlan::scan(d.path(),&t).unwrap();assert!(plan.flat());
        let f=Fake::new();let result=publish(&f,&plan,None,"archive",&t).unwrap();
        assert_eq!(f.owned_dirs(),0);assert_eq!(f.owned_files(),2);f.untouched();
        assert_eq!(result.destination,Path::new("Download"));assert!(result.outputs.contains(&PathBuf::from("Download/unrelated.txt-new")));
        assert!(f.nodes.borrow().iter().filter(|(k,n)|**k>3&&!n.dir).all(|(_,n)|!n.pending));
    }
    #[test]fn flat_failures_cancellation_and_publish_error_roll_back_all_created_files(){
        let d=fixtures(false);
        for case in 0..3{
            let t=CancelToken::new();let plan=ExportPlan::scan(d.path(),&t).unwrap();let mut f=Fake::new();
            match case{0=>f.fail_write=2,1=>f.fail_publish=2,_=>f.cancel=true};
            assert!(publish(&f,&plan,None,"archive",&t).is_err());
            assert_eq!(f.owned_dirs(),0);assert_eq!(f.owned_files(),0);f.untouched();
        }
    }
    #[test]fn nested_tree_success_and_failure_preserve_unrelated_files(){
        let d=fixtures(true);let t=CancelToken::new();let plan=ExportPlan::scan(d.path(),&t).unwrap();assert!(!plan.flat());
        let f=Fake::new();assert!(publish(&f,&plan,None,"archive",&t).is_err());assert_eq!(f.owned_dirs(),0);
        let result=publish(&f,&plan,Some(&1),"archive",&t).unwrap();assert_eq!(result.destination,Path::new("archive"));assert_eq!(f.owned_files(),2);assert_eq!(f.owned_dirs(),3);f.untouched();
        let mut f=Fake::new();f.fail_write=2;
        let err=publish(&f,&plan,Some(&1),"archive",&t).unwrap_err().to_string();
        assert!(err.contains("were left in place"));assert_eq!(f.owned_files(),0);assert!(f.owned_dirs()>0);f.untouched();
    }
    #[test]fn reused_uri_never_written_or_removed_and_failed_cleanup_is_reported(){
        let d=fixtures(true);let t=CancelToken::new();let plan=ExportPlan::scan(d.path(),&t).unwrap();
        let mut f=Fake::new();f.reused=true;assert!(publish(&f,&plan,Some(&1),"archive",&t).is_err());assert_eq!(f.writes.get(),0);f.untouched();
        let d=fixtures(false);let plan=ExportPlan::scan(d.path(),&t).unwrap();
        let mut f=Fake::new();f.fail_write=2;f.fail_remove=true;
        let err=publish(&f,&plan,None,"archive",&t).unwrap_err().to_string();assert!(err.contains("2 newly created file(s) could not be removed"));f.untouched();
    }
    #[test]fn unconfirmed_parent_child_is_not_written_or_deleted(){
        let d=fixtures(true);let t=CancelToken::new();let plan=ExportPlan::scan(d.path(),&t).unwrap();
        let mut f=Fake::new();f.wrong_parent=true;
        let err=publish(&f,&plan,Some(&1),"archive",&t).unwrap_err().to_string();
        assert!(err.contains("could not confirm"));assert_eq!(f.writes.get(),0);assert_eq!(f.owned_files(),1);f.untouched();
    }
    #[test]fn preflight_empty_bad_names_link_and_cancel_do_not_publish(){
        let d=tempfile::tempdir().unwrap();let t=CancelToken::new();let f=Fake::new();
        let plan=ExportPlan::scan(d.path(),&t).unwrap();assert!(plan.empty());assert!(publish(&f,&plan,None,"archive",&t).is_err());assert_eq!(f.next.get(),4);
        #[cfg(unix)]{
            fs::write(d.path().join("ordinary"),b"fixture").unwrap();
            std::os::unix::fs::symlink(d.path().join("ordinary"),d.path().join("alias")).unwrap();assert!(ExportPlan::scan(d.path(),&t).is_err());
            fs::remove_file(d.path().join("alias")).unwrap();fs::write(d.path().join("unsafe\\name"),b"x").unwrap();assert!(ExportPlan::scan(d.path(),&t).is_err());
        }
        t.cancel();assert!(matches!(ExportPlan::scan(d.path(),&t),Err(ArchiveError::Cancelled)));assert_eq!(f.next.get(),4);
    }
}
