import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import "./sqlite-preview.css";

type Cell = { kind: "null"|"integer"|"real"|"text"|"blob"; value:string; truncated:boolean };
type Page = { tables:string[]; selectedTable:string|null; columns:string[]; rows:Cell[][]; offset:number; pageSize:number; hasMore:boolean; tableLimitReached:boolean; columnsTruncated:boolean };
function cellText(cell:Cell,sv:boolean) {
  if(cell.kind==="null")return "NULL";
  if(cell.kind==="blob")return `BLOB · ${cell.value} ${sv?"byte":"bytes"}`;
  return cell.value+(cell.truncated?" …":"");
}
export function SqliteRows({page,sv}:{page:Page;sv:boolean}) {
  return page.columns.length?<div className="sqlite-preview-grid" tabIndex={0}><table><thead><tr><th scope="col">#</th>{page.columns.map((name,i)=><th scope="col" key={i}>{name}</th>)}</tr></thead><tbody>
    {page.rows.map((row,i)=><tr key={page.offset+i}><th scope="row">{page.offset+i+1}</th>{row.map((cell,j)=><td key={j} className={cell.kind==="null"||cell.kind==="blob"?"sqlite-muted":undefined}>{cellText(cell,sv)}</td>)}</tr>)}
  </tbody></table></div>:<p>{sv?"Ingen stödd tabell eller kolumn att visa.":"No supported table or column to display."}</p>;
}
export function SqlitePreview({bytes,sv}:{bytes:number[];sv:boolean}) {
  const [request,setRequest]=useState<{table:string|null;offset:number;retry:number}>({table:null,offset:0,retry:0});
  const [page,setPage]=useState<Page|null>(null);
  const [loading,setLoading]=useState(true);
  const [error,setError]=useState("");
  useEffect(()=>{
    let active=true;setLoading(true);setError("");
    void invoke<Page>("sqlite_preview_page",{bytes,table:request.table,offset:request.offset}).then(value=>{if(active)setPage(value);}).catch(e=>{if(active){setPage(null);setError(e instanceof Error?e.message:String(e));}}).finally(()=>{if(active)setLoading(false);});
    return()=>{active=false;};
  },[bytes,request]);
  const text=sv?"Skrivskyddad ögonblicksbild av den valda SQLite-filen. Inga SQL-kommandon från filen körs och inga databasskrivningar görs.":"Read-only snapshot of the selected SQLite file. No SQL statements from the file or database writes are performed.";
  const change=(table:string|null,offset:number)=>setRequest(old=>({table,offset,retry:old.retry+1}));
  return <section className="sqlite-preview" aria-label={sv?"SQLite-förhandsvisning":"SQLite preview"}>
    <div className="sqlite-preview-info">{text}<span>{sv?"Endast fristående exporter upp till 4 MiB. WAL-filer, vyer och virtuella tabeller förhandsvisas inte.":"Standalone exports up to 4 MiB only. WAL-mode files, views and virtual tables are not previewed."}</span></div>
    {page&&<div className="sqlite-preview-controls">
      <label>{sv?"Tabell":"Table"} <select value={page.selectedTable??""} disabled={loading||!page.tables.length} onChange={event=>change(event.target.value,0)}>
        {!page.tables.length&&<option value="">{sv?"Inga läsbara tabeller":"No readable tables"}</option>}
        {page.tables.map(name=><option key={name} value={name}>{name}</option>)}
      </select></label>
      <div className="sqlite-preview-pages">
        <button type="button" className="btn small secondary" disabled={loading||page.offset===0} onClick={()=>change(page.selectedTable,Math.max(0,page.offset-page.pageSize))}>{sv?"Föregående":"Previous"}</button>
        <span aria-live="polite">{page.rows.length?`${page.offset+1}–${page.offset+page.rows.length}`:(sv?"Inga rader":"No rows")}</span>
        <button type="button" className="btn small secondary" disabled={loading||!page.hasMore} onClick={()=>change(page.selectedTable,page.offset+page.pageSize)}>{sv?"Nästa":"Next"}</button>
      </div>
    </div>}
    {loading?<p role="status">{sv?"Läser ögonblicksbild…":"Reading snapshot…"}</p>:error?<div className="sqlite-preview-error" role="alert"><p>{error}</p><button className="btn small secondary" type="button" onClick={()=>change(request.table,request.offset)}>{sv?"Försök igen":"Retry"}</button></div>:page?<>
      {(page.tableLimitReached||page.columnsTruncated)&&<p className="sqlite-preview-notice">{sv?"Förhandsvisningen är begränsad. Vissa tabeller, virtuellt beräknade kolumner eller extra kolumner kan vara utelämnade.":"The preview is bounded. Some tables, virtual generated columns or extra columns may be omitted."}</p>}
      <SqliteRows page={page} sv={sv}/>
    </>:null}
  </section>;
}
