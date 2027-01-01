import {lazy,Suspense,useEffect,useRef,useState} from "react";
const PdfPreview=lazy(()=>import("./PdfPreview").then(m=>({default:m.PdfPreview})));
const MediaPreview=lazy(()=>import("./MediaPreview").then(m=>({default:m.MediaPreview})));
const SqlitePreview=lazy(()=>import("./SqlitePreview").then(m=>({default:m.SqlitePreview})));
import {isTauri} from "../api";
import {Icon} from "./Icon";
import {isMarkdownFile} from "./markdown-file";
import {isJsonFile} from "./json-tree";
import {JsonPreview} from "./JsonPreview";
import {TextSource} from "./TextSource";
const MarkdownPreview=lazy(()=>import("./MarkdownPreview").then(m=>({default:m.MarkdownPreview})));
let previewSerial=0;
export function previewRequestId(){return Date.now()+"-"+(++previewSerial);}
export type PreviewPayload={kind:"text"|"image"|"pdf"|"sqlite"|"audio"|"unsupported";name?:string;mimeType?:string;sizeBytes?:number;text?:string;bytes?:number[]};
function encode(bytes:number[]){let result="";for(let i=0;i<bytes.length;i+=0x8000)result+=String.fromCharCode(...bytes.slice(i,i+0x8000));return btoa(result);}
export function QuickLook({sv,path,entry,name,password,onClose,onNavigate}:{sv:boolean;path:string;entry?:string;name:string;password?:string;onClose:()=>void;onNavigate?:(direction:number)=>void}){
 const ref=useRef<HTMLDialogElement>(null);
 const previewKey=JSON.stringify([path,entry,password,sv]);
 const currentKey=useRef(previewKey);currentKey.current=previewKey;
 const [loaded,setLoaded]=useState<{key:string;value:PreviewPayload}|null>(null);
 const payload=loaded?.key===previewKey?loaded.value:null;
 const [error,setError]=useState("");
 useEffect(()=>{const dialog=ref.current!;dialog.showModal();dialog.focus();return()=>dialog.close();},[]);
 useEffect(()=>{let active=true;const requestId=previewRequestId();setLoaded(null);setError("");if(!isTauri()){setLoaded({key:previewKey,value:{kind:"text",text:sv?"Exempel på lokal förhandsvisning. Ingen extern fil läses.":"Local preview example. No external file is read."}});return;}
   void import("@tauri-apps/api/core").then(({invoke})=>{if(!active||currentKey.current!==previewKey)return;return invoke<PreviewPayload>("quick_look",{path,entry:entry??null,password:password||null,requestId});}).then(value=>{if(active&&value&&currentKey.current===previewKey)setLoaded({key:previewKey,value});}).catch(e=>{if(active&&currentKey.current===previewKey)setError((e as {message?:string})?.message??String(e));});return()=>{active=false;void import("@tauri-apps/api/core").then(({invoke})=>invoke("cancel_preview",{requestId})).catch(()=>{});};
 },[path,entry,password,sv,previewKey]);
 return <dialog ref={ref} tabIndex={-1} className="native-quick-look" aria-label={sv?"Förhandsvisning":"Quick Look"} onCancel={e=>{e.preventDefault();e.stopPropagation();onClose();}} onKeyDown={e=>{if(e.target instanceof HTMLElement && e.target!==e.currentTarget && e.target.closest("button,select,input,textarea,summary,[contenteditable],[tabindex]"))return;if(e.key==="ArrowLeft")onNavigate?.(-1);else if(e.key==="ArrowRight")onNavigate?.(1);else if(e.key===" "){e.preventDefault();onClose();}}}>
  <header className="native-toolbar"><strong title={name}>{name}</strong><button className="native-tool" aria-label={sv?"Föregående fil":"Previous file"} onClick={()=>onNavigate?.(-1)}><Icon name="arrowLeft"/></button><button className="native-tool" aria-label={sv?"Nästa fil":"Next file"} onClick={()=>onNavigate?.(1)}><Icon name="chevronRight"/></button><button className="native-tool" aria-label={sv?"Stäng":"Close"} onClick={onClose}><Icon name="x"/></button></header>
  {error?<p className="preview-error" role="alert">{error}</p>:!payload?<progress aria-label={sv?"Läser fil":"Reading file"}/>:payload.kind==="text"?(isMarkdownFile(payload.name??name)?<Suspense fallback={<progress/>}><MarkdownPreview key={JSON.stringify([path,entry])} source={payload.text??""} sv={sv}/></Suspense>:isJsonFile(payload.name??name)?<JsonPreview key={previewKey} source={payload.text??""} sv={sv}/>:<TextSource key={previewKey} source={payload.text??""} sv={sv}/>):payload.kind==="image"&&payload.bytes?<img src={`data:${payload.mimeType};base64,${encode(payload.bytes)}`} alt={name}/>:payload.kind==="audio"&&payload.bytes?<Suspense fallback={<progress/>}><MediaPreview key={previewKey} mime={payload.mimeType} bytes={payload.bytes} sv={sv} name={name}/></Suspense>:payload.kind==="sqlite"&&payload.bytes?<Suspense fallback={<progress/>}><SqlitePreview key={JSON.stringify([path,entry])} bytes={payload.bytes} sv={sv}/></Suspense>:payload.kind==="pdf"&&payload.bytes?<Suspense fallback={<progress/>}><PdfPreview bytes={payload.bytes} sv={sv}/></Suspense>:<p>{sv?"Den här filtypen kan inte förhandsvisas.":"This file type cannot be previewed."}</p>}
 </dialog>;
}
