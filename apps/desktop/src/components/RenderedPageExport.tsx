import { useEffect,useRef,useState,type RefObject } from "react";
import { invoke } from "@tauri-apps/api/core";
const MAX_PNG=8*1024*1024;
type Props={canvas:RefObject<HTMLCanvasElement|null>;ready:boolean;page:number;sv:boolean;onBusy:(busy:boolean)=>void};
export function RenderedPageExport({canvas,ready,page,sv,onBusy}:Props){
 const [busy,setBusy]=useState(false),[message,setMessage]=useState("");
 const live=useRef(false), current=useRef({ready,page});current.current={ready,page};
 useEffect(()=>{live.current=true;return()=>{live.current=false;onBusy(false)}},[onBusy]);
 const save=async()=>{
    if(!ready||busy||!canvas.current)return;
    const element=canvas.current,w=element.width,h=element.height,selected=page;
    if(!Number.isInteger(w)||!Number.isInteger(h)||w<1||h<1||w>1200||h>1500){setMessage(sv?"Sidans storlek stöds inte.":"Page dimensions are unsupported.");return;}
    setBusy(true);onBusy(true);setMessage("");
    try{
       const blob=await new Promise<Blob>((resolve,reject)=>element.toBlob(b=>b?resolve(b):reject(Error("Could not encode page")),"image/png"));
       if(blob.type!=="image/png"||blob.size<1||blob.size>MAX_PNG)throw Error("Rendered PNG exceeds byte limit");
       const data=new Uint8Array(await blob.arrayBuffer());
       // No IPC if the selected preview changed, closed, or is no longer ready.
       if(!live.current||!current.current.ready||current.current.page!==selected||canvas.current!==element)return;
       const target=await invoke<string|null>("save_rendered_page_png",data);
       if(live.current)setMessage(target?(sv?"Sparad ny PNG: ":"Saved new PNG: ")+target:(sv?"Ingen fil sparades.":"No file saved."));
    }catch(error){if(live.current)setMessage((sv?"Kunde inte spara: ":"Could not save: ")+String(error));}
    finally{if(live.current){setBusy(false);onBusy(false);}}
 };
 return <><button type="button" className="btn small secondary" disabled={!ready||busy} title={sv?"Spara endast den här redan renderade sidan i förhandsvisningens upplösning, inklusive visade annotationer. Inga interaktiva länkar eller handlingar exporteras.":"Save only this already rendered page at preview resolution, including displayed annotations. No interactive links or actions are exported."} onClick={()=>void save()}>{busy?(sv?"Sparar…":"Saving…"):(sv?"Spara synlig sida som PNG (inklusive visade annotationer)":"Save visible page as PNG (includes displayed annotations)")}</button>{message&&<span role="status" style={{overflowWrap:"anywhere"}}>{message}</span>}</>;
}
