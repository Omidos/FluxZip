import {useMemo,useState} from "react";
import {parseJsonTree,type JsonNode} from "./json-tree";
import {TextSource} from "./TextSource";
import {identifyDexieExport,DEXIE_PAGE_SIZE,type DexieExport} from "./dexie-export";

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

function IndexedDbExportView({database,sv}:{database:DexieExport;sv:boolean}){
 const [selected,setSelected]=useState(0);
 const [page,setPage]=useState(0);
 const store=database.stores[selected];
 const pages=Math.max(1,Math.ceil((store?.records.length??0)/DEXIE_PAGE_SIZE));
 const position=Math.min(page,pages-1);
 const first=position*DEXIE_PAGE_SIZE;
 const records=store?.records.slice(first,first+DEXIE_PAGE_SIZE)??[];
 return <div className="flux-indexeddb-view" role="region" aria-label={sv?"IndexedDB-export":"IndexedDB export"} tabIndex={0}>
  <h3>{sv?"IndexedDB-export":"IndexedDB export"} · Dexie v1</h3>
  <dl className="flux-indexeddb-metadata">
   <dt>{sv?"Databas":"Database"}</dt><dd><code>{JSON.stringify(database.name)}</code></dd>
   <dt>{sv?"Version":"Version"}</dt><dd><code>{database.version}</code></dd>
   <dt>{sv?"Objektlager":"Object stores"}</dt><dd>{database.stores.length}</dd>
  </dl>
  <p>{sv?"Skrivskyddad förhandsvisning av exportfilen. Ingen import, ingen webbläsardatabas. Kodade specialtyper visas som JSON.":"Read-only view of the export file. No import or browser database access. Encoded special types are shown as JSON."}</p>
  {!store?<p>{sv?"Exporten innehåller inga objektlager.":"The export contains no object stores."}</p>:<>
   <label className="flux-indexeddb-picker">{sv?"Objektlager":"Object store"}<select aria-label={sv?"Objektlager":"Object store"} value={selected} onChange={event=>{const index=Number(event.target.value);if(Number.isInteger(index)&&database.stores[index]){setSelected(index);setPage(0);}}}>{database.stores.map((entry,i)=><option key={i} value={i}>{JSON.stringify(entry.name)} ({entry.records.length})</option>)}</select></label>
   <dl className="flux-indexeddb-metadata">
    <dt>{sv?"Schema (text)":"Schema (text)"}</dt><dd><code>{JSON.stringify(store.schema)}</code></dd>
    <dt>{sv?"Nycklar":"Keys"}</dt><dd>{store.inbound?(sv?"I posten":"In record"):(sv?"Separata nycklar":"Separate keys")}</dd>
    <dt>{sv?"Poster i export":"Records in export"}</dt><dd>{store.records.length}</dd>
    <dt>{sv?"Deklarerat radantal":"Declared row count"}</dt><dd><code>{store.declaredRows}</code></dd>
   </dl>
   {store.declaredRows!==String(store.records.length)&&<p role="status">{sv?"Deklarerat radantal skiljer sig från de exporterade posterna. Exporten kan vara filtrerad.":"Declared row count differs from the exported records. The export may be filtered."}</p>}
   <div className="flux-indexeddb-pages" role="group" aria-label={sv?"Bläddra poster":"Browse records"}>
    <button className="btn small secondary" type="button" disabled={position===0} onClick={()=>setPage(position-1)}>{sv?"Föregående sida":"Previous page"}</button>
    <span role="status">{store.records.length?first+1:0}–{first+records.length} / {store.records.length}</span>
    <button className="btn small secondary" type="button" disabled={position>=pages-1} onClick={()=>setPage(position+1)}>{sv?"Nästa sida":"Next page"}</button>
   </div>
   {records.length?<ol className="flux-indexeddb-records" start={first+1}>{records.map((record,i)=><li key={first+i}>
    {!store.inbound&&record.kind==="array"&&record.children.length===2?<details open><summary>{sv?"Post":"Record"} {first+i+1}</summary><ul><li><TreeNode sv={sv} label={sv?"Nyckel":"Key"} node={record.children[0]}/></li><li><TreeNode sv={sv} label={sv?"Värde":"Value"} node={record.children[1]}/></li></ul></details>:<TreeNode root sv={sv} label={(store.inbound?(sv?"Post":"Record"):(sv?"Kodad post (nyckel ej tolkad)":"Encoded record (key not interpreted)"))+" "+(first+i+1)} node={record}/>}
   </li>)}</ol>:<p>{sv?"Inga exporterade poster.":"No exported records."}</p>}
  </>}
 </div>;
}

export function JsonPreview({source,sv}:{source:string;sv:boolean}){
 const [mode,setMode]=useState<"database"|"tree"|"source">("database");
 const result=useMemo(()=>parseJsonTree(source),[source]);
 const recognized=useMemo(()=>result.ok?identifyDexieExport(result.root):({kind:"unknown"} as const),[result]);
 const database=recognized.kind==="dexie"?recognized.database:null;
 const unavailableExport=recognized.kind==="invalid"||recognized.kind==="limit";
 const showSource=mode==="source"||!result.ok||(mode==="database"&&unavailableExport);
 const showDatabase=mode==="database"&&database!==null;
 return <section className="flux-json-preview">
  <div className="flux-source-tools" role="group" aria-label={sv?"JSON-vy":"JSON view"}>
   {database&&<button type="button" className="btn small secondary" aria-pressed={showDatabase} onClick={()=>setMode("database")}>{sv?"Databas":"Database"}</button>}
   <button type="button" className="btn small secondary" aria-pressed={!showSource&&!showDatabase} disabled={!result.ok} onClick={()=>setMode("tree")}>{sv?"Struktur":"Tree"}</button>
   <button type="button" className="btn small secondary" aria-pressed={showSource} onClick={()=>setMode("source")}>{sv?"Källtext":"Source"}</button>
   {!result.ok&&<p role="status">{result.reason==="limit"?(sv?"Strukturen är för stor eller för djup. Visar källtext.":"Structure exceeds size or depth limits. Showing source."):(sv?"Ogiltig JSON. Visar källtext.":"Invalid JSON. Showing source.")}</p>}
   {unavailableExport&&<p role="status">{recognized.kind==="limit"?(sv?"IndexedDB-exporten överskrider visningsgränserna.":"IndexedDB export exceeds preview limits."):(sv?"Dexie-exporten har ett okänt eller ogiltigt format.":"Dexie export has an unknown or invalid format.")}</p>}
  </div>
  {showSource?<TextSource source={source} sv={sv}/>:showDatabase&&database?<IndexedDbExportView database={database} sv={sv}/>:result.ok&&<div className="flux-json-tree" role="region" aria-label={sv?"JSON-struktur":"JSON structure"} tabIndex={0}><TreeNode node={result.root} root label={sv?"Rot":"Root"} sv={sv}/></div>}
 </section>;
}
