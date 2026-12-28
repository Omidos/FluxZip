/// <reference types="vite/client" />
import {useEffect,useRef,useState} from "react";
import {getDocument,GlobalWorkerOptions,type PDFDocumentProxy} from "pdfjs-dist/legacy/build/pdf.mjs";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.min.mjs?url";

GlobalWorkerOptions.workerSrc=workerUrl;
export function PdfPreview({bytes,sv}:{bytes:number[];sv:boolean}){
 const canvas=useRef<HTMLCanvasElement>(null);
 const [document,setDocument]=useState<PDFDocumentProxy|null>(null);
 const [page,setPage]=useState(1);
 const [error,setError]=useState("");
 useEffect(()=>{
   setDocument(null);setPage(1);setError("");
   const base=new URL("./pdf-assets/",window.location.href).href;
   const task=getDocument({data:new Uint8Array(bytes),cMapUrl:base+"cmaps/",cMapPacked:true,standardFontDataUrl:base+"standard_fonts/",iccUrl:base+"iccs/",wasmUrl:base+"wasm/",useWasm:false,enableXfa:false,useSystemFonts:false,maxImageSize:16_000_000,canvasMaxAreaInBytes:16_000_000,disableAutoFetch:true,disableStream:true,disableRange:true});
   let disposed=false;
   task.promise.then(doc=>{if(!disposed){if(doc.numPages>1000){setError(sv?"För många sidor för förhandsvisning.":"Too many pages to preview.");void task.destroy();}else setDocument(doc);}}).catch(e=>{if(!disposed)setError(String(e?.message??e));});
   return()=>{disposed=true;void task.destroy().catch(()=>{});};
 },[bytes,sv]);
 useEffect(()=>{
   if(!document||!canvas.current)return;
   let disposed=false;let render:ReturnType<Awaited<ReturnType<PDFDocumentProxy["getPage"]>>["render"]>|null=null;
   void document.getPage(page).then(p=>{
     if(disposed||!canvas.current)return;
     const raw=p.getViewport({scale:1});
     if(!Number.isFinite(raw.width)||!Number.isFinite(raw.height)||raw.width<=0||raw.height<=0)throw Error("Invalid PDF page size");
     const scale=Math.min(2,1200/raw.width,1500/raw.height);
     const viewport=p.getViewport({scale});
     const element=canvas.current;element.width=Math.max(1,Math.floor(viewport.width));element.height=Math.max(1,Math.floor(viewport.height));
     render=p.render({canvas:element,viewport});
     return render.promise;
   }).catch(e=>{if(!disposed)setError(String(e?.message??e));});
   return()=>{disposed=true;render?.cancel();};
 },[document,page]);
 return <div className="pdf-preview">{error?<p role="alert">{error}</p>:<><div className="pdf-pagination"><button className="btn small" disabled={!document||page<=1} onClick={()=>setPage(p=>p-1)}>{sv?"Föregående":"Previous"}</button><span>{page} / {document?.numPages??"…"}</span><button className="btn small" disabled={!document||page>=document.numPages} onClick={()=>setPage(p=>p+1)}>{sv?"Nästa":"Next"}</button></div><div className="pdf-canvas-wrap"><canvas ref={canvas} aria-label={sv?"PDF-sida":"PDF page"}/></div></>}</div>;
}
