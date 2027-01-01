import {useMemo,useState} from "react";
import {parseJsonTree,type JsonNode} from "./json-tree";
import {TextSource} from "./TextSource";

function TreeNode({node,label,root=false,sv}:{node:JsonNode;label:string;root?:boolean;sv:boolean}){
 const branch=node.kind==="object"||node.kind==="array";
 if(branch){
  const count=node.children.length;
  return <details className="flux-json-branch" open={root?true:undefined}>
   <summary><bdi>{label}</bdi> <span className="flux-json-type">{node.kind==="object"?"{…}":"[…]"} · {count} {sv?"poster":"items"}</span></summary>
   <ul>{node.kind==="object"?node.children.map((entry,i)=><li key={i}><TreeNode sv={sv} label={JSON.stringify(entry.key)} node={entry.value}/></li>):node.children.map((entry,i)=><li key={i}><TreeNode sv={sv} label={String(i)} node={entry}/></li>)}</ul>
  </details>;
 }
 const scalar=node as Extract<JsonNode,{text:string}>;
 return <span className="flux-json-scalar"><bdi>{label}</bdi>: <code className={"flux-json-"+scalar.kind}><bdi>{scalar.kind==="string"?JSON.stringify(scalar.text):scalar.text}</bdi></code></span>;
}

export function JsonPreview({source,sv}:{source:string;sv:boolean}){
 const [raw,setRaw]=useState(false);
 const result=useMemo(()=>parseJsonTree(source),[source]);
 const showSource=raw||!result.ok;
 return <section className="flux-json-preview">
  <div className="flux-source-tools" role="group" aria-label={sv?"JSON-vy":"JSON view"}>
   <button type="button" className="btn small secondary" aria-pressed={!showSource} disabled={!result.ok} onClick={()=>setRaw(false)}>{sv?"Struktur":"Tree"}</button>
   <button type="button" className="btn small secondary" aria-pressed={showSource} onClick={()=>setRaw(true)}>{sv?"Källtext":"Source"}</button>
   {!result.ok&&<p role="status">{result.reason==="limit"?(sv?"Strukturen är för stor eller för djup. Visar källtext.":"Structure exceeds size or depth limits. Showing source."):(sv?"Ogiltig JSON. Visar källtext.":"Invalid JSON. Showing source.")}</p>}
  </div>
  {showSource?<TextSource source={source} sv={sv}/>:result.ok&&<div className="flux-json-tree" role="region" aria-label={sv?"JSON-struktur":"JSON structure"} tabIndex={0}><TreeNode node={result.root} root label={sv?"Rot":"Root"} sv={sv}/></div>}
 </section>;
}
