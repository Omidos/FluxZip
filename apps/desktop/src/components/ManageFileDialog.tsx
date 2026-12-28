import {useEffect,useRef,useState} from "react";
import {Icon} from "./Icon";
import {formatBytes} from "../format";
export type ManageAction={kind:"create_file"|"create_folder"|"rename"|"delete"|"copy"|"move";path:string;paths?:string[];name?:string;destination?:string};
type FileProgress={done:number;total:number;speed:number};
export function ManageFileDialog({action,sv,onClose,onDone}:{action:ManageAction;sv:boolean;onClose:()=>void;onDone:()=>void}){
 const ref=useRef<HTMLDialogElement>(null);
 const [name,setName]=useState(action.name??"");
 const [policy,setPolicy]=useState("error");
 const [applyAll,setApplyAll]=useState(false);
 const [error,setError]=useState("");
 const [deleteStopped,setDeleteStopped]=useState(false);
 const [pending,setPending]=useState(false);
 const [progress,setProgress]=useState<FileProgress|null>(null);
 const [jobIndex,setJobIndex]=useState(0);
 const [cancelled,setCancelled]=useState(false);
 const [paused,setPaused]=useState(false);
 const cancel=useRef(false);
 const started=useRef(false);
 const paths=action.paths?.length?action.paths:[action.path];
 const title=({copy:sv?"Kopiera":"Copy",move:sv?"Flytta":"Move",rename:sv?"Byt namn":"Rename",delete:sv?"Ta bort":"Delete",create_file:sv?"Ny fil":"New file",create_folder:sv?"Ny mapp":"New folder"})[action.kind];
 useEffect(()=>{const dialog=ref.current!;dialog.showModal();return()=>dialog.close();},[]);
 useEffect(()=>{const back=(event:Event)=>{event.preventDefault();event.stopImmediatePropagation();if(!pending)(deleteStopped?onDone:onClose)();};window.addEventListener("fluxzip:fileBack",back,true);return()=>window.removeEventListener("fluxzip:fileBack",back,true);},[pending,onClose,onDone,deleteStopped]);
 async function submit(chosenPolicy="error"){
    if(started.current)return;
    started.current=true;setError("");setDeleteStopped(false);setPending(true);setCancelled(false);setPaused(false);setPolicy("error");cancel.current=false;
    let unlisten:(()=>void)|undefined;
    try{
       const {invoke}=await import("@tauri-apps/api/core");
       const {listen}=await import("@tauri-apps/api/event");
       unlisten=await listen<FileProgress>("fluxzip:file-progress",event=>setProgress(event.payload));
       for(let i=jobIndex;i<paths.length;i++){
          if(cancel.current){setCancelled(true);break;}
          setJobIndex(i);setProgress(null);
          try{
              await invoke("manage_file",{action:action.kind==="delete"?"delete_confirmed":action.kind,path:paths[i],name:name||null,destination:action.destination??null,policy:i===jobIndex||applyAll?chosenPolicy:"error"});
          }catch(e){const data=e as {code?:string;message?:string};
             if(data.code==="cancelled"||cancel.current){setCancelled(true);break;}
             const message=data.message??String(e);
             const partial=message.match(/Delete stopped after removing (\d+) selected entries/);
             if(action.kind==="delete"&&partial){
                setDeleteStopped(true);
                setError(sv?`Borttagningen avbröts efter ${partial[1]} borttagna objekt. Återstående filer har inte tagits bort. Uppdatera mappen och kontrollera innehållet.`:message);
             }else if(sv&&message.includes("Source folder changed during operation")){
                setError("Mappens innehåll eller lagringsinformation ändrades. Åtgärden stoppades av säkerhetsskäl. Uppdatera mappen innan du försöker igen.");
             }else if(sv&&message.includes("Source changed during operation")){
                setError("Filen ändrades under åtgärden. Uppdatera mappen innan du försöker igen.");
             }else{setError(message);}

             if(data.code==="already_exists"&&(action.kind==="copy"||action.kind==="move"))setPolicy("conflict");
             return;
          }
          if(i===paths.length-1){onDone();return;}
       }
    }catch(e){setError((e as {message?:string}).message??String(e));}
    finally{unlisten?.();started.current=false;setPending(false);setPaused(false);}
 }
 async function togglePause(){const {invoke}=await import("@tauri-apps/api/core");await invoke("pause_file_operation",{paused:!paused});setPaused(!paused);}
 async function requestCancel(){cancel.current=true;const {invoke}=await import("@tauri-apps/api/core");await invoke("cancel_operation").catch(()=>{});}
 const needsName=action.kind==="rename"||action.kind.startsWith("create_");
 const eta=progress&&progress.speed>0&&progress.total>progress.done?Math.ceil((progress.total-progress.done)/progress.speed):null;
 return <dialog ref={ref} className="workflow-dialog native-manage-dialog" aria-label={title} onCancel={e=>{e.preventDefault();e.stopPropagation();if(!pending)(deleteStopped?onDone:onClose)();}}>
   <header className="file-head"><h2>{title}</h2><button className="icon-btn" disabled={pending} onClick={deleteStopped?onDone:onClose} aria-label={sv?"Stäng":"Close"}><Icon name="x"/></button></header>
   {needsName?<label>{sv?"Namn":"Name"}<input autoFocus className="text-input" value={name} onChange={e=>setName(e.target.value)} onKeyDown={e=>{if(e.key==="Enter"&&name.trim())void submit();}}/></label>:
   <p>{action.kind==="delete"?(sv?"Ta bort permanent?":"Delete permanently?"):title} <strong>{paths[jobIndex]?.split(/[\\/]/).pop()}</strong>{paths.length>1&&` (${jobIndex+1}/${paths.length})`}</p>}
   {action.kind==="delete"&&<p className="error-text">{sv?"Filer och eventuellt mappinnehåll tas bort permanent.":"Files and any folder contents will be permanently deleted."}</p>}
   {action.destination&&<p>{sv?"Destination":"Destination"}: {action.destination}</p>}
   {error&&<p role="alert" className="error-text">{error}</p>}
   {cancelled&&<p role="status">{sv?"Avbrutet. Redan slutförda filer behålls.":"Cancelled. Completed files are retained."}</p>}
   {pending&&<div className="native-job-progress"><progress value={progress&&progress.total>0?progress.done:undefined} max={progress?.total||1} aria-label={sv?"Arbetar…":"Working…"}/>{progress&&<small>{formatBytes(progress.done)} / {formatBytes(progress.total)} · {(progress.speed/1_000_000).toFixed(1)} MB/s{eta!==null&&` · ${eta} s`}</small>}<span>{jobIndex+1} / {paths.length}</span></div>}
   {pending?<div className="op-actions">{progress&&(action.kind==="copy"||action.kind==="move")&&<button className="btn secondary" onClick={()=>void togglePause()}>{paused?(sv?"Fortsätt":"Resume"):(sv?"Pausa":"Pause")}</button>}{(action.kind==="copy"||action.kind==="move"||action.kind==="rename")&&<button className="btn ghost" onClick={()=>void requestCancel()}>{sv?"Avbryt jobbet":"Cancel job"}</button>}</div>:deleteStopped?<button className="btn primary" onClick={onDone}>{sv?"Klar":"Done"}</button>:cancelled?<button className="btn primary" onClick={onDone}>{sv?"Klar":"Done"}</button>:policy==="conflict"?<>
     {paths.length>1&&<label className="native-apply-all"><input type="checkbox" checked={applyAll} onChange={e=>setApplyAll(e.target.checked)}/>{sv?"Använd för alla konflikter":"Apply to all conflicts"}</label>}
     <div className="op-actions">
     <button className="btn secondary" onClick={()=>void submit("replace")}>{sv?"Ersätt":"Replace"}</button>
     <button className="btn primary" onClick={()=>void submit("keep_both")}>{sv?"Behåll båda":"Keep both"}</button>
     <button className="btn ghost" onClick={()=>void submit("skip")}>{sv?"Hoppa över":"Skip"}</button>
     <button className="btn ghost" onClick={onDone}>{sv?"Avbryt":"Cancel"}</button>
   </div></>:<div className="op-actions"><button className="btn ghost" onClick={onClose}>{sv?"Avbryt":"Cancel"}</button><button className={`btn primary ${action.kind==="delete"?"danger":""}`} disabled={needsName&&!name.trim()} onClick={()=>void submit()}>{title}</button></div>}
 </dialog>;
}
