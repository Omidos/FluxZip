import {lazy,Suspense,useEffect,useMemo,useRef,useState} from "react";
import {isLocalPresentationPayload,useLocalPresentation,PresentationTools} from "./LocalPresentation";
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
export type PreviewPayload={kind:"text"|"office_text"|"image"|"pdf"|"sqlite"|"audio"|"unsupported";name?:string;mimeType?:string;sizeBytes?:number;text?:string;bytes?:number[]};
function encode(bytes:number[]){let result="";for(let i=0;i<bytes.length;i+=0x8000)result+=String.fromCharCode(...bytes.slice(i,i+0x8000));return btoa(result);}
export function QuickLook({sv,path,entry,name,password,archiveSession,onArchiveInvalid,onClose,onNavigate}:{sv:boolean;path:string;entry?:string;name:string;password?:string;archiveSession?:string;onArchiveInvalid?:(session:string)=>void;onClose:()=>void;onNavigate?:(direction:number)=>void}){
 const ref=useRef<HTMLDialogElement>(null);
 const previewKey=JSON.stringify([path,entry,password,archiveSession,sv]);
 const archiveInvalid=useRef(onArchiveInvalid);archiveInvalid.current=onArchiveInvalid;
 const currentKey=useRef(previewKey);currentKey.current=previewKey;
 const [loaded,setLoaded]=useState<{key:string;value:PreviewPayload}|null>(null);
 const payload=loaded?.key===previewKey?loaded.value:null;
 const [error,setError]=useState("");
 const eligible=useMemo(()=>!error&&isLocalPresentationPayload(payload,entry,isTauri()),[payload,entry,error]);
 const presentation=useLocalPresentation(previewKey,eligible);
 useEffect(()=>{const dialog=ref.current!;dialog.showModal();dialog.focus();return()=>dialog.close();},[]);
 useEffect(()=>{let active=true;const requestId=previewRequestId();setLoaded(null);setError("");if(!isTauri()){setLoaded({key:previewKey,value:{kind:"text",text:sv?"Exempel på lokal förhandsvisning. Ingen extern fil läses.":"Local preview example. No external file is read."}});return;}
   void import("@tauri-apps/api/core").then(({invoke})=>{if(!active||currentKey.current!==previewKey)return;return invoke<PreviewPayload>("quick_look",{path,entry:entry??null,password:password||null,requestId,archiveSession:archiveSession??null});}).then(value=>{if(active&&value&&currentKey.current===previewKey)setLoaded({key:previewKey,value});}).catch(e=>{if(active&&currentKey.current===previewKey){if((e as {code?:string})?.code==="archive_changed"&&archiveSession){archiveInvalid.current?.(archiveSession);return;}setError((e as {message?:string})?.message??String(e));}});return()=>{active=false;void import("@tauri-apps/api/core").then(({invoke})=>invoke("cancel_preview",{requestId})).catch(()=>{});};
 },[path,entry,password,archiveSession,sv,previewKey]);
 const imageSrc=useMemo(()=>payload?.kind==="image"&&payload.bytes?`data:${payload.mimeType};base64,${encode(payload.bytes)}`:null,[payload]);
 const visual=imageSrc?<img src={imageSrc} alt={name}/>:payload?.kind==="pdf"&&payload.bytes?<Suspense fallback={<progress/>}><PdfPreview key={previewKey} bytes={payload.bytes} sv={sv} presenting={presentation.active} navigation={presentation.navigation} allowExport={isTauri()&&!entry&&!archiveSession&&/Linux|X11/i.test(navigator.userAgent)&&!/Android/i.test(navigator.userAgent)}/></Suspense>:null;
 return <dialog ref={ref} tabIndex={-1} className={"native-quick-look"+(presentation.active?" flux-presenting":"")} aria-label={presentation.active?(sv?"Lokal presentation":"Local presentation"):(sv?"Förhandsvisning":"Quick Look")} onCancel={e=>{e.preventDefault();e.stopPropagation();if(presentation.active)presentation.stop();else onClose();}} onKeyDown={e=>{
  if(presentation.active){
   e.stopPropagation();
   if(e.key==="Escape"){e.preventDefault();presentation.stop();return;}
   if(e.key.toLowerCase()==="b"&&!e.ctrlKey&&!e.metaKey&&!e.altKey&&!e.repeat){e.preventDefault();presentation.toggleBlack();return;}
   if(!presentation.black&&payload?.kind==="pdf"){
    if(["ArrowLeft","PageUp","ArrowRight","PageDown","Home","End"].includes(e.key)){
     e.preventDefault();
     if(e.key==="Home"||e.key==="End")presentation.navigation.current?.edge(e.key==="End");
     else presentation.navigation.current?.move(e.key==="ArrowLeft"||e.key==="PageUp"?-1:1);
    }
   }
   return; // Never navigate to an adjacent file in presentation mode.
  }
  if(e.target instanceof HTMLElement && e.target!==e.currentTarget && e.target.closest("button,select,input,textarea,summary,[contenteditable],[tabindex]"))return;
  if(e.key==="ArrowLeft")onNavigate?.(-1);else if(e.key==="ArrowRight")onNavigate?.(1);else if(e.key===" "){e.preventDefault();onClose();}
 }}>
  {!presentation.active&&<header className="native-toolbar"><strong title={name}>{name}</strong>{eligible&&<button ref={presentation.trigger} type="button" className="btn small secondary flux-present-button" onClick={presentation.start}>{sv?"Presentera":"Present"}</button>}<button className="native-tool" aria-label={sv?"Föregående fil":"Previous file"} onClick={()=>onNavigate?.(-1)}><Icon name="arrowLeft"/></button><button className="native-tool" aria-label={sv?"Nästa fil":"Next file"} onClick={()=>onNavigate?.(1)}><Icon name="chevronRight"/></button><button className="native-tool" aria-label={sv?"Stäng":"Close"} onClick={onClose}><Icon name="x"/></button></header>}
  {error?<p className="preview-error" role="alert">{error}</p>:!payload?<progress aria-label={sv?"Läser fil":"Reading file"}/>:payload.kind==="text"?(isMarkdownFile(payload.name??name)?<Suspense fallback={<progress/>}><MarkdownPreview key={JSON.stringify([path,entry])} source={payload.text??""} sv={sv}/></Suspense>:isJsonFile(payload.name??name)?<JsonPreview key={previewKey} source={payload.text??""} sv={sv}/>:<TextSource key={previewKey} source={payload.text??""} sv={sv}/>):payload.kind==="office_text"?<section className="flux-office-preview"><p className="flux-office-note">{(payload.name??name).toLowerCase().endsWith(".pptx")?(sv?"PPTX: text från former och tabellceller i slide1.xml, inte nödvändigtvis första synliga bilden. Ingen layout, anteckningar, media, länkar eller inbäddade objekt visas. Dold text kan förekomma. Inget körs.":"PPTX: shape and table text from slide1.xml, not necessarily the first visible slide. No layout, notes, media, links or embedded objects; hidden text may appear. Nothing is executed."):(payload.name??name).toLowerCase().endsWith(".xlsx")?(sv?"XLSX: cellvärden från sheet1.xml, inte nödvändigtvis första synliga bladet. Text och råvärden visas; formler beräknas aldrig, endast sparade resultat. Datumformat, diagram och länkar visas inte. Dolda celler kan förekomma.":"XLSX: cell values from sheet1.xml, not necessarily the first visible sheet. Text and raw values; formulas are never calculated, only cached results. Date formatting, charts and links are omitted; hidden cells may appear."):sv?"DOCX: text från huvuddel, inte Word-layout. Bilder, externa relationer, sidhuvuden och avancerad formatering visas inte; dolt innehåll kan förekomma. Inget körs.":"DOCX: main-part text, not Word layout. Images, external relationships, headers and advanced formatting are omitted; hidden content may appear. Nothing is executed."}</p><TextSource key={previewKey} source={payload.text??""} sv={sv}/></section>:visual&&eligible?<div key={previewKey} ref={presentation.surface} tabIndex={presentation.active?0:undefined} className={"flux-presentation-shell"+(presentation.black?" flux-blackout":"")} aria-label={presentation.active?(sv?"Valt dokument":"Selected document"):undefined}>
   <div className="flux-presentation-body" hidden={presentation.black} aria-hidden={presentation.black||undefined}>{visual}</div>
   {presentation.active&&<PresentationTools sv={sv} black={presentation.black} mode={presentation.mode} blackButton={presentation.blackButton} toggleBlack={presentation.toggleBlack} stop={presentation.stop} pdf={payload.kind==="pdf"}/>}
  </div>:visual?visual:payload.kind==="audio"&&payload.bytes?<Suspense fallback={<progress/>}><MediaPreview key={previewKey} mime={payload.mimeType} bytes={payload.bytes} sv={sv} name={name}/></Suspense>:payload.kind==="sqlite"&&payload.bytes?<Suspense fallback={<progress/>}><SqlitePreview key={JSON.stringify([path,entry])} bytes={payload.bytes} sv={sv}/></Suspense>:<p>{sv?"Den här filtypen kan inte förhandsvisas.":"This file type cannot be previewed."}</p>}
 </dialog>;
}
