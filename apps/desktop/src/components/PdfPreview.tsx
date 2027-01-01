/// <reference types="vite/client" />
import {useEffect,useImperativeHandle,useRef,useState,type RefObject} from "react";
import {getDocument,GlobalWorkerOptions,AnnotationMode,type PDFDocumentProxy} from "pdfjs-dist/legacy/build/pdf.mjs";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.min.mjs?url";
import type {PdfNavigation} from "./LocalPresentation";
import {RenderedPageExport} from "./RenderedPageExport";

GlobalWorkerOptions.workerSrc=workerUrl;
export function PdfPreview({bytes,sv,presenting=false,navigation,allowExport=false}:{bytes:number[];sv:boolean;presenting?:boolean;navigation?:RefObject<PdfNavigation|null>;allowExport?:boolean}){
 const canvas=useRef<HTMLCanvasElement>(null);
 const [document,setDocument]=useState<PDFDocumentProxy|null>(null);
 const [page,setPage]=useState(1);
 const [exportBusy,setExportBusy]=useState(false);
 const [error,setError]=useState("");
 const [rendered,setRendered]=useState<{doc:PDFDocumentProxy;page:number;presenting:boolean}|null>(null);
 const ready=!!document&&rendered?.doc===document&&rendered.page===page&&rendered.presenting===presenting;
 const move=(delta:number)=>{if(document&&!exportBusy)setPage(p=>Math.max(1,Math.min(document.numPages,p+delta)));};
 useImperativeHandle(navigation??null,()=>({move,edge:(end:boolean)=>{if(document&&!exportBusy)setPage(end?document.numPages:1);}}),[document,exportBusy]);
 useEffect(()=>{
   setDocument(null);setPage(1);setError("");setRendered(null);
   const base=new URL("./pdf-assets/",window.location.href).href;
   const task=getDocument({data:new Uint8Array(bytes),cMapUrl:base+"cmaps/",cMapPacked:true,standardFontDataUrl:base+"standard_fonts/",iccUrl:base+"iccs/",wasmUrl:base+"wasm/",useWasm:false,enableXfa:false,useSystemFonts:false,maxImageSize:16_000_000,canvasMaxAreaInBytes:16_000_000,disableAutoFetch:true,disableStream:true,disableRange:true});
   let disposed=false;
   task.promise.then(doc=>{if(!disposed){if(doc.numPages>1000){setError(sv?"För många sidor för förhandsvisning.":"Too many pages to preview.");void task.destroy();}else setDocument(doc);}}).catch(e=>{if(!disposed)setError(String(e?.message??e));});
   return()=>{disposed=true;void task.destroy().catch(()=>{});};
 },[bytes,sv]);
 useEffect(()=>{
   if(!document||!canvas.current)return;
   setError("");setRendered(null);
   let disposed=false;let render:ReturnType<Awaited<ReturnType<PDFDocumentProxy["getPage"]>>["render"]>|null=null;
   void document.getPage(page).then(p=>{
     if(disposed||!canvas.current)return;
     const raw=p.getViewport({scale:1});
     if(!Number.isFinite(raw.width)||!Number.isFinite(raw.height)||raw.width<=0||raw.height<=0)throw Error("Invalid PDF page size");
     const scale=Math.min(2,1200/raw.width,1500/raw.height);
     const viewport=p.getViewport({scale});
     const element=canvas.current;element.width=Math.max(1,Math.floor(viewport.width));element.height=Math.max(1,Math.floor(viewport.height));
     // Selected static page only; no annotation appearances or form widgets
     // during presentation. No links, notes panel or script actions added.
     render=p.render({canvas:element,viewport,annotationMode:presenting?AnnotationMode.DISABLE:AnnotationMode.ENABLE});
     return render.promise.then(()=>{if(!disposed)setRendered({doc:document,page,presenting});});
   }).catch(e=>{if(!disposed)setError(String(e?.message??e));});
   return()=>{disposed=true;render?.cancel();};
 },[document,page,presenting]);
 return <div className="pdf-preview"><div className="pdf-pagination"><button className="btn small" disabled={!document||page<=1||exportBusy} onClick={()=>move(-1)}>{sv?"Föregående":"Previous"}</button><span role="status">{page} / {document?.numPages??"…"}</span><button className="btn small" disabled={!document||page>=document.numPages||exportBusy} onClick={()=>move(1)}>{sv?"Nästa":"Next"}</button>{allowExport&&!presenting&&<RenderedPageExport canvas={canvas} ready={ready} page={page} sv={sv} onBusy={setExportBusy}/>}</div>{error&&<p role="alert">{error}</p>}<div className="pdf-canvas-wrap"><canvas ref={canvas} aria-label={sv?"PDF-sida":"PDF page"} aria-hidden={!ready||undefined} style={{visibility:ready?"visible":"hidden"}}/>{!ready&&!error&&<progress aria-label={sv?"Läser PDF-sida":"Loading PDF page"}/>}</div></div>;
}
