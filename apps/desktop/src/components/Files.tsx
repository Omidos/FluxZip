import { useCallback, useEffect, useRef, useState } from "react";
import { android, DEMO_INPUTS, DEMO_LISTING, getStorageAccess, isTauri, pickFolder, requestStorageAccess } from "../api";
import { formatBytes, isArchiveExtension } from "../format";
import type { InputSummary } from "../types";
import { Icon, type IconName } from "./Icon";
import { ArchiveFileActionDialog,type ArchiveFileAction } from "./ArchiveFileActionDialog";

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
export function Files({ sv, mode, fullFormats, initialPath, initialSelected, onDirectoryChange, close, add, open, extract, system }: {
  sv: boolean;
  mode: FileMode;
  fullFormats:boolean;
  initialPath?:string|null;
  initialSelected?:string[];
  onDirectoryChange?:(path:string)=>void;
  extract?:(path:string)=>void;
  close: () => void;
  add: (paths: string[]) => void;
  open: (path?: string) => void;
  system: (folder: boolean) => void;
}) {
  const [dirs,setDirs] = useState<[Directory|undefined,Directory|undefined]>([undefined,undefined]);
  const [selected,setSelected] = useState<string[]>(initialSelected??[]);
  const [fileAction,setFileAction]=useState<ArchiveFileAction|null>(null);
  const [search,setSearch] = useState<[string,string]>(["",""]);
  const [errors,setErrors] = useState<[string,string]>(["",""]);
  const [loading,setLoading] = useState<[boolean,boolean]>([false,false]);
  const [active,setActive] = useState<PaneId>(0);
  const [dual,setDual] = useState(false);
  const [grid,setGrid] = useState(false);
  const [placePaths,setPlacePaths] = useState<Record<string,string>>({});
  const [pathEntry,setPathEntry] = useState("");
  const [sort,setSort] = useState<Sort>("name");
  const [reverse,setReverse] = useState(false);
  const [allAccess,setAllAccess] = useState(false);
  const [context,setContext] = useState<string|null>(null);
  const [mobileMenu,setMobileMenu] = useState<"places"|"actions"|null>(null);
  const [showSearch,setShowSearch] = useState(false);
  const [showPath,setShowPath] = useState(false);
  const [selectMode,setSelectMode] = useState(mode==="compress");
  const pressTimer=useRef<ReturnType<typeof setTimeout>|null>(null);
  const longPressed=useRef(false);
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
      if(!android&&next.access&&(!path||["home","downloads","documents","pictures","desktop"].includes(path)))setPlacePaths(prev=>({...prev,[path||"downloads"]:next.path}));
      if(android)setAllAccess(next.allFilesAccess??false);
    } catch(e) {
      if(id===seq.current[pane]&&!String(e).startsWith("cancelled"))setAt(setErrors,pane,errorText(e));
    } finally {if(id===seq.current[pane])setAt(setLoading,pane,false);}
  },[]);
  useEffect(()=>{
    const el=dialog.current!;el.showModal();if(android)el.querySelector<HTMLElement>("h2")?.focus();void load(initialPath??null);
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
  const directoryCallback=useRef(onDirectoryChange);directoryCallback.current=onDirectoryChange;
  useEffect(()=>{if(dirs[0]?.access)directoryCallback.current?.(dirs[0].path);},[dirs[0]?.path,dirs[0]?.access]);
  const finishFileAction=async(path?:string)=>{const prev=fileAction?.file.path;setFileAction(null);setContext(null);if(prev)setSelected(current=>current.flatMap(p=>p===prev?(path?[path]:[]):[p]));await load(activeDir?.path??null,active);};
  const download=sv?"Hämtade filer":"Downloads";
  const setDualMode=()=>{
    if(dual){setDual(false);setActive(0);}
    else{setDual(true);void load("home",1);}
  };
  const navigate=(path:string|null)=>{setMobileMenu(null);setShowPath(false);setContext(null);void load(path,0);};
  const openSystemLocation=async()=>{setMobileMenu(null);try{if(android)await load("choose",active);else {const path=await pickFolder();if(path)void load(path,active);}}catch(e){setAt(setErrors,active,errorText(e));}};
  useEffect(()=>()=>{if(pressTimer.current)clearTimeout(pressTimer.current)},[]);
  const shortcuts= [
    ["home",sv?"Hem":"Home"],["downloads",download],["documents",sv?"Dokument":"Documents"],["pictures",sv?"Bilder":"Pictures"],...(!android?[["desktop",sv?"Skrivbord":"Desktop"]]:[])
  ];
  const fileGlyph = (e:InputSummary):{name:IconName;kind:string}=>{
    const ext=getType(e).toLowerCase();
    if(e.isDir)return {name:"folder",kind:"folder"};
    if(ext==="apk"||ext==="exe"||ext==="deb"||ext==="msi")return {name:"package",kind:"package"};
    if(isArchiveExtension(e.name))return {name:"fileArchive",kind:"archive"};
    if(/^(jpg|jpeg|png|gif|webp|svg|heic|avif)$/.test(ext))return{name:"fileImage",kind:"image"};
    if(/^(mp3|wav|flac|ogg|m4a|aac)$/.test(ext))return{name:"fileAudio",kind:"audio"};
    if(/^(mp4|mkv|mov|avi|webm)$/.test(ext))return{name:"fileVideo",kind:"video"};
    if(/^(xlsx?|csv|ods)$/.test(ext))return{name:"fileSpreadsheet",kind:"sheet"};
    if(/^(pdf|txt|md|docx?|rtf|json|html|xml)$/.test(ext))return{name:"fileText",kind:"document"};
    return{name:"file",kind:"other"};
  };
  function breadcrumbs(path:string):{label:string;path:string}[]{
    if(path==="storage")return [{label:sv?"Lagring":"Storage",path:"home"}];
    const parts=path.split("/").filter(Boolean);
    if(parts[0]==="tree")return parts.slice(2).map((part,i)=>({label:part,path:parts.slice(0,i+3).join("/")}));
    if(parts[0]==="storage"&&parts[1]==="emulated"&&parts[2]==="0")return [{label:sv?"Internminne":"Internal storage",path:"/storage/emulated/0"},...parts.slice(3).map((part,i)=>({label:part,path:"/"+parts.slice(0,i+4).join("/")}))];
    if(parts[0]==="storage"&&parts[1])return [{label:sv?"Extern lagring":"External storage",path:"/storage/"+parts[1]},...parts.slice(2).map((part,i)=>({label:part,path:"/"+parts.slice(0,i+3).join("/")}))];
    return [{label:parts.at(-1)||path|| (sv?"Lagring":"Storage"),path}];
  }
  const cancelPress=()=>{if(pressTimer.current){clearTimeout(pressTimer.current);pressTimer.current=null;}};
  const startPress=(path:string)=>{cancelPress();longPressed.current=false;if(mode==="browse")pressTimer.current=setTimeout(()=>{longPressed.current=true;setSelectMode(true);setSelected(prev=>prev.includes(path)?prev:[...prev,path]);},450);};
  const mobileRows=rows(0);
  const mobileDir=dirs[0];
  const archiveContext=mode==="browse"?mobileRows.find(e=>e.path===context&&!e.isDir&&archiveSupported(e.name,fullFormats)):undefined;
  const selecting=selectMode||selected.length>0;
  const canChooseCurrent=!!mobileDir?.access && !!mobileDir.path && mobileDir.path!=="storage";
  useEffect(()=>{
    const back=(event:Event)=>{if(!android)return;if(fileAction){event.preventDefault();setFileAction(null);}else if(context){event.preventDefault();setContext(null);}else if(mobileMenu){event.preventDefault();setMobileMenu(null);}else if(showPath){event.preventDefault();setShowPath(false);}else if(showSearch){event.preventDefault();setShowSearch(false);setAt(setSearch,0,"");}else if(mode==="browse"&&(selected.length||selectMode)){event.preventDefault();setSelected([]);setSelectMode(false);}else if(mobileDir?.access&&mobileDir.parent){event.preventDefault();void load(mobileDir.parent,0);}};
    window.addEventListener("fluxzip:fileBack",back);return()=>window.removeEventListener("fluxzip:fileBack",back);
  },[fileAction,context,mobileMenu,showPath,showSearch,selected.length,selectMode,mode,mobileDir,load]);
  const currentCounts=mobileDir?.entries.reduce((c,e)=>{c[e.isDir?0:1]++;return c},[0,0])??[0,0];
  const mobileTitle=mode==="browse"?(sv?"Mina filer":"My files"):mode==="compress"?(sv?"Välj filer":"Select files"):(sv?"Öppna arkiv":"Open archive");
  const detailDate=(value?:string|null)=>{if(!value)return "";const date=new Date(value);return Number.isNaN(date.getTime())?"":date.toLocaleDateString(sv?"sv-SE":"en-GB",{day:"numeric",month:"short",year:"numeric"})+" "+date.toLocaleTimeString(sv?"sv-SE":"en-GB",{hour:"2-digit",minute:"2-digit"});};
  if(android)return <dialog className="file-dialog file-browser mobile-file-browser" ref={dialog} onCancel={e=>{e.preventDefault();if(fileAction){setFileAction(null);return;}if(context){setContext(null);return;}if(mobileMenu){setMobileMenu(null);return;}if(showSearch){setShowSearch(false);setAt(setSearch,0,"");return;}close();}} aria-label={title}>
    <header className="mobile-file-header">
      <div className="mobile-file-toolbar">
        <button className="icon-btn" onClick={close} aria-label={sv?"Stäng":"Close"}><Icon name="arrowLeft" size={23}/></button>
        <div className="mobile-file-heading"><h2 tabIndex={-1}>{selected.length?`${selected.length} ${sv?"markerade":"selected"}`:mobileTitle}</h2><p>{mobileDir?.access?`${currentCounts[0]} ${sv?(currentCounts[0]===1?"mapp":"mappar"):(currentCounts[0]===1?"folder":"folders")} · ${currentCounts[1]} ${sv?(currentCounts[1]===1?"fil":"filer"):(currentCounts[1]===1?"file":"files")}`:sv?"Välj en lagringsplats":"Choose a location"}</p></div>
        <button className="icon-btn" aria-label={sv?"Sök":"Search"} aria-expanded={showSearch} onClick={()=>{setShowSearch(!showSearch);setMobileMenu(null);if(showSearch)setAt(setSearch,0,"");}}><Icon name="search" size={23}/></button>
        <button className="icon-btn" aria-label={sv?"Alternativ":"Options"} aria-expanded={mobileMenu==="actions"} onClick={()=>setMobileMenu(mobileMenu==="actions"?null:"actions")}><Icon name="more" size={23}/></button>
      </div>
      {mobileDir?.access&&<nav className="mobile-file-crumb" aria-label={sv?"Sökväg":"Path"}>
        <button className="icon-btn" aria-label={sv?"Lagringsplatser":"Locations"} onClick={()=>setMobileMenu(mobileMenu==="places"?null:"places")}><Icon name="menu" size={22}/></button>
        <div className="mobile-crumb-scroll">{breadcrumbs(mobileDir.path).map((crumb,i)=><span key={crumb.path}>{i>0&&<Icon name="chevronRight" size={16}/>}<button onClick={()=>navigate(crumb.path)}>{crumb.label}</button></span>)}</div>
        {mobileDir.parent&&<button className="icon-btn" onClick={()=>navigate(mobileDir.parent)} aria-label={sv?"Upp en nivå":"Up"}><Icon name="chevronUp" size={22}/></button>}
      </nav>}
      {showSearch&&<div className="mobile-search"><Icon name="search" size={18}/><input autoFocus type="search" className="text-input" value={search[0]} onChange={e=>setAt(setSearch,0,e.target.value)} aria-label={sv?"Sök här":"Search here"} placeholder={sv?"Sök efter fil…":"Search files…"}/><button className="icon-btn" onClick={()=>{setAt(setSearch,0,"");setShowSearch(false);}} aria-label={sv?"Stäng sökning":"Close search"}><Icon name="x"/></button></div>}
      {showPath&&<form className="mobile-search" onSubmit={e=>{e.preventDefault();if(pathEntry.trim()){navigate(pathEntry.trim());setPathEntry("");}}}><input autoFocus className="text-input" value={pathEntry} onChange={e=>setPathEntry(e.target.value)} aria-label={sv?"Ange sökväg":"Enter path"} placeholder={sv?"Ange sökväg…":"Enter path…"}/><button className="icon-btn" type="submit" disabled={!pathEntry.trim()} aria-label={sv?"Gå":"Go"}><Icon name="chevronRight"/></button></form>}
    </header>
    {mobileMenu&&<><button className="mobile-menu-backdrop" aria-label={sv?"Stäng alternativ":"Close options"} onClick={()=>setMobileMenu(null)}/><section className="mobile-file-menu" aria-label={mobileMenu==="places"?(sv?"Lagringsplatser":"Locations"):(sv?"Alternativ":"Options")}>
      <h3>{mobileMenu==="places"?(sv?"Lagringsplatser":"Locations"):(sv?"Alternativ":"Options")}</h3>
      {mobileMenu==="places"? <>{allAccess&&shortcuts.map(([id,label])=><button key={id} onClick={()=>navigate(id)}><Icon name={id==="downloads"?"download":id==="home"?"drive":"folder"} size={21}/>{label}</button>)}<button onClick={()=>void openSystemLocation()}><Icon name="folder" size={21}/>{sv?"Annan plats (systemväljare)":"Other location (system picker)"}</button></>:<>
        <button onClick={()=>setMobileMenu("places")}><Icon name="drive" size={21}/>{sv?"Lagringsplatser":"Locations"}</button>
        <button onClick={()=>{setMobileMenu(null);mode==="open"?open():system(false)}}><Icon name="file" size={21}/>{mode==="open"?(sv?"Systemväljare":"System picker"):(sv?"Välj filer (systemväljare)":"Select files (system picker)")}</button>
        {mode!=="open"&&<button onClick={()=>{setMobileMenu(null);system(true)}}><Icon name="folder" size={21}/>{sv?"Välj mapp (systemväljare)":"Select folder (system picker)"}</button>}
        {mode==="browse"&&<button onClick={()=>{setMobileMenu(null);open()}}><Icon name="archive" size={21}/>{sv?"Öppna arkiv":"Open archive"}</button>}
        {mode==="browse"&&<button onClick={()=>{setMobileMenu(null);setSelectMode(!selecting);if(selecting)setSelected([]);}}><Icon name="select" size={21}/>{selecting?(sv?"Avsluta markering":"Exit selection"):(sv?"Markera filer":"Select files")}</button>}
        {allAccess&&<button onClick={()=>{setMobileMenu(null);setShowPath(true)}}><Icon name="chevronRight" size={21}/>{sv?"Ange sökväg":"Enter path"}</button>}
        <button onClick={()=>{setGrid(!grid);setMobileMenu(null)}}><Icon name={grid?"list":"grid"} size={21}/>{grid?(sv?"Listvy":"List view"):(sv?"Rutnätsvy":"Grid view")}</button>
        <label className="mobile-sort"><Icon name="sort" size={21}/>{sv?"Sortera efter":"Sort by"}<select className="select-input" value={sort} onChange={e=>setSort(e.target.value as Sort)}><option value="name">{sv?"Namn":"Name"}</option><option value="size">{sv?"Storlek":"Size"}</option><option value="modified">{sv?"Ändrad":"Modified"}</option><option value="type">{sv?"Typ":"Type"}</option></select></label>
        <button onClick={()=>{setReverse(!reverse);setMobileMenu(null)}}><Icon name={reverse?"chevronUp":"chevronDown"}/>{sv?"Vänd sortering":"Reverse sort"}</button>
      </>}
    </section></>}
    {!allAccess&&!mobileDir?.access&&<div className="access-info mobile-access"><strong>{sv?"Filåtkomst":"File access"}</strong><p>{sv?"Tillåt åtkomst till alla filer för att kunna välja hela Download-mappen. Du kan också använda Androids systemväljare utan extra behörighet.":"Allow all-file access to select the entire Downloads folder. You can also use Android’s system picker without extra permission."}</p><button className="btn primary" onClick={()=>requestStorageAccess().catch(e=>setAt(setErrors,0,errorText(e)))}>{sv?"Öppna behörighetsinställning":"Open permission settings"}</button><button className="btn secondary" onClick={()=>void load("choose")}>{sv?"Bläddra i systemmapp":"Browse system folder"}</button></div>}
    {errors[0]&&<p role="alert" className="error-text mobile-file-error">{errors[0]}</p>}
    {loading[0]&&<progress aria-label={sv?"Läser mapp":"Reading directory"}/>}
    <div className={`mobile-files ${grid?"mobile-file-grid":""}`} key={mobileDir?.path}>
      {mobileDir?.access&&!mobileRows.length&&<p className="empty-inline">{sv?"Inga träffar":"No results"}</p>}
      {mobileDir?.access&&mobileRows.map(e=>{const label=e.path==="/storage/emulated/0"?(sv?"Internminne":"Internal storage"):e.name;const glyph=fileGlyph(e), checked=selected.includes(e.path), archive=!e.isDir&&archiveSupported(e.name,fullFormats)&&mode!=="compress",date=detailDate(e.modified);return <div key={e.path} className={`mobile-file-row ${checked?"selected":""}`}>
        <button className="mobile-file-entry" onPointerDown={()=>startPress(e.path)} onPointerUp={cancelPress} onPointerCancel={cancelPress} onPointerMove={cancelPress} onContextMenu={event=>{event.preventDefault();if(mode==="browse"){setSelectMode(true);setSelected(prev=>prev.includes(e.path)?prev:[...prev,e.path]);longPressed.current=true;}}} onClick={()=>{if(longPressed.current){longPressed.current=false;return;}if(e.isDir){navigate(e.path);return;}if(archive&&!selecting){open(e.path);return;}toggle(e.path);}}>
          <span className={`mobile-file-icon kind-${glyph.kind}`}><Icon name={glyph.name} size={23}/></span><span className="mobile-file-text"><span className="mobile-file-name" title={label}>{label}</span><span className="mobile-file-meta"><span>{e.isDir?(typeof e.childCount==="number"?`${e.childCount} ${sv?"objekt":"items"}`:sv?"Mapp":"Folder"):formatBytes(e.sizeBytes)}</span>{date&&<time dateTime={e.modified??undefined}>{date}</time>}</span></span>
        </button>
        {mode!=="open"&&(selecting?<label className="mobile-check"><input type="checkbox" checked={checked} onChange={()=>toggle(e.path)} aria-label={(sv?"Markera ":"Select ")+e.name}/></label>:<button className="icon-btn mobile-row-more" aria-label={(sv?"Åtgärder för ":"Actions for ")+e.name} aria-expanded={context===e.path} onClick={()=>setContext(context===e.path?null:e.path)}><Icon name="more" size={20}/></button>)}
        {context===e.path&&!archive&&<div className="mobile-entry-actions"><button className="btn small secondary" onClick={()=>{setContext(null);add([e.path]);}}><Icon name="archive"/>{sv?"Komprimera":"Compress"}</button><button className="btn small ghost" onClick={()=>{setSelectMode(true);toggle(e.path);setContext(null);}}><Icon name="select"/>{sv?"Markera":"Select"}</button></div>}


      </div>})}
    </div>
    {archiveContext&&(()=>{const e=archiveContext;return <dialog className="mobile-archive-sheet" ref={el=>{if(el&&!el.open)el.showModal();}} aria-label={sv?"Arkivåtgärder":"Archive actions"} onCancel={ev=>{ev.preventDefault();ev.stopPropagation();setContext(null);}} onClick={ev=>{if(ev.target===ev.currentTarget)setContext(null);}}><div className="md-sheet-heading"><Icon name="archive" size={24}/><strong>{e.name}</strong><button className="icon-btn" aria-label={sv?"Stäng åtgärder":"Close actions"} onClick={()=>setContext(null)}><Icon name="x" size={24}/></button></div>
         <button className="md-setting-row" onClick={()=>{setContext(null);open(e.path);}}><Icon name="archive" size={24}/>{sv?"Öppna arkiv":"Open archive"}</button>
         <button className="md-setting-row" onClick={()=>{setContext(null);(extract??open)(e.path);}}><Icon name="download" size={24}/>{sv?"Packa upp":"Extract"}</button>
         <button className="md-setting-row" onClick={()=>{setContext(null);setFileAction({kind:"rename",file:e});}}><Icon name="edit" size={24}/>{sv?"Byt namn":"Rename"}</button>
         <button className="md-setting-row" onClick={()=>{setContext(null);setSelectMode(true);toggle(e.path);}}><Icon name="select" size={24}/>{sv?"Markera":"Select"}</button>
         <button className="md-setting-row" onClick={()=>{setContext(null);add([e.path]);}}><Icon name="archive" size={24}/>{sv?"Komprimera":"Compress"}</button>
         <button className="md-setting-row danger" onClick={()=>{setContext(null);setFileAction({kind:"delete",file:e});}}><Icon name="trash" size={24}/>{sv?"Ta bort":"Delete"}</button></dialog>;})()}
    {fileAction&&<ArchiveFileActionDialog sv={sv} action={fileAction} onClose={()=>setFileAction(null)} onDone={finishFileAction}/>}
    {mode!=="open"&&(selected.length>0||mode==="compress")?<footer className="mobile-file-footer"><button className="btn ghost" onClick={()=>{setSelected([]);if(mode==="browse")setSelectMode(false);}}>{sv?"Rensa":"Clear"}{selected.length>0?` (${selected.length})`:""}</button><button className="btn primary" disabled={!selected.length&&!canChooseCurrent} onClick={()=>add(selected.length?selected:[mobileDir!.path])}><Icon name="archive" size={20}/>{selected.length?(mode==="browse"?(sv?"Komprimera":"Compress"):(sv?"Fortsätt":"Continue"))+` (${selected.length})`:(sv?"Välj den här mappen":"Choose this folder")}</button></footer>:mode==="browse"&&canChooseCurrent&&<div className="mobile-fab-dock"><button className="mobile-fab" aria-label={sv?"Komprimera den här mappen":"Compress this folder"} onClick={()=>add([mobileDir!.path])}><Icon name="plus" size={24}/></button></div>}
  </dialog>;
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
          const archive=!e.isDir&&archiveSupported(e.name,fullFormats)&&mode!=="compress",checked=selected.includes(e.path);
          return <div key={e.path} className={`file-item ${checked?"selected":""}`} onContextMenu={event=>{event.preventDefault();setContext(e.path);}}>
            <button type="button" className="file-entry" onClick={()=>e.isDir?void load(e.path,pane):archive?open(e.path):toggle(e.path)}>
              <span className={`desktop-file-glyph kind-${fileGlyph(e).kind}`}><Icon name={fileGlyph(e).name} size={grid?38:22}/></span>
              <span className="file-name">{e.name}<small>{e.isDir?(sv?"Mapp":"Folder"):[getType(e),formatBytes(e.sizeBytes)].filter(Boolean).join(" · ")}
                {e.modified&&<time dateTime={e.modified}>{new Date(e.modified).toLocaleDateString(sv?"sv-SE":"en-GB")}</time>}</small></span>
              {e.isDir&&!grid&&<Icon name="chevronRight"/>}
            </button>
            {mode!=="open"&&<label><input type="checkbox" checked={checked} onChange={()=>toggle(e.path)} aria-label={(sv?"Markera ":"Select ")+e.name}/></label>}
            {mode==="browse"&&<button className="icon-btn entry-menu" aria-label={(sv?"Åtgärder för ":"Actions for ")+e.name} title={sv?"Åtgärder":"Actions"} aria-expanded={context===e.path} onClick={()=>setContext(context===e.path?null:e.path)}><Icon name="chevronDown" size={16}/></button>}
            {mode==="browse"&&context===e.path&&<div className="entry-actions">
              <button className="btn small secondary" onClick={()=>add([e.path])}><Icon name="archive"/>{sv?"Komprimera":"Compress"}</button>
              {archive&&<><button className="btn small secondary" onClick={()=>open(e.path)}><Icon name="archive"/>{sv?"Öppna":"Open"}</button><button className="btn small secondary" onClick={()=> (extract??open)(e.path)}><Icon name="download"/>{sv?"Packa upp":"Extract"}</button><button className="btn small ghost" onClick={()=>setFileAction({kind:"rename",file:e})}><Icon name="edit"/>{sv?"Byt namn":"Rename"}</button><button className="btn small ghost danger" onClick={()=>setFileAction({kind:"delete",file:e})}><Icon name="trash"/>{sv?"Ta bort":"Delete"}</button></>}
            </div>}
          </div>;
        })}
      </div>}
    </section>;
  };
  return <dialog className={`file-dialog file-browser ${dual?"dual":""}`} ref={dialog} onCancel={e=>{e.preventDefault();if(fileAction)setFileAction(null);else close();}} aria-label={title}>
    {fileAction&&<ArchiveFileActionDialog sv={sv} action={fileAction} onClose={()=>setFileAction(null)} onDone={finishFileAction}/> }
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
    <div className="desktop-browser-frame">
    {(!android||allAccess)&&<nav className="browser-shortcuts desktop-places" aria-label={sv?"Snabbåtkomst":"Quick access"}>
      <small className="places-label">{sv?"Platser":"Places"}</small>{shortcuts.map(([id,label])=><button key={id} className="btn ghost small" aria-current={placePaths[id]&&activeDir?.path===placePaths[id]?"location":undefined} onClick={()=>void load(id,active)}><Icon name={id==="downloads"?"download":id==="home"?"home":id==="pictures"?"fileImage":id==="documents"?"fileText":"folder"}/>{label}</button>)}
      <button className="btn ghost small" onClick={async()=>{try{if(android)await load("choose",active);else {const path=await pickFolder();if(path)void load(path,active);}}catch(e){setAt(setErrors,active,errorText(e));}}}>{sv?"Annan plats":"Other location"}</button>
    </nav>}
    <div className="desktop-browser-content">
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
    </div>
    </div>
    {mode!=="open"&&<footer className="file-footer">
      {selected.length>0&&<button className="btn ghost small" onClick={()=>setSelected([])}>{sv?"Rensa":"Clear"} ({selected.length})</button>}
      <button className="btn primary" disabled={!selected.length&&(!activeDir?.access||!activeDir.path)} onClick={()=>add(selected.length?selected:[activeDir!.path])}>
        <Icon name="archive"/>{selected.length?(mode==="browse"?(sv?"Komprimera":"Compress"):(sv?"Lägg till":"Add"))+` (${selected.length})`:(sv?"Välj den här mappen":"Choose this folder")}
      </button>
    </footer>}
  </dialog>;
}
