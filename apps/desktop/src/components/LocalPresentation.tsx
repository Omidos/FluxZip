import {useCallback,useEffect,useLayoutEffect,useRef,useState,type RefObject} from "react";
import "./localPresentation.css";
export type PdfNavigation={move:(delta:number)=>void;edge:(end:boolean)=>void};
type Preview={kind:string;mimeType?:string;bytes?:number[]};
type Mode="pending"|"fullscreen"|"window";
type Session={key:string;element:HTMLDivElement;requested:boolean;entered:boolean};
const IMAGE_MIMES=new Set(["image/png","image/jpeg","image/webp"]);
const MAX_BYTES=4*1024*1024;
export function isLocalPresentationPayload(value:Preview|null,entry:string|undefined,native:boolean):boolean{
 if(!native||entry!=null||!value||!value.bytes||!Array.isArray(value.bytes)||value.bytes.length===0||value.bytes.length>MAX_BYTES)return false;
 const mime=value.mimeType??"";
 if(!(value.kind==="image"&&IMAGE_MIMES.has(mime)||value.kind==="pdf"&&mime==="application/pdf"))return false;
 return value.bytes.every(byte=>Number.isInteger(byte)&&byte>=0&&byte<=255);
}
function releaseOwned(element:HTMLElement){
 if(document.fullscreenElement===element&&typeof document.exitFullscreen==="function"){
  try{void Promise.resolve(document.exitFullscreen()).catch(()=>{});}catch{/* Window fallback/exit remains available. */}
 }
}
export function useLocalPresentation(key:string,eligible:boolean){
 const surface=useRef<HTMLDivElement>(null);
 const trigger=useRef<HTMLButtonElement>(null);
 const blackButton=useRef<HTMLButtonElement>(null);
 const navigation=useRef<PdfNavigation|null>(null);
 const session=useRef<Session|null>(null);
 // A late fullscreen result must not revive an exited or replaced file.
 const pending=useRef<Session|null>(null);
 const live=useRef(true);
 const restoreFocus=useRef(false);
 const startFocus=useRef(false);
 const [state,setState]=useState<{key:string;mode:Mode;black:boolean}|null>(null);
 const active=eligible&&state?.key===key;
 const mode=active?state!.mode:null;
 const black=active&&state!.black;
 const stop=useCallback(()=>{
  const previous=session.current;session.current=null;
  if(previous)releaseOwned(previous.element);
  if(live.current){restoreFocus.current=true;startFocus.current=false;setState(null);}
 },[]);
 useEffect(()=>{
  live.current=true;
  const changed=()=>{
   const value=session.current;
   if(!value||!value.requested)return;
   if(document.fullscreenElement===value.element){
    value.entered=true;
    if(live.current)setState(previous=>previous?.key===value.key?{...previous,mode:"fullscreen"}:previous);
   }else if(value.entered){stop();}
  };
  document.addEventListener("fullscreenchange",changed);
  return()=>{live.current=false;document.removeEventListener("fullscreenchange",changed);const previous=session.current;session.current=null;if(previous)releaseOwned(previous.element);};
 },[stop]);
 useEffect(()=>{
  if(session.current&&(!eligible||session.current.key!==key))stop();
 },[key,eligible,stop]);
 useLayoutEffect(()=>{
  // Focus the committed DOM, not a timer that can run before React remounts
  // the Present button or before the surface receives its tabIndex.
  if(active&&startFocus.current){startFocus.current=false;surface.current?.focus();}
  if(!active&&restoreFocus.current){restoreFocus.current=false;trigger.current?.focus();}
 },[state,active,key]);
 const start=()=>{
  const element=surface.current;
  if(!eligible||!element||session.current)return;
  const value:Session={key,element,requested:false,entered:false};
  session.current=value;startFocus.current=true;restoreFocus.current=false;
  setState({key,mode:"window",black:false});
  // Explicit click only. Never exit unrelated fullscreen.
  // A stopped fullscreen request may still be pending. Present locally in
  // the window meanwhile, without requesting fullscreen a second time.
  if(pending.current||document.fullscreenElement||typeof element.requestFullscreen!=="function")return;
  value.requested=true;pending.current=value;setState({key,mode:"pending",black:false});
  try{
   void Promise.resolve(element.requestFullscreen()).then(()=>{
    if(pending.current===value)pending.current=null;
    if(session.current!==value){releaseOwned(element);return;}
    value.entered=document.fullscreenElement===element;
    if(live.current)setState(previous=>previous?.key===key?{...previous,mode:value.entered?"fullscreen":"window"}:previous);
   }).catch(()=>{
    if(pending.current===value)pending.current=null;value.requested=false;
    if(session.current===value&&live.current)setState(previous=>previous?.key===key?{...previous,mode:"window"}:previous);
   });
  }catch{
   pending.current=null;value.requested=false;
   if(session.current===value)setState({key,mode:"window",black:false});
  }
 };
 const toggleBlack=()=>{
  if(!active)return;
  setState(previous=>previous?.key===key?{...previous,black:!previous.black}:previous);
  blackButton.current?.focus();
 };
 return {surface,trigger,blackButton,navigation,active,mode,black,start,stop,toggleBlack};
}
export function PresentationTools({sv,black,mode,blackButton,toggleBlack,stop,pdf}:{sv:boolean;black:boolean;mode:Mode|null;blackButton:RefObject<HTMLButtonElement>;toggleBlack:()=>void;stop:()=>void;pdf:boolean}){
 return <div className="flux-presentation-tools" role="group" aria-label={sv?"Presentationskontroller":"Presentation controls"}>
  {!black&&<p role="status">{mode==="fullscreen"?(sv?"Lokal helskärm":"Local fullscreen"):mode==="pending"?(sv?"Begär helskärm…":"Requesting fullscreen…"):(sv?"Fönsterläge (helskärm ej tillgänglig)":"Window-filling mode (fullscreen unavailable)")}{pdf&&(sv?" · ← → sidor":" · ← → pages")}</p>}
  <button ref={blackButton} type="button" className="btn small secondary" aria-pressed={black} onClick={toggleBlack}>{black?(sv?"Visa igen (B)":"Show again (B)"):(sv?"Svart skärm (B)":"Black screen (B)")}</button>
  <button type="button" className="btn small secondary" onClick={stop}>{sv?"Avsluta (Esc)":"Stop (Esc)"}</button>
 </div>;
}
