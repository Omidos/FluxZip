import {useEffect,useMemo,useRef,useState} from "react";
import {listArchive,isTauri} from "../api";
import type {ArchiveEntry,ArchiveListing} from "../types";
import {formatBytes} from "../format";
import {Icon} from "./Icon";
import {QuickLook,previewRequestId} from "./QuickLook";
type Row={name:string;path:string;isDir:boolean;entry?:ArchiveEntry;sizeBytes?:number;encrypted?:boolean};
type VfsIndex={entries:Array<{path:string;name:string;parent:string;isDir:boolean;sizeBytes:number;modified?:string;encrypted:boolean}>,encrypted:boolean,format:string,session?:string};
function portable(raw:string):string|null {
 const path=raw.replaceAll("\\","/");
 const parts=path.split("/").filter(Boolean);
 if(!parts.length||path.startsWith("/")||parts.some(part=>part===".."||part==="."||part.includes(":")||part.includes("\0")||/[. ]$/.test(part)))return null;
 return parts.join("/");
}
export function archiveRows(listing:ArchiveListing,prefix:string):Row[]{
 const map=new Map<string,Row>();
 for(const entry of listing.entries){
   const path=portable(entry.path);
   if(!path||!path.startsWith(prefix))continue;
   const tail=path.slice(prefix.length);
   if(!tail)continue;
   const [name,...rest]=tail.split("/");
   const key=prefix+name;
   const isDir=rest.length>0||entry.is_dir;
   if(isDir)map.set(key,{name,path:key,isDir:true});
   else if(!map.has(key))map.set(key,{name,path:key,isDir:false,entry,encrypted:entry.encrypted});
 }
 return [...map.values()].sort((a,b)=>a.isDir===b.isDir?a.name.localeCompare(b.name,undefined,{numeric:true}):a.isDir?-1:1);
}
export function ArchiveBrowser({sv,path,onClose,onDetails,onIndexed}:{onIndexed?:(path:string)=>void;sv:boolean;path:string;onClose:()=>void;onDetails:()=>void}){
 const ref=useRef<HTMLDialogElement>(null);
 const filterInput=useRef<HTMLInputElement>(null);
 const passwordInput=useRef<HTMLInputElement>(null);
 const currentPath=useRef(path);currentPath.current=path;
 const [loadedPath,setLoadedPath]=useState<string|null>(null);
 const [attemptPath,setAttemptPath]=useState(path);
 const [notice,setNotice]=useState("");
 const [listing,setListing]=useState<ArchiveListing|null>(null);
 const [index,setIndex]=useState<VfsIndex|null>(null);
 const [error,setError]=useState("");
 const [prefix,setPrefix]=useState("");
 const [filter,setFilter]=useState("");
 const [selected,setSelected]=useState<string|null>(null);
 const [preview,setPreview]=useState<Row|null>(null);
 const [passwordState,setPasswordState]=useState({path,value:""});
 const password=passwordState.path===path?passwordState.value:"";
 const setPassword=(value:string)=>setPasswordState({path,value});
 const [pending,setPending]=useState(false);
 const token=useRef(0);
 const request=useRef<string|null>(null);
 const archiveSession=useRef<string|null>(null);
 const expiryTimer=useRef<ReturnType<typeof setTimeout>|null>(null);
 const revokeSession=(session:string)=>void import("@tauri-apps/api/core").then(({invoke})=>invoke("close_archive_session",{session})).catch(()=>{});
 function clearSession(){
   if(expiryTimer.current!==null){clearTimeout(expiryTimer.current);expiryTimer.current=null}
   const previous=archiveSession.current;archiveSession.current=null;if(previous)revokeSession(previous);
 }
 function invalidateSession(session:string){
   if(archiveSession.current!==session)return;
   clearSession();token.current++;setLoadedPath(null);setListing(null);setIndex(null);setPrefix("");setFilter("");setSelected(null);setPreview(null);setPassword("");setNotice("");setError(sv?"Arkivet ändrades eller sessionen upphörde. Läs in arkivet igen innan du förhandsvisar.":"Archive changed or session expired. Reindex before previewing.");
 }
 async function read(pw?:string){
  clearSession();const n=++token.current;const requestId=previewRequestId();request.current=requestId;
  setAttemptPath(path);setPending(true);setError("");setNotice("");setLoadedPath(null);setListing(null);setIndex(null);setPrefix("");setFilter("");setSelected(null);setPreview(null);
  try{if(isTauri()){const {invoke}=await import("@tauri-apps/api/core");if(token.current!==n||currentPath.current!==path)return;const data=await invoke<VfsIndex>("archive_vfs_index",{path,password:pw||null,requestId});if(token.current!==n||currentPath.current!==path){if(data.session)revokeSession(data.session);return;}
    archiveSession.current=data.session??null;
    if(data.session){const id=data.session;expiryTimer.current=setTimeout(()=>invalidateSession(id),300_000)}
    setIndex(data);setLoadedPath(path);onIndexed?.(path);}else{const data=await listArchive(path,pw);if(token.current!==n||currentPath.current!==path)return;setListing(data);setLoadedPath(path);}}
  catch(e){if(token.current===n&&currentPath.current===path){if((e as {code?:string})?.code==="archive_changed")setPassword("");setError((e as {message?:string})?.message??String(e))}}
  finally{if(token.current===n&&currentPath.current===path)setPending(false);}
 }
 useEffect(()=>{const dialog=ref.current!;dialog.showModal();setPassword("");void read();return()=>{token.current++;clearSession();dialog.close();const requestId=request.current;if(isTauri()&&requestId)void import("@tauri-apps/api/core").then(({invoke})=>invoke("cancel_preview",{requestId})).catch(()=>{});};},[path]);
 useEffect(()=>{if(notice&&!preview)passwordInput.current?.focus()},[notice,preview]);
 const ready=loadedPath===path;
 const encrypted=ready&&Boolean(index?.encrypted||listing?.encrypted||index?.entries.some(row=>row.encrypted)||listing?.entries.some(row=>row.encrypted));
 const format=ready?(index?.format??listing?.format):undefined;
 const rows=useMemo<Row[]>(()=>(!ready?[]:index?index.entries.filter(e=>e.parent===prefix.replace(/\/$/,"")).map(e=>({path:e.path,name:e.name,isDir:e.isDir,sizeBytes:e.sizeBytes,encrypted:e.encrypted})):listing?archiveRows(listing,prefix):[]).filter(e=>e.name.toLocaleLowerCase().includes(filter.toLocaleLowerCase())),[listing,index,prefix,filter,ready]);
 const visibleSelected=rows.find(row=>row.path===selected);
 function filterRows(value:string){setFilter(value);setSelected(null);setNotice("")}
 function activate(row:Row){
   // Never activate an invisible, stale or not-yet-loaded member.
   const current=rows.find(candidate=>candidate.path===row.path);if(!ready||!current)return;
   setSelected(current.path);setNotice("");
   if(current.isDir){setPrefix(current.path+"/");filterRows("");return}
   if(current.encrypted&&!password){setNotice(sv?"Ange arkivets lösenord för att förhandsvisa den här filen.":"Enter the archive password to preview this file.");passwordInput.current?.focus();return}
   setPreview(current);
 }
 function up(){const parts=prefix.split("/").filter(Boolean);parts.pop();setPrefix(parts.length?parts.join("/")+"/":"");filterRows("")}
 function rowKey(event:React.KeyboardEvent<HTMLButtonElement>,row:Row){
   if(event.key==="Enter"||event.key===" "){
     event.preventDefault();event.stopPropagation();if(event.repeat)return;
     if(event.key==="Enter"||!row.isDir)activate(row);else setSelected(row.path);return;
   }
   const index=rows.findIndex(candidate=>candidate.path===row.path);
   const next=event.key==="ArrowDown"?Math.min(rows.length-1,index+1):event.key==="ArrowUp"?Math.max(0,index-1):event.key==="Home"?0:event.key==="End"?rows.length-1:null;
   if(next!==null){event.preventDefault();event.stopPropagation();ref.current?.querySelectorAll<HTMLButtonElement>(".native-archive-row")[next]?.focus()}
 }
 function rowsKey(event:React.KeyboardEvent<HTMLDivElement>){
   if(event.target instanceof HTMLInputElement)return;
   if((event.key==="Enter"||event.key===" ")&&event.target===event.currentTarget&&visibleSelected){event.preventDefault();event.stopPropagation();if(!event.repeat&&(event.key==="Enter"||!visibleSelected.isDir))activate(visibleSelected)}
   else if(event.key.length===1&&!event.ctrlKey&&!event.metaKey&&!event.altKey&&event.key!==" "){event.preventDefault();filterRows(filter+event.key);filterInput.current?.focus()}
 }
 return <dialog ref={ref} className="native-archive-browser" aria-label={sv?"Arkiv som mapp":"Archive folder"} onCancel={e=>{e.preventDefault();e.stopPropagation();if(preview)setPreview(null);else if(filter)filterRows("");else onClose();}}>
  <header className="native-toolbar"><Icon name="archive" size={20}/><strong>{path.split(/[\\/]/).pop()}</strong><span className="archive-read-only">{sv?"Skrivskyddat · endast FluxFiles":"Read only · FluxFiles only"}</span><button className="native-tool" aria-label={sv?"Stäng":"Close"} onClick={onClose}><Icon name="x"/></button></header>
  <div className="native-archive-path"><button className="native-tool" disabled={!ready||!prefix} onClick={up} aria-label={sv?"Upp en nivå":"Up"}><Icon name="chevronUp"/></button><button disabled={!ready} onClick={()=>{setPrefix("");filterRows("");}}>{sv?"Arkiv":"Archive"}</button>{prefix.split("/").filter(Boolean).map((part,i)=><span key={i}><Icon name="chevronRight" size={12}/><button disabled={!ready} onClick={()=>{setPrefix(prefix.split("/").slice(0,i+1).join("/")+"/");filterRows("");}}>{part}</button></span>)}<input ref={filterInput} type="search" className="text-input" disabled={!ready} value={filter} onChange={e=>filterRows(e.target.value)} aria-label={sv?"Filtrera arkiv":"Filter archive"} placeholder={sv?"Filtrera":"Filter"}/></div>
  {attemptPath===path&&pending&&<progress aria-label={sv?"Läser metadata":"Reading metadata"}/>}
  {attemptPath===path&&error&&<div className="archive-browser-error"><p role="alert">{error}</p><label>{sv?"Lösenord (vid behov)":"Password (if needed)"}<input ref={passwordInput} type="password" autoComplete="off" className="text-input" value={password} onChange={e=>{setPassword(e.target.value);setNotice("")}}/></label><button className="btn primary" onClick={()=>void read(password)}>{sv?"Försök igen":"Retry"}</button></div>}
  {encrypted&&!error&&<label className="archive-password">{sv?"Arkivlösenord (endast denna visning)":"Archive password (this view only)"}<input ref={passwordInput} type="password" autoComplete="off" className="text-input" value={password} onChange={e=>{setPassword(e.target.value);setNotice("")}}/></label>}
  {ready&&isTauri()&&!index?.session&&<small className="archive-preview-cost">{sv?"Arkivets identitet kontrolleras per åtgärd på denna plattform. Läs in det igen efter filändringar.":"Archive identity is checked per operation on this platform. Reindex after file changes."}</small>}
  {ready&&(format==="seven_zip"||format==="7z"||format==="tar_zst"||format==="tar.zst")&&<small className="archive-preview-cost">{sv?"Förhandsvisning kan behöva läsa tidigare arkivdata och tar ibland längre tid. Säkerhetsgränser gäller.":"Preview may need to read preceding archive data and can take longer. Safety limits apply."}</small>}
  {notice&&ready&&<p role="status" className="archive-preview-cost">{notice}</p>}
  {ready&&(listing||index)&&<div className="native-archive-rows" tabIndex={0} aria-label={sv?"Arkivinnehåll":"Archive contents"} onKeyDown={rowsKey}>
    {rows.length===0&&<p className="empty-inline">{sv?"Mappen är tom":"Folder is empty"}</p>}
    {rows.map(row=><button type="button" className={`native-archive-row ${visibleSelected?.path===row.path?"selected":""}`} key={row.path} onFocus={()=>setSelected(row.path)} onClick={e=>{e.currentTarget.focus({preventScroll:true});setSelected(row.path);}} onDoubleClick={()=>activate(row)} onKeyDown={e=>rowKey(e,row)} aria-pressed={visibleSelected?.path===row.path}><Icon name={row.isDir?"folder":"file"} size={21}/><span>{row.name}</span><small>{row.isDir?"—":formatBytes(row.sizeBytes??row.entry?.uncompressed_size??0)}{row.encrypted&&" 🔒"}</small></button>)}
  </div>}
  <footer className="native-footer"><span>{rows.length} {sv?"objekt":"items"}</span>{visibleSelected&&<button className="native-footer-action" onClick={()=>activate(visibleSelected)}><Icon name={visibleSelected.isDir?"folder":"file"} size={17}/>{visibleSelected.isDir?(sv?"Öppna mapp":"Open folder"):(sv?"Förhandsvisa":"Preview")}</button>}<button className="native-footer-action" onClick={onDetails}><Icon name="archive"/>{sv?"Arkivåtgärder / packa upp":"Archive actions / extract"}</button></footer>
  {ready&&preview&&rows.some(row=>row.path===preview.path)&&<QuickLook key={JSON.stringify([path,preview.path,index?.session])} sv={sv} path={path} archiveSession={index?.session} onArchiveInvalid={invalidateSession} entry={preview.entry?.path??preview.path} name={preview.name} password={password} onClose={()=>setPreview(null)} onNavigate={direction=>{const files=rows.filter(r=>!r.isDir);const index=files.findIndex(r=>r.path===preview.path);if(files[index+direction]){const next=files[index+direction];if(next.encrypted&&!password){setPreview(null);activate(next)}else{setSelected(next.path);setPreview(next)}}}}/>}
 </dialog>;
}
