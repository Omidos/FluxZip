import {useEffect,useRef,useState} from "react";
import type {InputSummary} from "../types";
import {Icon} from "./Icon";

type Mode="percent"|"width"|"height"|"longest"|"box";
type OutputFormat="preserve"|"png"|"jpeg"|"webp"|"bmp";
type Sizing={mode:Mode;value:number;width:number;height:number;keepAspect:boolean;allowUpscale:boolean;outputFormat:OutputFormat;jpegQuality:number};
type Session={id:string;names:string[];destination:string};
type Row={name:string;status:"ready"|"saved"|"failed"|"skipped"|"cancelled";original:[number,number]|null;target:[number,number]|null;destination:string|null;warning:string[];error:string|null};
type Progress={sessionId:string;done:number;total:number;row:Row};
export const canResizeImage=(row:InputSummary)=>!row.isDir&&/\.(jpe?g|png|webp|bmp)$/i.test(row.name)&&!/^(?:tree\/|content:\/\/)/i.test(row.path);
const errorText=(e:unknown)=>e&&typeof e==="object"&&"message" in e?String(e.message):String(e);
export function BatchResizeDialog({sv,rows,onClose,onDone}:{sv:boolean;rows:InputSummary[];onClose:()=>void;onDone:()=>void}){
 const ref=useRef<HTMLDialogElement>(null),sessionRef=useRef<Session|null>(null),busyRef=useRef(false),mounted=useRef(true);
 const [session,setSession]=useState<Session|null>(null);
 const formatAvailable=/Linux|X11/i.test(navigator.userAgent)&&!/Android/i.test(navigator.userAgent);
 const [options,setOptions]=useState<Sizing>({mode:"percent",value:50,width:1920,height:1080,keepAspect:true,allowUpscale:false,outputFormat:"preserve",jpegQuality:90});
 const [entries,setEntries]=useState<Row[]>([]),[busy,setBusy]=useState<"select"|"preview"|"run"|null>(null),[error,setError]=useState(""),[progress,setProgress]=useState<Progress|null>(null),[finished,setFinished]=useState(false),[cancelling,setCancelling]=useState(false);
 useEffect(()=>{mounted.current=true;const dialog=ref.current!;dialog.showModal();return()=>{mounted.current=false;dialog.close();const selection=sessionRef.current;if(selection)void import("@tauri-apps/api/core").then(({invoke})=>invoke("close_image_resize",{sessionId:selection.id})).catch(()=>{});};},[]);
 useEffect(()=>{const back=(event:Event)=>{event.preventDefault();event.stopImmediatePropagation();if(!busyRef.current)onClose();};window.addEventListener("fluxzip:fileBack",back,true);return()=>window.removeEventListener("fluxzip:fileBack",back,true);},[onClose]);
 function begin(phase:"select"|"preview"|"run"){if(busyRef.current)return false;busyRef.current=true;setBusy(phase);setError("");return true;}
 function end(){busyRef.current=false;if(mounted.current)setBusy(null);}
 function change(next:Partial<Sizing>){if(busyRef.current)return;setOptions(prev=>({...prev,...next}));setEntries([]);setFinished(false);}
 const valid=Number.isSafeInteger(options.value)&&options.value>0&&Number.isSafeInteger(options.width)&&options.width>0&&Number.isSafeInteger(options.height)&&options.height>0&&(options.outputFormat!=="jpeg"||(Number.isInteger(options.jpegQuality)&&options.jpegQuality>=1&&options.jpegQuality<=100));
 async function select(){if(!begin("select"))return;setEntries([]);setFinished(false);setSession(null);sessionRef.current=null;try{
   const {invoke}=await import("@tauri-apps/api/core");
   const selected=await invoke<Session|null>("prepare_image_resize",formatAvailable?{sv}:{sourcePaths:rows.map(r=>r.path),sv});
   if(!mounted.current){if(selected)await invoke("close_image_resize",{sessionId:selected.id});return;}
   sessionRef.current=selected;setSession(selected);
 }catch(e){if(mounted.current)setError(errorText(e));}finally{end();}}
 async function preview(){if(!session||!valid||!begin("preview"))return;setFinished(false);setEntries([]);setCancelling(false);try{
   const {invoke}=await import("@tauri-apps/api/core");const result=await invoke<Row[]>("preview_image_resize",{sessionId:session.id,options});if(mounted.current)setEntries(result);
 }catch(e){if(mounted.current)setError(errorText(e));}finally{if(mounted.current)setCancelling(false);end();}}
 async function run(){if(!session||!entries.some(e=>e.status==="ready")||!begin("run"))return;setEntries([]);setProgress(null);setCancelling(false);setFinished(false);let unlisten:(()=>void)|undefined;
   try{const {invoke}=await import("@tauri-apps/api/core");const {listen}=await import("@tauri-apps/api/event");
     unlisten=await listen<Progress>("fluxfiles:image-resize-progress",event=>{if(mounted.current&&event.payload.sessionId===session.id)setProgress(event.payload);});
     const results=await invoke<Row[]>("run_image_resize",{sessionId:session.id,options});if(mounted.current){setEntries(results);setFinished(true);}
   }catch(e){if(mounted.current)setError(errorText(e));}finally{unlisten?.();if(mounted.current)setCancelling(false);end();}}
 async function cancel(){if(!session||(busy!=="run"&&busy!=="preview")||cancelling)return;setCancelling(true);try{const {invoke}=await import("@tauri-apps/api/core");await invoke("cancel_image_resize",{sessionId:session.id});}catch(e){setError(errorText(e));setCancelling(false);}}
 const status=(s:Row["status"])=>sv?({ready:"Klar att spara",saved:"Sparad",skipped:"Hoppades över",failed:"Fel",cancelled:"Avbruten"}[s]):({ready:"Ready",saved:"Saved",skipped:"Skipped",failed:"Failed",cancelled:"Cancelled"}[s]);
 return <dialog ref={ref} className="workflow-dialog native-batch-rename" aria-label={sv?"Ändra bildstorlek":"Resize images"} onCancel={e=>{e.preventDefault();e.stopPropagation();if(!busy)onClose();}}>
  <header className="file-head"><h2>{sv?"Ändra bildstorlek":"Resize images"}</h2><button className="icon-btn" disabled={!!busy} onClick={finished?onDone:onClose} aria-label={sv?"Stäng":"Close"}><Icon name="x"/></button></header>
  <p>{sv?"Spara nya kopior. Originalen ändras aldrig. Befintliga namn hoppas över." : "Save new copies. Originals stay untouched. Existing destination names are skipped."}</p>
  {formatAvailable&&<p>{sv?"Välj upp till 32 bilder i systemväljaren, 16 MiB per fil och 128 MiB utdata totalt. Avbrytning innan batchen sparas lämnar inga kopior.":"Select up to 32 images in the native chooser, 16 MiB per file and 128 MiB total output. Cancelling before publication leaves no copies."}</p>}
  <div className="batch-preview" style={{maxHeight:"8rem",overflowY:"auto"}}>{(session?.names??rows.map(r=>r.name)).map((name,i)=><div key={`${i}:${name}`}>{name}</div>)}</div>
  <button className="btn secondary" disabled={!!busy} onClick={()=>void select()}>{session?(sv?"Ändra bildurval och målmapp":"Change sources and destination"):(sv?"Bekräfta bildurval och välj målmapp…":"Confirm sources and choose destination…")}</button>
  {session&&<p title={session.destination} style={{overflowWrap:"anywhere"}}>{sv?"Mål:":"Destination:"} {session.destination}</p>}
  <div className="batch-fields">
   {formatAvailable&&<><label>{sv?"Utdataformat":"Output format"}<select className="select-input" disabled={!!busy} value={options.outputFormat} onChange={e=>{const outputFormat=e.target.value as OutputFormat;change({outputFormat,...(options.outputFormat==="preserve"&&outputFormat!=="preserve"?{mode:"percent" as const,value:100}: {})});}}><option value="preserve">{sv?"Behåll originalformat":"Keep original format"}</option><option value="png">PNG ({sv?"förlustfri":"lossless"})</option><option value="jpeg">JPEG ({sv?"förlustkomprimering":"lossy"})</option><option value="webp">WebP ({sv?"förlustfri":"lossless"})</option><option value="bmp">BMP ({sv?"ogenomskinlig":"opaque"})</option></select></label>
   {options.outputFormat==="jpeg"&&<><label>{sv?"JPEG-kvalitet (1–100)":"JPEG quality (1–100)"}<input type="number" className="text-input" min="1" max="100" step="1" disabled={!!busy} value={options.jpegQuality||""} onChange={e=>change({jpegQuality:Number(e.target.value)})}/></label><p className="batch-option">{sv?"JPEG försämrar bildkvalitet och genomskinlighet blir vit bakgrund.":"JPEG is lossy and transparent pixels are composited onto white."}</p></>}
   {options.outputFormat==="bmp"&&<p className="batch-option">{sv?"BMP: genomskinliga bilder hoppas över. Välj PNG/WebP för bibehållen genomskinlighet.":"BMP: transparent images are skipped. Choose PNG/WebP to preserve alpha."}</p>}</>}
   <label>{sv?"Storleksläge":"Sizing mode"}<select className="select-input" disabled={!!busy} value={options.mode} onChange={e=>change({mode:e.target.value as Mode})}><option value="percent">{sv?"Procent":"Percent"}</option><option value="width">{sv?"Bredd (px)":"Width (px)"}</option><option value="height">{sv?"Höjd (px)":"Height (px)"}</option><option value="longest">{sv?"Längsta sida (px)":"Longest side (px)"}</option><option value="box">{sv?"Bredd × höjd":"Width × height"}</option></select></label>
   {options.mode==="box"?<><label>{sv?"Bredd":"Width"}<input className="text-input" type="number" min="1" disabled={!!busy} value={options.width||""} onChange={e=>change({width:Number(e.target.value)})}/></label><label>{sv?"Höjd":"Height"}<input className="text-input" type="number" min="1" disabled={!!busy} value={options.height||""} onChange={e=>change({height:Number(e.target.value)})}/></label></>:<label>{options.mode==="percent"?"%":"px"}<input className="text-input" type="number" min="1" disabled={!!busy} value={options.value||""} onChange={e=>change({value:Number(e.target.value)})}/></label>}
   {options.mode==="box"&&<label className="batch-option"><input type="checkbox" disabled={!!busy} checked={options.keepAspect} onChange={e=>change({keepAspect:e.target.checked})}/>{sv?"Behåll proportioner":"Keep aspect ratio"}</label>}
   <label className="batch-option"><input type="checkbox" disabled={!!busy} checked={options.allowUpscale} onChange={e=>change({allowUpscale:e.target.checked})}/>{sv?"Tillåt förstoring":"Allow enlargement"}</label>
  </div>
  {entries.length>0&&<div className="batch-preview" style={{maxHeight:"16rem",overflowY:"auto"}} aria-label={sv?"Bildresultat":"Image results"}><div className="batch-preview-head"><span>{sv?"Före":"Before"}</span><span>{sv?"Efter":"After"}</span></div>{entries.map((r,i)=><div key={i}><span>{r.name}{r.original?` (${r.original.join(" × ")})`:""}</span><span style={{overflowWrap:"anywhere"}}>{r.destination}{r.target?` (${r.target.join(" × ")})`:""}<br/>{status(r.status)}{r.error&&<small> · {r.error}</small>}{r.warning.map(w=><small key={w}><br/>{w}</small>)}</span></div>)}</div>}
  {error&&<p className="error-text" role="alert">{error}</p>}
  {busy&&<div aria-live="polite">{busy==="run"?<><progress max={progress?.total??session?.names.length??1} value={progress?.done??0}/><span> {progress?.done??0}/{progress?.total??session?.names.length??0} {progress&&status(progress.row.status)}</span></>:<progress/>}</div>}
  {finished&&<p role="status">{entries.filter(e=>e.status==="saved").length}/{entries.length} {sv?"bildkopior sparades":"image copies saved"}</p>}
  <footer className="op-actions">
   {(busy==="run"||busy==="preview")?<button className="btn secondary" disabled={cancelling} onClick={()=>void cancel()}>{cancelling?(sv?"Avbryter…":"Cancelling…"):(busy==="preview"?(sv?"Avbryt förhandsvisning":"Cancel preview"):(sv?"Avbryt batch":"Cancel batch"))}</button>:<button className="btn ghost" disabled={!!busy} onClick={finished?onDone:onClose}>{finished?(sv?"Klart":"Done"):(sv?"Stäng":"Close")}</button>}
   <button className="btn secondary" disabled={!!busy||!session||!valid} onClick={()=>void preview()}>{options.outputFormat==="preserve"?(sv?"Förhandsvisa mått":"Preview dimensions"):(sv?"Förhandsvisa mått och format":"Preview size and format")}</button>
   <button className="btn primary" disabled={!!busy||!session||!entries.some(e=>e.status==="ready")||finished} onClick={()=>void run()}>{sv?"Spara bildkopior":"Save image copies"}</button>
  </footer>
 </dialog>;
}
