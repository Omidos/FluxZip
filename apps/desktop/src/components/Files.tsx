import { useCallback, useEffect, useRef, useState } from "react";
import { android, DEMO_INPUTS, DEMO_LISTING, getStorageAccess, isTauri, pickFolder, requestStorageAccess } from "../api";
import { formatBytes, isArchiveExtension } from "../format";
import type { InputSummary } from "../types";
import { Icon } from "./Icon";

export type FileMode = "browse" | "compress" | "open";
interface Directory {
  path: string;
  parent: string | null;
  entries: InputSummary[];
  access: boolean;
  allFilesAccess?: boolean;
  api: number;
}
type Sort = "name" | "size" | "modified" | "type";
type PaneId = 0 | 1;
const demoArchive: InputSummary = {path: DEMO_LISTING.path,name:"backup_2026.zip",isDir:false,sizeBytes:DEMO_LISTING.total_compressed,fileCount:1};
const getType = (entry:InputSummary) => entry.isDir ? "" : entry.name.includes(".") ? entry.name.split(".").pop()!.toUpperCase() : "";
function archiveSupported(name:string,fullFormats:boolean) {
  return isArchiveExtension(name) && (fullFormats || /\.(zip|7z|tar\.zst|tzst)$/i.test(name));
}
function errorText(e:unknown) {
  return e && typeof e==="object" && "message" in e ? String(e.message) : String(e);
}
export function Files({ sv, mode, fullFormats, initialPath, close, add, open, system }: {
  sv: boolean;
  mode: FileMode;
  fullFormats:boolean;
  initialPath?:string|null;
  close: () => void;
  add: (paths: string[]) => void;
  open: (path?: string) => void;
  system: (folder: boolean) => void;
}) {
  const [dirs,setDirs] = useState<[Directory|undefined,Directory|undefined]>([undefined,undefined]);
  const [selected,setSelected] = useState<string[]>([]);
  const [search,setSearch] = useState<[string,string]>(["",""]);
  const [errors,setErrors] = useState<[string,string]>(["",""]);
  const [loading,setLoading] = useState<[boolean,boolean]>([false,false]);
  const [active,setActive] = useState<PaneId>(0);
  const [dual,setDual] = useState(false);
  const [grid,setGrid] = useState(false);
  const [pathEntry,setPathEntry] = useState("");
  const [sort,setSort] = useState<Sort>("name");
  const [reverse,setReverse] = useState(false);
  const [allAccess,setAllAccess] = useState(false);
  const [context,setContext] = useState<string|null>(null);
  const seq=useRef([0,0]);
  const dialog=useRef<HTMLDialogElement>(null);
  const setAt=<T,>(set:(u:(p:[T,T])=>[T,T])=>void,i:PaneId,value:T)=>set(p=>i===0?[value,p[1]]:[p[0],value]);
  const load=useCallback(async (path:string|null=null,pane:PaneId=0) => {
    const id=++seq.current[pane];
    setAt(setLoading,pane,true);setAt(setErrors,pane,"");
    try {
      let next:Directory;
      if (!isTauri()) {
        const current=path || "./demo";
        next={path:current,parent:current==="./demo"?null:"./demo",access:true,api:0,entries:current===DEMO_INPUTS[1].path
          ?[{path:current+"/kvitto.txt",name:"kvitto.txt",isDir:false,sizeBytes:245,fileCount:1}] : [...DEMO_INPUTS,demoArchive]};
      } else {
        const {invoke}=await import("@tauri-apps/api/core");
        next=await invoke<Directory>("browse_files",{path});
      }
      if(id!==seq.current[pane])return;
      setAt(setDirs,pane,next);setAt(setSearch,pane,"");
      if(android)setAllAccess(next.allFilesAccess??false);
    } catch(e) {
      if(id===seq.current[pane]&&!String(e).startsWith("cancelled"))setAt(setErrors,pane,errorText(e));
    } finally {if(id===seq.current[pane])setAt(setLoading,pane,false);}
  },[]);
  useEffect(()=>{
    const el=dialog.current!;el.showModal();void load(initialPath??null);
    return ()=>{el.close();};
  },[load,initialPath]);
  useEffect(()=>{
    if(!android)return;
    const onResume=async()=>{
      if(document.hidden)return;
      try {
        const now=await getStorageAccess();
        if(now!==allAccess) {
          setAllAccess(now);setSelected([]);
          await load(now?null:dirs[0]?.path?.startsWith("tree/")?dirs[0].path:null);
        }
      } catch(e){setAt(setErrors,0,errorText(e));}
    };
    let disposed=false;
    let off:(()=>void)|undefined;
    import("@tauri-apps/api/event").then(({listen,TauriEvent})=>listen(TauriEvent.WINDOW_RESUMED,()=>void onResume())).then(unlisten=>{
      if(disposed)unlisten();else off=unlisten;
    }).catch(()=>{});
    document.addEventListener("visibilitychange",onResume);
    window.addEventListener("focus",onResume);
    return()=>{disposed=true;off?.();document.removeEventListener("visibilitychange",onResume);window.removeEventListener("focus",onResume);};
  },[allAccess,dirs,load]);
  const toggle=(path:string)=>setSelected(prev=>prev.includes(path)?prev.filter(p=>p!==path):[...prev,path]);
  const rows=(pane:PaneId)=>{
    const entries=dirs[pane]?.entries.filter(e=>(mode!=="open"||e.isDir||archiveSupported(e.name,fullFormats))&&e.name.toLocaleLowerCase().includes(search[pane].toLocaleLowerCase()))??[];
    return entries.slice().sort((a,b)=>{
      if(a.isDir!==b.isDir)return a.isDir?-1:1;
      const order=sort==="size"?a.sizeBytes-b.sizeBytes:sort==="modified"?(a.modified??"").localeCompare(b.modified??""): sort==="type"?getType(a).localeCompare(getType(b)):a.name.localeCompare(b.name,undefined,{numeric:true});
      return (reverse?-1:1)*(order||a.name.localeCompare(b.name));
    });
  };
  const title=mode==="open"?(sv?"Öppna arkiv":"Open archive"):mode==="compress"?(sv?"Välj filer eller mapp":"Select files or folder"):(sv?"Filhanterare":"File manager");
  const activeDir=dirs[active];
  const download=sv?"Hämtade filer":"Downloads";
  const setDualMode=()=>{
    if(dual){setDual(false);setActive(0);}
    else{setDual(true);void load("home",1);}
  };
  const shortcuts= [
    ["home",sv?"Hem":"Home"],["downloads",download],["documents",sv?"Dokument":"Documents"],["pictures",sv?"Bilder":"Pictures"],...(!android?[["desktop",sv?"Skrivbord":"Desktop"]]:[])
  ];
  const renderPane=(pane:PaneId)=>{
    const d=dirs[pane],entries=rows(pane);
    return <section className={`browser-pane ${active===pane?"focused":""}`} key={pane} onFocus={()=>setActive(pane)} onClick={()=>setActive(pane)}>
      {d?.access && <>
        <div className="file-crumb">
          <button className="icon-btn" disabled={!d.parent} aria-label={sv?"Upp en nivå":"Up"} onClick={()=>void load(d.parent,pane)}><Icon name="arrowLeft"/></button>
          <strong title={d.path}>{d.path.startsWith("tree/")?(sv?"Vald mapp":"Selected folder"):d.path}</strong>
        </div>
        <input type="search" className="text-input" value={search[pane]} onChange={e=>setAt(setSearch,pane,e.target.value)} aria-label={sv?"Sök här":"Search here"} placeholder={sv?"Sök här":"Search here"}/>
      </>}
      {errors[pane]&&<p role="alert" className="error-text">{errors[pane]}</p>}
      {loading[pane]&&<progress aria-label={sv?"Läser mapp":"Reading directory"}/>}
      {d?.access&&<div className={`file-list ${grid?"file-grid":""}`} key={d.path}>
        {!entries.length&&<p className="empty-inline">{sv?"Inga träffar":"No results"}</p>}
        {entries.map(e=>{
          const archive=archiveSupported(e.name,fullFormats)&&mode!=="compress",checked=selected.includes(e.path);
          return <div key={e.path} className={`file-item ${checked?"selected":""}`} onContextMenu={event=>{event.preventDefault();setContext(e.path);}}>
            <button type="button" className="file-entry" onClick={()=>e.isDir?void load(e.path,pane):archive?open(e.path):toggle(e.path)}>
              <Icon name={e.isDir?"folder":archive?"archive":"file"} size={grid?30:22}/>
              <span className="file-name">{e.name}<small>{e.isDir?(sv?"Mapp":"Folder"):[getType(e),formatBytes(e.sizeBytes)].filter(Boolean).join(" · ")}
                {e.modified&&<time dateTime={e.modified}>{new Date(e.modified).toLocaleDateString(sv?"sv-SE":"en-GB")}</time>}</small></span>
              {e.isDir&&!grid&&<Icon name="chevronRight"/>}
            </button>
            {mode!=="open"&&<label><input type="checkbox" checked={checked} onChange={()=>toggle(e.path)} aria-label={(sv?"Markera ":"Select ")+e.name}/></label>}
            {mode==="browse"&&<button className="icon-btn entry-menu" aria-label={(sv?"Åtgärder för ":"Actions for ")+e.name} title={sv?"Åtgärder":"Actions"} aria-expanded={context===e.path} onClick={()=>setContext(context===e.path?null:e.path)}><Icon name="chevronDown" size={16}/></button>}
            {mode==="browse"&&context===e.path&&<div className="entry-actions">
              <button className="btn small secondary" onClick={()=>add([e.path])}><Icon name="archive"/>{sv?"Komprimera":"Compress"}</button>
              {archive&&<button className="btn small secondary" onClick={()=>open(e.path)}><Icon name="download"/>{sv?"Öppna / packa upp":"Open / extract"}</button>}
            </div>}
          </div>;
        })}
      </div>}
    </section>;
  };
  return <dialog className={`file-dialog file-browser ${dual?"dual":""}`} ref={dialog} onCancel={e=>{e.preventDefault();close();}} aria-label={title}>
    <div className="file-head"><h2>{title}</h2><button className="icon-btn" onClick={close} aria-label={sv?"Stäng":"Close"}><Icon name="x"/></button></div>
    <div className="file-shortcuts">
      <button className="btn secondary" onClick={()=>mode==="open"?open():system(false)}><Icon name="file"/>{mode==="open"?(sv?"Systemväljare":"System picker"):(sv?"Välj filer":"Select files")}</button>
      {mode!=="open"&&<button className="btn secondary" onClick={()=>system(true)}><Icon name="folder"/>{sv?"Välj mapp":"Select folder"}</button>}
      {mode==="browse"&&<button className="btn secondary" onClick={()=>open()}><Icon name="archive"/>{sv?"Öppna arkiv":"Open archive"}</button>}
    </div>
    {android&&!allAccess&&<div className="access-info">
      <strong>{sv?"Filåtkomst":"File access"}</strong>
      <p>{sv?"Du kan använda systemets filväljare utan extra behörighet. Tillåt åtkomst till alla filer om du vill bläddra i och välja hela Download samt andra lagringsplatser.":"Use the system picker without extra permission. Allow access to manage all files to browse and select the entire Downloads folder and other storage locations."}</p>
      <div className="file-shortcuts">
        <button className="btn primary" onClick={()=>requestStorageAccess().catch(e=>setAt(setErrors,0,errorText(e)))}>{sv?"Öppna behörighetsinställning":"Open permission settings"}</button>
        <button className="btn secondary" onClick={()=>void load("choose")}>{sv?"Bläddra i systemmapp":"Browse system folder"}</button>
      </div>
    </div>}
    {(!android||allAccess)&&<nav className="browser-shortcuts" aria-label={sv?"Snabbåtkomst":"Quick access"}>
      {shortcuts.map(([id,label])=><button key={id} className="btn ghost small" onClick={()=>void load(id,active)}><Icon name={id==="downloads"?"download":"folder"}/>{label}</button>)}
      <button className="btn ghost small" onClick={async()=>{try{if(android)await load("choose",active);else {const path=await pickFolder();if(path)void load(path,active);}}catch(e){setAt(setErrors,active,errorText(e));}}}>{sv?"Annan plats":"Other location"}</button>
    </nav>}
    {(!android||allAccess)&&<form className="path-entry" onSubmit={e=>{e.preventDefault();if(pathEntry.trim()){void load(pathEntry.trim(),active);setPathEntry("");}}}>
      <input className="text-input" value={pathEntry} onChange={e=>setPathEntry(e.target.value)} aria-label={sv?"Sökväg":"Path"} placeholder={sv?"Ange sökväg…":"Enter path…"}/>
      <button className="btn small secondary" type="submit" disabled={!pathEntry.trim()}>{sv?"Gå":"Go"}</button>
    </form>}
    {dirs.some(d=>d?.access)&&<div className="browser-tools">
      <label>{sv?"Sortera":"Sort"} <select className="select-input" value={sort} onChange={e=>setSort(e.target.value as Sort)}><option value="name">{sv?"Namn":"Name"}</option><option value="size">{sv?"Storlek":"Size"}</option><option value="modified">{sv?"Ändrad":"Modified"}</option><option value="type">{sv?"Typ":"Type"}</option></select></label>
      <button className="icon-btn" onClick={()=>setReverse(!reverse)} aria-label={sv?"Vänd sortering":"Reverse sort"} title={sv?"Vänd sortering":"Reverse sort"}><Icon name="chevronDown" style={{transform:reverse?"rotate(180deg)":undefined}}/></button>
      <button className="btn small secondary" aria-pressed={grid} onClick={()=>setGrid(!grid)}>{grid?(sv?"Lista":"List"):(sv?"Rutnät":"Grid")}</button>
      {!android&&mode==="browse"&&<button className="btn small secondary dual-toggle" aria-pressed={dual} onClick={setDualMode}>{sv?"Dubbelpanel":"Dual pane"}</button>}
    </div>}
    <div className="browser-panes">{renderPane(0)}{dual&&renderPane(1)}</div>
    {mode!=="open"&&<footer className="file-footer">
      {selected.length>0&&<button className="btn ghost small" onClick={()=>setSelected([])}>{sv?"Rensa":"Clear"} ({selected.length})</button>}
      <button className="btn primary" disabled={!selected.length&&(!activeDir?.access||!activeDir.path)} onClick={()=>add(selected.length?selected:[activeDir!.path])}>
        <Icon name="archive"/>{selected.length?(mode==="browse"?(sv?"Komprimera":"Compress"):(sv?"Lägg till":"Add"))+` (${selected.length})`:(sv?"Välj den här mappen":"Choose this folder")}
      </button>
    </footer>}
  </dialog>;
}
