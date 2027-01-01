import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { FileText } from "lucide-react";

type Status = { kind:"idle" } | { kind:"working"; id:string; cancelPending:boolean; note:string } | { kind:"result"; message:string };
export function ImagePdfAction({sv}:{sv:boolean}){
  const [status,setStatus]=useState<Status>({kind:"idle"});
  const label=sv?"Bilder till PDF":"Images to PDF";
  const run=async()=>{
    if(status.kind!=="idle")return;
    const id=Array.from(crypto.getRandomValues(new Uint8Array(16)),b=>b.toString(16).padStart(2,"0")).join("");
    setStatus({kind:"working",id,cancelPending:false,note:sv?"Välj bilder och bekräfta sidordning i systemdialogen.":"Choose images and confirm page order in the native dialog."});
    try{
      const path=await invoke<string|null>("images_to_pdf_native",{requestId:id,sv});
      setStatus(path?{kind:"result",message:(sv?"Sparad ny PDF: ":"Saved new PDF: ")+path}: {kind:"idle"});
    }catch(error){setStatus({kind:"result",message:(sv?"Kunde inte slutföra: ":"Could not finish: ")+String(error)});}
  };
  const cancel=async()=>{
    if(status.kind!=="working"||status.cancelPending)return;
    const id=status.id;
    try{
      const accepted=await invoke<boolean>("cancel_image_pdf",{requestId:id});
      setStatus(previous=>previous.kind==="working"&&previous.id===id?{...previous,cancelPending:accepted,note:accepted?(sv?"Avbryter när pågående steg är klart. Stäng eventuell systemdialog.":"Cancelling after current step. Close any native dialog."):(sv?"Inte aktiv ännu; försök igen.":"Not active yet; try again.")}:previous);
    }catch(error){setStatus(previous=>previous.kind==="working"&&previous.id===id?{...previous,note:String(error)}:previous);}
  };
  return <>
    <button className="native-tool" title={label} aria-label={label} onClick={()=>void run()} disabled={status.kind!=="idle"}><FileText size={19}/></button>
    {status.kind!=="idle"&&<dialog className="file-dialog" aria-label={label} ref={node=>{if(node&&!node.open)node.showModal();}} onCancel={event=>{event.preventDefault();event.stopPropagation();if(status.kind==="result")setStatus({kind:"idle"});else void cancel();}}>
      <h2>{label}</h2>
      {status.kind==="working"?<>
        <p role="status">{status.note}</p><progress/>
        <button className="btn ghost" onClick={()=>void cancel()} disabled={status.cancelPending}>{sv?"Avbryt":"Cancel"}</button>
      </>:<>
        <p role="status" style={{overflowWrap:"anywhere"}}>{status.message}</p>
        <button className="btn primary" onClick={()=>setStatus({kind:"idle"})}>{sv?"Stäng":"Close"}</button>
      </>}
    </dialog>}
  </>;
}
