import "./fileActions.css";
import { CopyQueuePanel } from "./CopyQueuePanel";
import { DownloadReviewPanel } from "./DownloadReviewPanel";
import { DiskImageInspectorLauncher } from "./DiskImageInspector";
import { useCallback, useEffect, useRef, useState, type CSSProperties } from "react";
import { android, DEMO_INPUTS, DEMO_LISTING, getStorageAccess, isTauri, pickFolder, requestStorageAccess } from "../api";
import { formatBytes, isArchiveExtension } from "../format";
import type { InputSummary } from "../types";
import { Icon, type IconName } from "./Icon";
import { DesktopFileGlyph } from "./DesktopFileGlyph";
import { ArchiveBrowser } from "./ArchiveBrowser";
import { QuickLook } from "./QuickLook";
import { BatchRenameDialog } from "./BatchRenameDialog";
import { BatchResizeDialog, canResizeImage } from "./BatchResizeDialog";
import { ImagePdfAction } from "./ImagePdfAction";
import {ManageFileDialog,type ManageAction} from "./ManageFileDialog";
import { ChevronLeft, ChevronRight, PanelLeftClose, FolderPlus, FilePlus, RefreshCw, ArrowLeftRight } from "lucide-react";
import { ArchiveFileActionDialog,type ArchiveFileAction } from "./ArchiveFileActionDialog";

import { menuSelection, quickTarget } from "./fileActions";
import { QuickAccess } from "./QuickAccess";
import { VirtualFolderAccess } from "./VirtualFolderAccess";
import { validQuickLocations, withPinned, type QuickLocation } from "./quickLocations";
import { startCompress, startExtract, cancelOperation } from "../api";
import { FILE_LAYOUT_KEY, MAX_LAYOUT_TABS, readLayout, initialTabs, defaultPanePath, snapshotLayout, paneOrder, readGeometry, splitAt, sidebarLayout, paneColumns, PANE_MIN, PANE_MAX, type PaneColumns, type FileAppearance, type StartPreference } from "../startPreferences";
import { StartPreferenceSelect } from "./StartPreferenceSelect";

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
type BrowserTab={id:number;path:string|null};
const demoArchive: InputSummary = {path: DEMO_LISTING.path,name:"backup_2026.zip",isDir:false,sizeBytes:DEMO_LISTING.total_compressed,fileCount:1};
const getType = (entry:InputSummary) => entry.isDir ? "" : entry.name.includes(".") ? entry.name.split(".").pop()!.toUpperCase() : "";
function archiveSupported(name:string,fullFormats:boolean) {
  return isArchiveExtension(name) && (fullFormats || /\.(zip|7z|tar\.zst|tzst)$/i.test(name));
}
function errorText(e:unknown) {
  return e && typeof e==="object" && "message" in e ? String(e.message) : String(e);
}
export function Files({ sv, mode, downloadReviewAvailable=false, webdavReviewAvailable=false, fullFormats, initialPath, initialSelected, startPreference, onStartPreferenceChange, onDirectoryChange, close, add, open, extract, system }: {
  sv: boolean;
  mode: FileMode;
  downloadReviewAvailable?:boolean;
  webdavReviewAvailable?:boolean;
  fullFormats:boolean;
  initialPath?:string|null;
  initialSelected?:string[];
  startPreference?:StartPreference;
  onStartPreferenceChange?:(value:StartPreference)=>void;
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
  const linux = !android && !/Windows|Macintosh|Mac OS X/i.test(navigator.userAgent);
  const persistLayout=!android&&isTauri()&&mode==="browse";
  const [initialLayout]=useState(()=>{let saved:string|null=null;if(persistLayout)try{saved=localStorage.getItem(FILE_LAYOUT_KEY);}catch{/* optional */}return readLayout(saved,linux);});
  const [restored]=useState(()=>initialTabs(initialLayout,initialPath));
  const [geometry,setGeometry]=useState(initialLayout.geometry);
  const [viewportWidth,setViewportWidth]=useState(()=>window.innerWidth);
  const [columns,setColumns]=useState<[PaneColumns,PaneColumns]>(["name","name"]);
  const paneNodes=useRef<[HTMLElement|null,HTMLElement|null]>([null,null]);
  const paneRegion=useRef<HTMLDivElement>(null);
  const sidebarRegion=useRef<HTMLDivElement>(null);
  const resizing=useRef<{kind:"split"|"sidebar";pointer:number}|null>(null);
  const [active,setActive] = useState<PaneId>(restored.activePane);
  const [appearance,setAppearance]=useState<FileAppearance>(()=>{
    try {const value=localStorage.getItem("fluxzip-file-style");return value==="windows"||value==="macos"?value:"auto";}catch{return "auto";}
  });
  const [pinned,setPinned]=useState<string[]>(()=>{
    try{const saved:unknown=JSON.parse(localStorage.getItem("fluxzip-pinned")??"[]");
      if(Array.isArray(saved))return saved.filter((v):v is string=>typeof v==="string"&&v.length>0);
    }catch{}
    return [];
  });
  const [job,setJob]=useState<{target:string;percent:number}|null>(null);
  const busy=useRef(false);
  const [dual,setDual] = useState(initialLayout.dual);
  const rightPaneVisible=useRef(initialLayout.dual);
  const [grid,setGrid] = useState(initialLayout.grid);
  useEffect(()=>{
    if(android)return;
    const resize=()=>{setViewportWidth(window.innerWidth);if(window.innerWidth<=640)resizing.current=null;};
    window.addEventListener("resize",resize);return()=>window.removeEventListener("resize",resize);
  },[]);
  // Avoid CSS size-containment on the pane: the context menu is fixed to the
  // viewport, not to an independently established containing block.
  const measureColumns=useCallback(()=>{
    const next=paneNodes.current.map(node=>paneColumns(node?.getBoundingClientRect().width??0)) as [PaneColumns,PaneColumns];
    setColumns(old=>old[0]===next[0]&&old[1]===next[1]?old:next);
  },[]);
  useEffect(()=>{
    if(android)return;
    measureColumns();
    if(typeof ResizeObserver!=="undefined"){
      const observer=new ResizeObserver(measureColumns);for(const node of paneNodes.current)if(node)observer.observe(node);
      return()=>observer.disconnect();
    }
    // The initial modal may still be closed when this effect runs.
    const frame=window.requestAnimationFrame(measureColumns);
    window.addEventListener("resize",measureColumns);return()=>{window.cancelAnimationFrame(frame);window.removeEventListener("resize",measureColumns);};
  },[dual,measureColumns]);
  // Older WebViews without ResizeObserver still update on every layout change.
  useEffect(()=>{if(!android&&typeof ResizeObserver==="undefined")measureColumns();},[measureColumns,geometry.swapped,geometry.split,geometry.sidebar,appearance,viewportWidth]);
  const [desktopSearch,setDesktopSearch] = useState(false);
  const [desktopPath,setDesktopPath] = useState(false);
  const [tabs,setTabs]=useState<[BrowserTab[],BrowserTab[]]>(restored.tabs);
  const [activeTabs,setActiveTabs]=useState<[number,number]>(restored.activeTabs);
  const tabCounter=useRef(restored.counter);
  const activeTabRef=useRef<[number,number]>([...restored.activeTabs]);
  const tabHistory=useRef(new Map<number,{items:string[];pos:number}>());
  const [manage,setManage]=useState<ManageAction|null>(null);
  const [batch,setBatch]=useState<InputSummary[]|null>(null);
  const [imageResize,setImageResize]=useState<InputSummary[]|null>(null);
  const [mounted,setMounted]=useState<string[]>([]);
  const pendingMount=useRef<string|null>(null);
  const [sharing,setSharing]=useState(false);
  const [archiveBrowser,setArchiveBrowser]=useState<string|null>(null);
  const [quickLook,setQuickLook]=useState<{row:InputSummary;pane:PaneId}|null>(null);
  const [clipboard,setClipboard]=useState<{paths:string[];moving:boolean}|null>(null);
  const history=useRef<[string[],string[]]>([[],[]]);
  const historyPos=useRef<[number,number]>([-1,-1]);
  const skipHistory=useRef(false);
  const selectionAnchor=useRef<string|null>(null);
  const [quickLocations,setQuickLocations] = useState<QuickLocation[]>([]);
  const [quickLoading,setQuickLoading] = useState(false);
  const [quickReady,setQuickReady]=useState(false);
  const [quickMessage,setQuickMessage] = useState("");
  const pickingLocation=useRef(false);
  const [choosingLocation,setChoosingLocation]=useState(false);
  const [pathEntry,setPathEntry] = useState("");
  const [sort,setSort] = useState<Sort>("name");
  const [reverse,setReverse] = useState(false);
  const [allAccess,setAllAccess] = useState(false);
  const [context,setContext] = useState<string|null>(null);
  const [contextPoint,setContextPoint]=useState({x:0,y:0});
  const secondaryGesture=useRef(false);
  const contextTrigger=useRef<HTMLElement|null>(null);
  const [mobileMenu,setMobileMenu] = useState<"actions"|null>(null);
  const [showSearch,setShowSearch] = useState(false);
  const [showPath,setShowPath] = useState(false);
  const [selectMode,setSelectMode] = useState(mode==="compress");
  const pressTimer=useRef<ReturnType<typeof setTimeout>|null>(null);
  const longPressed=useRef(false);
  const seq=useRef([0,0]);
  const dialog=useRef<HTMLDialogElement>(null);
  const dismissContext=()=>{
    setContext(null);
    const origin=contextTrigger.current;contextTrigger.current=null;
    if(origin?.isConnected)origin.focus({preventScroll:true});
  };
  useEffect(()=>{
    // A real menu receives focus after opening. Its keyboard events must
    // never fall through to the file pane (e.g. Enter opens selected file).
    if(!android&&context)dialog.current?.querySelector<HTMLButtonElement>(".native-context button:not(:disabled)")?.focus({preventScroll:true});
  },[context,active]);
  const contextKey=(event:React.KeyboardEvent<HTMLDivElement>)=>{
    event.stopPropagation();
    const items=[...event.currentTarget.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")];
    const index=items.indexOf(document.activeElement as HTMLButtonElement);
    if(event.key==="Escape"){event.preventDefault();dismissContext();return}
    if(event.key==="Tab"){dismissContext();return}
    const next=event.key==="ArrowDown"?(index+1)%items.length:event.key==="ArrowUp"?(index<0?items.length-1:(index-1+items.length)%items.length):event.key==="Home"?0:event.key==="End"?items.length-1:null;
    if(next!==null){event.preventDefault();items[next]?.focus({preventScroll:true})}
    // Enter/Space intentionally keep native button activation as default.
  };
  const setAt=<T,>(set:(u:(p:[T,T])=>[T,T])=>void,i:PaneId,value:T)=>set(p=>i===0?[value,p[1]]:[p[0],value]);
  const load=useCallback(async (path:string|null=null,pane:PaneId=0) => {
    const id=++seq.current[pane];
    // Fail closed on navigation, even before a requested directory responds.
    if(!android){
      setAt(setDirs,pane,undefined);setContext(null);
      // A compression chooser intentionally retains explicitly selected paths
      // across folders; only the full browser clears its pane selection.
      if(mode==="browse"){setSelected([]);selectionAnchor.current=null;}
    }
    setAt(setLoading,pane,true);setAt(setErrors,pane,"");
    try {
      let next:Directory;
      if (!isTauri()) {
        const root= /Windows/i.test(navigator.userAgent)?"C:/Users/Example":/Mac OS X|Macintosh/i.test(navigator.userAgent)?"/Users/example":"/home/example";
        const alias:Record<string,string>={home:root,downloads:root+"/Downloads",documents:root+"/Documents",desktop:root+"/Desktop",pictures:root+"/Pictures",music:root+"/Music",videos:root+"/Videos"};
        const current=path?(alias[path]??path):alias.downloads;
        const samples:[string,number,boolean][]=[["Bilder",0,true],["Dokument",0,true],["Musik",0,true],["Resor",0,true],["example.zip",1048576,false],["installer.apk",12163482,false],["manual.pdf",375603,false],["movie.mp4",16462643,false],["music.mp3",283443,false],["notes.txt",8192,false],["photos.jpg",5557452,false],["readme.md",454,false]];
        const entries:InputSummary[]=current===alias.downloads?samples.map(([name,sizeBytes,isDir])=>({path:current+"/"+name,name,sizeBytes,isDir,fileCount:isDir?0:1,modified:"2026-12-27T12:00:00Z"})):current===root?Object.values(alias).filter(p=>p!==root).map(p=>({path:p,name:p.split("/").pop()!,sizeBytes:0,isDir:true,fileCount:0})):current===DEMO_INPUTS[1].path?[{path:current+"/kvitto.txt",name:"kvitto.txt",isDir:false,sizeBytes:245,fileCount:1}]:[...DEMO_INPUTS,demoArchive];
        next={path:current,parent:current===root?null:current.slice(0,current.lastIndexOf("/"))||"/",access:true,api:0,entries};
      } else {
        const {invoke}=await import("@tauri-apps/api/core");
        next=await invoke<Directory>("browse_files",{path});
      }
      if(id!==seq.current[pane])return;
      if(!android&&!next.access)throw new Error("Folder unavailable");
      setAt(setDirs,pane,next);setAt(setSearch,pane,"");
      if(!android)setTabs(old=>{const list=old[pane].map(t=>t.id===activeTabRef.current[pane]?{...t,path:next.path}:t);return pane===0?[list,old[1]]:[old[0],list];});
      if(!android&&!skipHistory.current&&history.current[pane][historyPos.current[pane]]!==next.path){history.current[pane]=history.current[pane].slice(0,historyPos.current[pane]+1).concat(next.path);historyPos.current[pane]++;}
      if(android)setAllAccess(next.allFilesAccess??false);
    } catch(e) {
      if(id===seq.current[pane]&&!String(e).startsWith("cancelled"))setAt(setErrors,pane,errorText(e));
    } finally {if(id===seq.current[pane])setAt(setLoading,pane,false);}
  },[mode]);
  useEffect(()=>{
    const el=dialog.current!;el.showModal();if(android)el.querySelector<HTMLElement>("h2")?.focus();
    const left=restored.tabs[0].find(tab=>tab.id===restored.activeTabs[0]);
    void load(initialPath??defaultPanePath(0,left),0);
    if(initialLayout.dual&&!android){
      const right=restored.tabs[1].find(tab=>tab.id===restored.activeTabs[1]);void load(defaultPanePath(1,right),1);
    }
    return ()=>{seq.current[0]++;seq.current[1]++;el.close();};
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
  useEffect(()=>{
    // A native shortcut is an existing OS-reported directory, never a guessed
    // path. Android may still browse a granted SAF tree using its system picker.
    if(!isTauri()||(android&&!allAccess)){setQuickLocations([]);setQuickLoading(false);setQuickMessage("");return;}
    let stopped=false;
    setQuickLoading(true);setQuickMessage("");setQuickReady(false);
    void import("@tauri-apps/api/core").then(({invoke})=>invoke<unknown>("list_quick_locations")).then(value=>{
      if(!stopped){setQuickLocations(validQuickLocations(value));setQuickReady(true);}
    }).catch(error=>{if(!stopped){setQuickLocations([]);setQuickMessage(errorText(error));}})
      .finally(()=>{if(!stopped)setQuickLoading(false);});
    return()=>{stopped=true};
  },[allAccess]);
  useEffect(()=>{
    if(!persistLayout||!quickReady)return;
    try{localStorage.setItem(FILE_LAYOUT_KEY,JSON.stringify(snapshotLayout(dual,grid,active,tabs,activeTabs,quickLocations,geometry)));}catch{/* optional */}
  },[persistLayout,quickReady,dual,grid,active,tabs,activeTabs,quickLocations,geometry]);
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
  const setDualMode=()=>{
    resizing.current=null;
    if(rightPaneVisible.current){
      // Closing a pane abandons its pending picker and any pending navigation.
      // Advance the sequence even if the same tab is reopened before a result.
      rightPaneVisible.current=false;seq.current[1]++;
      setAt(setLoading,1,false);setDual(false);setActive(0);
    }else{
      rightPaneVisible.current=true;setDual(true);
      const right=tabs[1].find(tab=>tab.id===activeTabs[1]);void load(defaultPanePath(1,right),1);
    }
  };
  const paneIsCurrent=(pane:PaneId,request:number,tab:number)=>
    (pane===0||rightPaneVisible.current)&&seq.current[pane]===request&&activeTabRef.current[pane]===tab;
  const navigate=(path:string|null)=>{setMobileMenu(null);setShowPath(false);setContext(null);void load(path,0);};
  const openSystemLocation=async(pane:PaneId=active)=>{
    if(pickingLocation.current||(pane===1&&!rightPaneVisible.current))return;
    setMobileMenu(null);
    pickingLocation.current=true;setChoosingLocation(true);
    // Do not navigate an abandoned tab or pane when a native picker returns late.
    const request=seq.current[pane];
    const tab=activeTabRef.current[pane];
    const current=()=>paneIsCurrent(pane,request,tab);
    try{
      if(android)await load("choose",pane);
      else{
        const path=await pickFolder();
        if(path&&current())await load(path,pane);
      }
    }catch(e){if(current())setAt(setErrors,pane,errorText(e));}
    finally{pickingLocation.current=false;setChoosingLocation(false);}
  };
  useEffect(()=>()=>{if(pressTimer.current)clearTimeout(pressTimer.current)},[]);
  // The browser-only static preview keeps its existing example aliases; native
  // clients never fall back to those aliases if the OS query fails.
  const places=isTauri()?quickLocations:["home","desktop","documents","downloads","music","pictures","videos"].map(id=>({id,path:id,aliases:[]}));
  const quickEntries=android?places:withPinned(places,pinned);
  const activeAliases=quickEntries.find(row=>row.path===activeDir?.path)?.aliases??[];
  const quickAccess=<QuickAccess sv={sv} locations={quickEntries} loading={quickLoading} message={quickMessage}
    activePath={isTauri()?activeDir?.path:undefined}
    onNavigate={path=>{setSelected([]);setContext(null);setMobileMenu(null);void load(path,active);}}
    onOther={isTauri()?()=>void openSystemLocation():undefined}/>;
  const fileGlyph = (e:InputSummary):{name:IconName;kind:string}=>{
    const ext=getType(e).toLowerCase();
    if(e.isDir)return {name:"folder",kind:"folder"};
    if(ext==="apk"||ext==="exe"||ext==="deb"||ext==="msi")return {name:"package",kind:"package"};
    if(isArchiveExtension(e.name))return {name:"fileArchive",kind:"archive"};
    if(/^(jpg|jpeg|png|gif|webp|svg|heic|avif)$/.test(ext))return{name:"fileImage",kind:"image"};
    if(/^(mp3|wav|flac|ogg|m4a|aac)$/.test(ext))return{name:"fileAudio",kind:"audio"};
    if(/^(mp4|mkv|mov|avi|webm)$/.test(ext))return{name:"fileVideo",kind:"video"};
    if(/^(xlsx?|csv|ods)$/.test(ext))return{name:"fileSpreadsheet",kind:"sheet"};
    if(ext==="pdf")return{name:"fileText",kind:"pdf"};
    if(/^(txt|md|docx?|rtf|json|html|xml)$/.test(ext))return{name:"fileText",kind:"document"};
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
  const shareAndroid=async(path:string)=>{
    if(sharing)return;
    setContext(null);setSharing(true);
    try{
      const {invoke}=await import("@tauri-apps/api/core");
      await invoke("share_file",{path});
    }catch(error){setAt(setErrors,0,errorText(error));}
    finally{setSharing(false);}
  };
  const isoAction=async(path:string,action:"mount"|"boot",pane:PaneId)=>{
    setContext(null);
    const request=seq.current[pane],tab=activeTabRef.current[pane];
    const current=()=>paneIsCurrent(pane,request,tab);
    if(!current())return;
    try{
      const {ask}=await import("@tauri-apps/plugin-dialog");
      const message=action==="boot"?(sv?"Starta en betrodd x86-ISO i QEMU med 2 GiB minne, utan nätverk eller hårddisk?":"Boot a trusted x86 ISO in QEMU with 2 GiB RAM, no network or disk?"):(sv?"Montera ISO-filen skrivskyddat i operativsystemet?":"Mount the ISO read-only in the operating system?");
      if(!await ask(message+"\n"+path,{title:"FluxFiles",kind:"warning"})||!current())return;
      const {invoke}=await import("@tauri-apps/api/core");
      if(!current())return;
      await invoke("iso_action",{path,action});
      // The OS owns mounted volumes. Do not start a picker for an abandoned pane.
      if(action==="mount"&&current())await openSystemLocation(pane);
    }catch(error){if(current())setAt(setErrors,pane,errorText(error));}
  };
  const archiveContext=mode==="browse"?mobileRows.find(e=>e.path===context&&!e.isDir&&archiveSupported(e.name,fullFormats)):undefined;
  const selecting=selectMode||selected.length>0;
  const canChooseCurrent=!!mobileDir?.access && !!mobileDir.path && mobileDir.path!=="storage";
  useEffect(()=>{
    const back=(event:Event)=>{if(!android||event.defaultPrevented)return;if(batch){event.preventDefault();setBatch(null);}else if(manage){event.preventDefault();setManage(null);}else if(quickLook){event.preventDefault();setQuickLook(null);}else if(archiveBrowser){event.preventDefault();setArchiveBrowser(null);}else if(fileAction){event.preventDefault();setFileAction(null);}else if(context){event.preventDefault();setContext(null);}else if(mobileMenu){event.preventDefault();setMobileMenu(null);}else if(showPath){event.preventDefault();setShowPath(false);}else if(showSearch){event.preventDefault();setShowSearch(false);setAt(setSearch,0,"");}else if(mode==="browse"&&(selected.length||selectMode)){event.preventDefault();setSelected([]);setSelectMode(false);}else if(mobileDir?.access&&mobileDir.parent){event.preventDefault();void load(mobileDir.parent,0);}};
    window.addEventListener("fluxzip:fileBack",back);return()=>window.removeEventListener("fluxzip:fileBack",back);
  },[batch,manage,quickLook,archiveBrowser,fileAction,context,mobileMenu,showPath,showSearch,selected.length,selectMode,mode,mobileDir,load]);
  const currentCounts=mobileDir?.entries.reduce((c,e)=>{c[e.isDir?0:1]++;return c},[0,0])??[0,0];
  const mobileTitle=mode==="browse"?(sv?"Mina filer":"My files"):mode==="compress"?(sv?"Välj filer":"Select files"):(sv?"Öppna arkiv":"Open archive");
  const detailDate=(value?:string|null)=>{if(!value)return "";const date=new Date(value);return Number.isNaN(date.getTime())?"":date.toLocaleDateString(sv?"sv-SE":"en-GB",{day:"numeric",month:"short",year:"numeric"})+" "+date.toLocaleTimeString(sv?"sv-SE":"en-GB",{hour:"2-digit",minute:"2-digit"});};
  if(android)return <dialog className="file-dialog file-browser mobile-file-browser" ref={dialog} onCancel={e=>{e.preventDefault();if(batch){setBatch(null);return;}if(manage){setManage(null);return;}if(quickLook){setQuickLook(null);return;}if(archiveBrowser){setArchiveBrowser(null);return;}if(fileAction){setFileAction(null);return;}if(context){setContext(null);return;}if(mobileMenu){setMobileMenu(null);return;}if(showSearch){setShowSearch(false);setAt(setSearch,0,"");return;}close();}} aria-label={title}>
    <header className="mobile-file-header">
      <div className="mobile-file-toolbar">
        <button className="icon-btn" onClick={close} aria-label={sv?"Stäng":"Close"}><Icon name="arrowLeft" size={23}/></button>
        <div className="mobile-file-heading"><h2 tabIndex={-1}>{selected.length?`${selected.length} ${sv?"markerade":"selected"}`:mobileTitle}</h2><p>{mobileDir?.access?`${currentCounts[0]} ${sv?(currentCounts[0]===1?"mapp":"mappar"):(currentCounts[0]===1?"folder":"folders")} · ${currentCounts[1]} ${sv?(currentCounts[1]===1?"fil":"filer"):(currentCounts[1]===1?"file":"files")}`:sv?"Välj en lagringsplats":"Choose a location"}</p></div>
        <button className="icon-btn" aria-label={sv?"Sök":"Search"} aria-expanded={showSearch} onClick={()=>{setShowSearch(!showSearch);setMobileMenu(null);if(showSearch)setAt(setSearch,0,"");}}><Icon name="search" size={23}/></button>
        <button className="icon-btn" aria-label={sv?"Alternativ":"Options"} aria-expanded={mobileMenu==="actions"} onClick={()=>setMobileMenu(mobileMenu==="actions"?null:"actions")}><Icon name="more" size={23}/></button>
      </div>
      <nav className="mobile-file-crumb" aria-label={sv?"Sökväg":"Path"}>
        {quickAccess}
        <div className="mobile-crumb-scroll">{mobileDir?.access&&breadcrumbs(mobileDir.path).map((crumb,i)=><span key={crumb.path}>{i>0&&<Icon name="chevronRight" size={16}/>}<button onClick={()=>navigate(crumb.path)}>{crumb.label}</button></span>)}</div>
        {mobileDir?.parent&&<button className="icon-btn" onClick={()=>navigate(mobileDir.parent)} aria-label={sv?"Upp en nivå":"Up"}><Icon name="chevronUp" size={22}/></button>}
      </nav>
      {showSearch&&<div className="mobile-search"><Icon name="search" size={18}/><input autoFocus type="search" className="text-input" value={search[0]} onChange={e=>setAt(setSearch,0,e.target.value)} aria-label={sv?"Sök här":"Search here"} placeholder={sv?"Sök efter fil…":"Search files…"}/><button className="icon-btn" onClick={()=>{setAt(setSearch,0,"");setShowSearch(false);}} aria-label={sv?"Stäng sökning":"Close search"}><Icon name="x"/></button></div>}
      {showPath&&<form className="mobile-search" onSubmit={e=>{e.preventDefault();if(pathEntry.trim()){navigate(pathEntry.trim());setPathEntry("");}}}><input autoFocus className="text-input" value={pathEntry} onChange={e=>setPathEntry(e.target.value)} aria-label={sv?"Ange sökväg":"Enter path"} placeholder={sv?"Ange sökväg…":"Enter path…"}/><button className="icon-btn" type="submit" disabled={!pathEntry.trim()} aria-label={sv?"Gå":"Go"}><Icon name="chevronRight"/></button></form>}
    </header>
    {mobileMenu&&<><button className="mobile-menu-backdrop" aria-label={sv?"Stäng alternativ":"Close options"} onClick={()=>setMobileMenu(null)}/><section className="mobile-file-menu" aria-label={sv?"Alternativ":"Options"}>
      <h3>{sv?"Alternativ":"Options"}</h3>
      <>
        <button onClick={()=>{setMobileMenu(null);mode==="open"?open():system(false)}}><Icon name="file" size={21}/>{mode==="open"?(sv?"Systemväljare":"System picker"):(sv?"Välj filer (systemväljare)":"Select files (system picker)")}</button>
        {mode!=="open"&&<button onClick={()=>{setMobileMenu(null);system(true)}}><Icon name="folder" size={21}/>{sv?"Välj mapp (systemväljare)":"Select folder (system picker)"}</button>}
        {mode==="browse"&&startPreference&&onStartPreferenceChange&&<StartPreferenceSelect sv={sv} value={startPreference} onChange={onStartPreferenceChange}/>}
        {mode==="browse"&&<button onClick={()=>{setMobileMenu(null);open()}}><Icon name="archive" size={21}/>{sv?"Öppna arkiv":"Open archive"}</button>}
        {mode==="browse"&&canChooseCurrent&&<><button onClick={()=>{setMobileMenu(null);setManage({kind:"create_folder",path:mobileDir!.path});}}><Icon name="folder" size={21}/>{sv?"Ny mapp":"New folder"}</button><button onClick={()=>{setMobileMenu(null);setManage({kind:"create_file",path:mobileDir!.path});}}><Icon name="file" size={21}/>{sv?"Ny fil":"New file"}</button>{clipboard&&<button onClick={()=>{setMobileMenu(null);setManage({kind:clipboard.moving?"move":"copy",path:clipboard.paths[0],paths:clipboard.paths,destination:mobileDir!.path});}}><Icon name="download" size={21}/>{sv?"Klistra in":"Paste"}</button>}</>}
        {mode==="browse"&&selected.length>1&&!selected.some(p=>p.startsWith("tree/"))&&<button onClick={()=>{setMobileMenu(null);setBatch(mobileRows.filter(r=>selected.includes(r.path)));}}><Icon name="edit" size={21}/>{sv?"Byt namn på flera":"Batch rename"}</button>}
        {mode==="browse"&&selected.length>0&&<><button onClick={()=>{setClipboard({paths:selected,moving:false});setSelected([]);setSelectMode(false);setMobileMenu(null);}}><Icon name="file" size={21}/>{sv?"Kopiera":"Copy"}</button><button onClick={()=>{setClipboard({paths:selected,moving:true});setSelected([]);setSelectMode(false);setMobileMenu(null);}}><Icon name="edit" size={21}/>{sv?"Klipp ut":"Cut"}</button><button onClick={()=>{setMobileMenu(null);setManage({kind:"delete",path:selected[0],paths:selected});}}><Icon name="trash" size={21}/>{sv?"Ta bort":"Delete"}</button></>}

        {mode==="browse"&&<button onClick={()=>{setMobileMenu(null);setSelectMode(!selecting);if(selecting)setSelected([]);}}><Icon name="select" size={21}/>{selecting?(sv?"Avsluta markering":"Exit selection"):(sv?"Markera filer":"Select files")}</button>}
        {allAccess&&<button onClick={()=>{setMobileMenu(null);setShowPath(true)}}><Icon name="chevronRight" size={21}/>{sv?"Ange sökväg":"Enter path"}</button>}
        <button onClick={()=>{setGrid(!grid);setMobileMenu(null)}}><Icon name={grid?"list":"grid"} size={21}/>{grid?(sv?"Listvy":"List view"):(sv?"Rutnätsvy":"Grid view")}</button>
        <label className="mobile-sort"><Icon name="sort" size={21}/>{sv?"Sortera efter":"Sort by"}<select className="select-input" value={sort} onChange={e=>setSort(e.target.value as Sort)}><option value="name">{sv?"Namn":"Name"}</option><option value="size">{sv?"Storlek":"Size"}</option><option value="modified">{sv?"Ändrad":"Modified"}</option><option value="type">{sv?"Typ":"Type"}</option></select></label>
        <button onClick={()=>{setReverse(!reverse);setMobileMenu(null)}}><Icon name={reverse?"chevronUp":"chevronDown"}/>{sv?"Vänd sortering":"Reverse sort"}</button>
      </>
    </section></>}
    {!allAccess&&!mobileDir?.access&&<div className="access-info mobile-access"><strong>{sv?"Filåtkomst":"File access"}</strong><p>{sv?"Tillåt åtkomst till alla filer för att kunna välja hela Download-mappen. Du kan också använda Androids systemväljare utan extra behörighet.":"Allow all-file access to select the entire Downloads folder. You can also use Android’s system picker without extra permission."}</p><button className="btn primary" onClick={()=>requestStorageAccess().catch(e=>setAt(setErrors,0,errorText(e)))}>{sv?"Öppna behörighetsinställning":"Open permission settings"}</button><button className="btn secondary" onClick={()=>void load("choose")}>{sv?"Bläddra i systemmapp":"Browse system folder"}</button></div>}
    {sharing&&<progress aria-label={sv?"Förbereder delning":"Preparing to share"}/>}
    {errors[0]&&<p role="alert" className="error-text mobile-file-error">{errors[0]}</p>}
    {loading[0]&&<progress aria-label={sv?"Läser mapp":"Reading directory"}/>}
    <div className={`mobile-files ${grid?"mobile-file-grid":""}`} key={mobileDir?.path}>
      {mobileDir?.access&&!mobileRows.length&&<p className="empty-inline">{sv?"Inga träffar":"No results"}</p>}
      {mobileDir?.access&&mobileRows.map(e=>{const label=e.path==="/storage/emulated/0"?(sv?"Internminne":"Internal storage"):e.name;const glyph=fileGlyph(e), checked=selected.includes(e.path), archive=!e.isDir&&archiveSupported(e.name,fullFormats)&&mode!=="compress",date=detailDate(e.modified);return <div key={e.path} className={`mobile-file-row ${checked?"selected":""}`}>
        <button className="mobile-file-entry" onPointerDown={()=>startPress(e.path)} onPointerUp={cancelPress} onPointerCancel={cancelPress} onPointerMove={cancelPress} onContextMenu={event=>{event.preventDefault();if(mode==="browse"){setSelectMode(true);setSelected(prev=>prev.includes(e.path)?prev:[...prev,e.path]);longPressed.current=true;}}} onClick={()=>{if(longPressed.current){longPressed.current=false;return;}if(e.isDir){navigate(e.path);return;}if(archive&&!selecting){if(mode==="browse"&&!e.path.startsWith("tree/"))setArchiveBrowser(e.path);else open(e.path);return;}toggle(e.path);}}>
          <span className={`mobile-file-icon kind-${glyph.kind}`}><Icon name={glyph.name} size={23}/></span><span className="mobile-file-text"><span className="mobile-file-name" title={label}>{label}</span><span className="mobile-file-meta"><span>{e.isDir?(typeof e.childCount==="number"?`${e.childCount} ${sv?"objekt":"items"}`:sv?"Mapp":"Folder"):formatBytes(e.sizeBytes)}</span>{date&&<time dateTime={e.modified??undefined}>{date}</time>}</span></span>
        </button>
        {mode!=="open"&&(selecting?<label className="mobile-check"><input type="checkbox" checked={checked} onChange={()=>toggle(e.path)} aria-label={(sv?"Markera ":"Select ")+e.name}/></label>:<button className="icon-btn mobile-row-more" aria-label={(sv?"Åtgärder för ":"Actions for ")+e.name} aria-expanded={context===e.path} onClick={()=>setContext(context===e.path?null:e.path)}><Icon name="more" size={20}/></button>)}
        {context===e.path&&!archive&&<div className="mobile-entry-actions">{!e.isDir&&isTauri()&&<button className="btn small secondary" disabled={sharing} onClick={()=>void shareAndroid(e.path)}>{sv?"Dela…":"Share…"}</button>}<button className="btn small secondary" onClick={()=>{setContext(null);add([e.path]);}}><Icon name="archive"/>{sv?"Komprimera":"Compress"}</button><button className="btn small ghost" onClick={()=>{setSelectMode(true);toggle(e.path);setContext(null);}}><Icon name="select"/>{sv?"Markera":"Select"}</button>{!e.isDir&&<button className="btn small ghost" onClick={()=>{setContext(null);setQuickLook({row:e,pane:0});}}>{sv?"Förhandsvisa":"Preview"}</button>}<button className="btn small ghost" onClick={()=>{setContext(null);setClipboard({paths:[e.path],moving:false});}}>{sv?"Kopiera":"Copy"}</button><button className="btn small ghost" onClick={()=>{setContext(null);setClipboard({paths:[e.path],moving:true});}}>{sv?"Klipp ut":"Cut"}</button><button className="btn small ghost" onClick={()=>{setContext(null);setManage({kind:"rename",path:e.path,name:e.name});}}>{sv?"Byt namn":"Rename"}</button><button className="btn small ghost danger" onClick={()=>{setContext(null);setManage({kind:"delete",path:e.path});}}>{sv?"Ta bort":"Delete"}</button></div>}


      </div>})}
    </div>
    {archiveContext&&(()=>{const e=archiveContext;return <dialog className="mobile-archive-sheet" ref={el=>{if(el&&!el.open)el.showModal();}} aria-label={sv?"Arkivåtgärder":"Archive actions"} onCancel={ev=>{ev.preventDefault();ev.stopPropagation();setContext(null);}} onClick={ev=>{if(ev.target===ev.currentTarget)setContext(null);}}><div className="md-sheet-heading"><Icon name="archive" size={24}/><strong>{e.name}</strong><button className="icon-btn" aria-label={sv?"Stäng åtgärder":"Close actions"} onClick={()=>setContext(null)}><Icon name="x" size={24}/></button></div>
         {isTauri()&&<button className="md-setting-row" disabled={sharing} onClick={()=>void shareAndroid(e.path)}>{sv?"Dela…":"Share…"}</button>}
         <button className="md-setting-row" onClick={()=>{setContext(null);if(!e.path.startsWith("tree/"))setArchiveBrowser(e.path);else open(e.path);}}><Icon name="archive" size={24}/>{sv?"Öppna arkiv":"Open archive"}</button>
         <button className="md-setting-row" onClick={()=>{setContext(null);setClipboard({paths:[e.path],moving:false});}}><Icon name="file" size={24}/>{sv?"Kopiera":"Copy"}</button>
         <button className="md-setting-row" onClick={()=>{setContext(null);setClipboard({paths:[e.path],moving:true});}}><Icon name="edit" size={24}/>{sv?"Klipp ut":"Cut"}</button>
         <button className="md-setting-row" onClick={()=>{setContext(null);(extract??open)(e.path);}}><Icon name="download" size={24}/>{sv?"Packa upp":"Extract"}</button>
         <button className="md-setting-row" onClick={()=>{setContext(null);setFileAction({kind:"rename",file:e});}}><Icon name="edit" size={24}/>{sv?"Byt namn":"Rename"}</button>
         <button className="md-setting-row" onClick={()=>{setContext(null);setSelectMode(true);toggle(e.path);}}><Icon name="select" size={24}/>{sv?"Markera":"Select"}</button>
         <button className="md-setting-row" onClick={()=>{setContext(null);add([e.path]);}}><Icon name="archive" size={24}/>{sv?"Komprimera":"Compress"}</button>
         <button className="md-setting-row danger" onClick={()=>{setContext(null);setFileAction({kind:"delete",file:e});}}><Icon name="trash" size={24}/>{sv?"Ta bort":"Delete"}</button></dialog>;})()}
    {fileAction&&<ArchiveFileActionDialog sv={sv} action={fileAction} onClose={()=>setFileAction(null)} onDone={finishFileAction}/>}
    {manage&&<ManageFileDialog sv={sv} action={manage} onClose={()=>setManage(null)} onDone={()=>{setManage(null);setContext(null);setSelected([]);setSelectMode(false);if(clipboard?.moving)setClipboard(null);void load(mobileDir?.path??null,0);}}/>}
    {batch&&<BatchRenameDialog sv={sv} rows={batch} onClose={()=>setBatch(null)} onDone={()=>{setBatch(null);setSelected([]);setContext(null);void load(activeDir?.path??null,active);}}/>}
    {archiveBrowser&&<ArchiveBrowser sv={sv} path={archiveBrowser} onIndexed={path=>{if(pendingMount.current===path)setMounted(prev=>prev.includes(path)?prev:[...prev,path]);pendingMount.current=null;}} onClose={()=>{pendingMount.current=null;setArchiveBrowser(null);}} onDetails={()=>{pendingMount.current=null;const path=archiveBrowser;setArchiveBrowser(null);open(path);}}/>}
    {quickLook&&<QuickLook sv={sv} path={quickLook.row.path} name={quickLook.row.name} onClose={()=>setQuickLook(null)} onNavigate={direction=>{const files=mobileRows.filter(e=>!e.isDir);const index=files.findIndex(e=>e.path===quickLook.row.path);const next=files[index+direction];if(next)setQuickLook({row:next,pane:0});}}/>}
    {mode!=="open"&&(selected.length>0||mode==="compress")?<footer className="mobile-file-footer"><button className="btn ghost" onClick={()=>{setSelected([]);if(mode==="browse")setSelectMode(false);}}>{sv?"Rensa":"Clear"}{selected.length>0?` (${selected.length})`:""}</button><button className="btn primary" disabled={!selected.length&&!canChooseCurrent} onClick={()=>add(selected.length?selected:[mobileDir!.path])}><Icon name="archive" size={20}/>{selected.length?(mode==="browse"?(sv?"Komprimera":"Compress"):(sv?"Fortsätt":"Continue"))+` (${selected.length})`:(sv?"Välj den här mappen":"Choose this folder")}</button></footer>:mode==="browse"&&canChooseCurrent&&<div className="mobile-fab-dock"><button className="mobile-fab" aria-label={sv?"Komprimera den här mappen":"Compress this folder"} onClick={()=>add([mobileDir!.path])}><Icon name="plus" size={24}/></button></div>}
  </dialog>;
  const rememberTab=(pane:PaneId)=>tabHistory.current.set(activeTabRef.current[pane],{items:[...history.current[pane]],pos:historyPos.current[pane]});
  const switchTab=(pane:PaneId,tab:BrowserTab)=>{
    if(tab.id===activeTabRef.current[pane])return;
    rememberTab(pane);activeTabRef.current[pane]=tab.id;setAt(setActiveTabs,pane,tab.id);
    const saved=tabHistory.current.get(tab.id);history.current[pane]=saved?[...saved.items]:[];historyPos.current[pane]=saved?.pos??-1;
    setSelected([]);setContext(null);void load(defaultPanePath(pane,tab),pane);
  };
  const createTab=(pane:PaneId)=>{
    if(tabs[pane].length>=MAX_LAYOUT_TABS)return;
    const tab={id:++tabCounter.current,path:dirs[pane]?.path??null};
    setTabs(old=>{const list=[...old[pane],tab];return pane===0?[list,old[1]]:[old[0],list];});switchTab(pane,tab);
  };
  const closeTab=(pane:PaneId,id:number)=>{
    const list=tabs[pane];if(list.length<=1)return;
    const remaining=list.filter(t=>t.id!==id);
    if(id===activeTabRef.current[pane])switchTab(pane,remaining[Math.max(0,list.findIndex(t=>t.id===id)-1)]??remaining[0]);
    tabHistory.current.delete(id);setAt(setTabs,pane,remaining);
  };
  const goHistory=async(direction:number)=>{
    const pos=historyPos.current[active]+direction,path=history.current[active][pos];
    if(!path)return;
    const old=historyPos.current[active];historyPos.current[active]=pos;skipHistory.current=true;
    try{await load(path,active);}catch{historyPos.current[active]=old;}finally{skipHistory.current=false;}
  };
  const crumbParts=(path:string)=>{
    const windowsPath=/^[a-zA-Z]:[\\/]/.test(path)||path.startsWith("\\\\");
    const sep=windowsPath?"\\":"/";
    const clean=path.replaceAll("\\","/"),tokens=clean.split("/").filter(Boolean);
    if(windowsPath&&clean.startsWith("//"))return [{label:path,path}];
    const out:{label:string;path:string}[]=windowsPath?[]:[{label:"/",path:"/"}];
    tokens.forEach((token,i)=>out.push({label:token,path:windowsPath?tokens.slice(0,i+1).join(sep)+(i===0?sep:""):"/"+tokens.slice(0,i+1).join("/")}));
    return out;
  };
  const activateEntry=(e:InputSummary,pane:PaneId)=>{
    if(e.isDir){setSelected([]);setContext(null);void load(e.path,pane);}
    else if(archiveSupported(e.name,fullFormats)&&mode!=="compress"){if(mode==="browse")setArchiveBrowser(e.path);else open(e.path);}
    else if(mode==="compress")toggle(e.path);
    else if(isTauri())void import("@tauri-apps/plugin-opener").then(({openPath})=>openPath(e.path)).catch(err=>setAt(setErrors,pane,errorText(err)));
  };
  const chooseDestination=async(kind:"copy"|"move",paths:string[],pane:PaneId)=>{
    dismissContext();
    try {
      const destination=await pickFolder();
      if(destination)setManage({kind,path:paths[0],paths,destination});
    } catch(error){setAt(setErrors,pane,errorText(error));}
  };
  const quickArchive=async(row:InputSummary,paths:string[],pane:PaneId,extracting:boolean)=>{
    if(busy.current)return;
    dismissContext();
    const dir=dirs[pane];
    if(!dir)return;
    const target=quickTarget(row,extracting,dir.entries);
    if(!target){setAt(setErrors,pane,sv?"Välj målmapp i arkivdialogen.":"Choose a destination in the archive dialog.");return;}
    busy.current=true;
    setJob({target,percent:0});
    const progress=({percent}:{percent:number})=>setJob({target,percent});
    try{
      if(extracting){
        const {invoke}=await import("@tauri-apps/api/core");
        const created=await invoke<string|null>("manage_file",{action:"create_folder",path:dir.path,name:target.slice(row.path.length-row.name.length),destination:null,policy:"error"});
        if(!created)throw new Error(sv?"Kunde inte skapa målmappen.":"Could not create destination folder.");
        await startExtract({archive:row.path,outputDir:created,include:[],threads:0,password:null,overwrite:"error"},progress);
      }
      else await startCompress({inputs:paths,output:target,format:"zip",level:6,threads:0,blockSize:2097152,volumeSize:null,password:null,encryptHeaders:false,overwrite:"error"},progress);
      setSelected([]);
      await load(dir.path,pane);
      const other=pane===0?1:0;
      if(dual&&dirs[other]?.path===dir.path)await load(dir.path,other);
    }catch(error){await load(dir.path,pane);setAt(setErrors,pane,errorText(error));}
    finally{busy.current=false;setJob(null);}
  };
  const showEntryMenu=(e:InputSummary,pane:PaneId,x:number,y:number,origin:HTMLElement|null)=>{
    if(mode!=="browse")return;
    setActive(pane);contextTrigger.current=origin;
    if(!selected.includes(e.path))setSelected([e.path]);
    setContextPoint({x:Math.max(4,Math.min(x,window.innerWidth-220)),y:Math.max(4,Math.min(y,window.innerHeight-440))});
    setContext(e.path);
  };
  const selectEntry=(event:React.MouseEvent,e:InputSummary,pane:PaneId)=>{
    // WebKit can deliver a click on the secondary mouse button after contextmenu.
    // Only primary activation may dismiss the custom menu.
    if(event.button!==0||(secondaryGesture.current&&event.detail>0))return;
    if(mode!=="browse"){if(e.isDir||mode==="open")activateEntry(e,pane);else toggle(e.path);return;}
    setContext(null);
    if(event.shiftKey&&selectionAnchor.current){const items=rows(pane);const a=items.findIndex(i=>i.path===selectionAnchor.current),b=items.findIndex(i=>i.path===e.path);if(a>=0&&b>=0){setSelected(items.slice(Math.min(a,b),Math.max(a,b)+1).map(i=>i.path));return;}}
    if(event.ctrlKey||event.metaKey)toggle(e.path);else setSelected([e.path]);
    selectionAnchor.current=e.path;
  };
  // Swap only the visual order. A pane's tab IDs, sequence counters, history,
  // selected paths and pending native picker stay attached to the same pane.
  const orderedPanes=paneOrder(dual,geometry.swapped);
  const visibleSidebar=sidebarLayout(viewportWidth,geometry.sidebar,appearance,linux?"linux":/Windows/i.test(navigator.userAgent)?"windows":"macos");
  const updateGeometry=(kind:"split"|"sidebar",value:number)=>setGeometry(old=>readGeometry({...old,[kind]:kind==="sidebar"?Math.min(visibleSidebar.max,Math.max(visibleSidebar.min,value)):value}));
  const resizeHandle=(kind:"split"|"sidebar")=>{
    const isSplit=kind==="split",min=isSplit?PANE_MIN:visibleSidebar.min,max=isSplit?PANE_MAX:visibleSidebar.max;
    const label=isSplit?(sv?"Ändra filpanelernas bredd":"Resize file panes"):(sv?"Ändra sidomenyns bredd":"Resize sidebar");
    const current=()=>isSplit?geometry.split:visibleSidebar.width;
    return <div key={kind} className={`native-layout-handle native-layout-${kind}`} role="separator" aria-label={label} aria-orientation="vertical" aria-valuemin={min} aria-valuemax={max} aria-valuenow={Math.min(max,Math.max(min,Math.round(current())))} tabIndex={0} title={label}
      onPointerDown={event=>{if(event.button!==0||resizing.current)return;event.preventDefault();event.currentTarget.setPointerCapture(event.pointerId);resizing.current={kind,pointer:event.pointerId};}}
      onPointerMove={event=>{if(resizing.current?.kind!==kind||resizing.current.pointer!==event.pointerId)return;const rect=(isSplit?paneRegion:sidebarRegion).current?.getBoundingClientRect();if(!rect)return;if(isSplit)setGeometry(old=>({...old,split:splitAt(event.clientX,rect.left,rect.width,old.split)}));else updateGeometry(kind,event.clientX-rect.left-5);}}
      onPointerUp={event=>{if(resizing.current?.pointer===event.pointerId){resizing.current=null;if(event.currentTarget.hasPointerCapture(event.pointerId))event.currentTarget.releasePointerCapture(event.pointerId);}}}
      onPointerCancel={event=>{if(resizing.current?.pointer===event.pointerId)resizing.current=null;}} onLostPointerCapture={event=>{if(resizing.current?.pointer===event.pointerId)resizing.current=null;}}
      onKeyDown={event=>{let next:number;switch(event.key){case "ArrowLeft":next=current()-(isSplit?5:12);break;case "ArrowRight":next=current()+(isSplit?5:12);break;case "Home":next=min;break;case "End":next=max;break;default:return;}event.preventDefault();updateGeometry(kind,next);}}/>;
  };
  const renderPane=(pane:PaneId)=>{
    const d=dirs[pane],entries=rows(pane),selectedHere=entries.filter(e=>selected.includes(e.path));
    return <section className={`browser-pane native-pane ${active===pane?"focused":""}`} key={pane} ref={node=>{paneNodes.current[pane]=node;}} data-pane-id={pane} data-pane-columns={columns[pane]} tabIndex={0} aria-label={dual?(orderedPanes[0]===pane?(sv?"Vänster filpanel":"Left files"):(sv?"Höger filpanel":"Right files")):(sv?"Filer":"Files")} onFocus={()=>setActive(pane)} onClick={()=>setActive(pane)} onKeyDown={event=>{
      // Only pane background and file rows own file shortcuts. Sort, tab,
      // close, filter and other native controls keep their own keyboard action.
      if(event.target instanceof HTMLElement&&event.target!==event.currentTarget&&!event.target.closest(".file-entry"))return;
      if((event.ctrlKey||event.metaKey)&&event.key.toLowerCase()==="t"){event.preventDefault();createTab(pane);return;}
      if((event.ctrlKey||event.metaKey)&&event.key.toLowerCase()==="w"){event.preventDefault();closeTab(pane,activeTabs[pane]);return;}
      // Let the browser traverse the complete pane and its controls with Tab.
      if((event.key==="F5"||event.key==="F6")&&mode==="browse"&&dual&&isTauri()){event.preventDefault();const other=dirs[pane===0?1:0];const destination=other?.access?other.path:null;if(d?.access&&destination&&selectedHere.length>0)setManage({kind:event.key==="F6"?"move":"copy",path:selectedHere[0].path,paths:selectedHere.map(e=>e.path),destination});else setAt(setErrors,pane,sv?"Markera objekt och öppna en tillgänglig målmapp i den andra panelen.":"Select items and open an accessible destination in the other pane.");return;}
      if(event.key==="Escape"){event.preventDefault();setAt(setSearch,pane,"");setDesktopSearch(false);setContext(null);return;}
      if(mode==="browse"&&isTauri()&&d?.access&&(event.ctrlKey||event.metaKey)&&["c","x"].includes(event.key.toLowerCase())&&selectedHere.length>0){event.preventDefault();setClipboard({paths:selectedHere.map(e=>e.path),moving:event.key.toLowerCase()==="x"});return;}
      if(mode==="browse"&&isTauri()&&(event.ctrlKey||event.metaKey)&&event.key.toLowerCase()==="v"&&clipboard&&d?.access){event.preventDefault();setManage({kind:clipboard.moving?"move":"copy",path:clipboard.paths[0],paths:clipboard.paths,destination:d.path});return;}
      if(mode==="browse"&&isTauri()&&d?.access&&event.key==="F2"&&selectedHere.length>0){event.preventDefault();if(selectedHere.length>1)setBatch(selectedHere);else setManage({kind:"rename",path:selectedHere[0].path,name:selectedHere[0].name});return;}
      if(mode==="browse"&&isTauri()&&d?.access&&event.key==="Delete"&&selectedHere.length>0){event.preventDefault();setManage({kind:"delete",path:selectedHere[0].path,paths:selectedHere.map(e=>e.path)});return;}
      // Selected-row fallback belongs only to the focused pane itself.
      const paneActivation=event.target===event.currentTarget&&!event.ctrlKey&&!event.metaKey&&!event.altKey&&!event.shiftKey;
      if(paneActivation&&event.key===" "&&selectedHere.length===1&&!selectedHere[0].isDir&&mode==="browse"){event.preventDefault();if(archiveSupported(selectedHere[0].name,fullFormats))setArchiveBrowser(selectedHere[0].path);else setQuickLook({row:selectedHere[0],pane});return;}
      if(paneActivation&&event.key==="Enter"&&selectedHere.length===1){event.preventDefault();activateEntry(selectedHere[0],pane);return;}
      if((event.ctrlKey||event.metaKey)&&event.key.toLowerCase()==="a"){event.preventDefault();setSelected(entries.map(e=>e.path));return;}
      if(event.key==="F3"||((event.ctrlKey||event.metaKey)&&event.shiftKey&&event.key.toLowerCase()==="d")){event.preventDefault();setDualMode();return;}
      if(event.key.length===1&&event.key!==" "&&!event.ctrlKey&&!event.metaKey&&!event.altKey){event.preventDefault();setDesktopSearch(true);setAt(setSearch,pane,search[pane]+event.key);}
    }}>
      {tabs[pane].length>1&&<div className="native-tabs" role="tablist">{tabs[pane].map(tab=><span key={tab.id} className={`native-tab ${activeTabs[pane]===tab.id?"active":""}`}><button role="tab" aria-selected={activeTabs[pane]===tab.id} onClick={()=>switchTab(pane,tab)} title={tab.path??""}>{tab.path?.split(/[\\/]/).filter(Boolean).at(-1)??(sv?"Ny flik":"New tab")}</button><button onClick={()=>closeTab(pane,tab.id)} aria-label={sv?"Stäng flik":"Close tab"}><Icon name="x" size={12}/></button></span>)}<button className="native-tool" aria-label={sv?"Ny flik":"New tab"} disabled={tabs[pane].length>=MAX_LAYOUT_TABS} onClick={()=>createTab(pane)}><Icon name="plus" size={17}/></button></div>}
      {dual&&d?.access&&<nav className="native-pane-path" title={d.path}>{d.path}</nav>}
      {desktopSearch&&active===pane&&<div className="native-filter"><Icon name="search"/><input type="search" className="text-input" value={search[pane]} onChange={e=>setAt(setSearch,pane,e.target.value)} aria-label={sv?"Filtrera mapp":"Filter folder"} placeholder={sv?"Filtrera mapp":"Filter folder"}/><button className="icon-btn" onClick={()=>{setAt(setSearch,pane,"");setDesktopSearch(false);}} aria-label={sv?"Rensa sökning":"Clear search"}><Icon name="x"/></button></div>}
      {errors[pane]&&<p role="alert" className="error-text">{errors[pane]}</p>}
      {loading[pane]&&<progress aria-label={sv?"Läser mapp":"Reading directory"}/>}
      {d?.access&&!grid&&<div className="native-column-header"><button onClick={()=>setSort("name")}>{sv?"Namn":"Name"}{sort==="name"&&<Icon name="chevronDown" size={12}/>}</button><button className="native-date" onClick={()=>setSort("modified")}>{sv?"Ändrad":"Modified"}</button><button className="native-type-col" onClick={()=>setSort("type")}>{sv?"Typ":"Type"}</button><button className="native-size-col" onClick={()=>setSort("size")}>{sv?"Storlek":"Size"}</button></div>}
      {d?.access&&<div className={`file-list native-file-list ${grid?"file-grid":""}`} key={d.path}>
        {!entries.length&&<p className="empty-inline">{sv?"Inga träffar":"No results"}</p>}
        {entries.map(e=>{
          const archive=!e.isDir&&archiveSupported(e.name,fullFormats)&&mode!=="compress",checked=selected.includes(e.path),glyph=fileGlyph(e);
          return <div key={e.path} className={`file-item native-entry ${checked?"selected":""}`} onContextMenu={event=>{if(mode!=="browse")return;event.preventDefault();event.stopPropagation();secondaryGesture.current=true;showEntryMenu(e,pane,event.clientX,event.clientY,event.currentTarget.querySelector<HTMLElement>(".file-entry"));}}>
            <button type="button" className="file-entry" aria-pressed={mode==="browse"?checked:undefined} aria-haspopup={mode==="browse"?"menu":undefined} aria-expanded={mode==="browse"?context===e.path:undefined}
              onPointerDown={event=>{if(event.button===0)secondaryGesture.current=false;if(mode==="browse"&&event.button===2){secondaryGesture.current=true;event.preventDefault();event.stopPropagation();showEntryMenu(e,pane,event.clientX,event.clientY,event.currentTarget);}}}
              onMouseDown={event=>{if(event.button===0)secondaryGesture.current=false;if(mode==="browse"&&event.button===2){secondaryGesture.current=true;event.preventDefault();event.stopPropagation();showEntryMenu(e,pane,event.clientX,event.clientY,event.currentTarget);}}}
              onPointerUp={event=>{if(mode==="browse"&&event.button===2){secondaryGesture.current=true;event.preventDefault();event.stopPropagation();showEntryMenu(e,pane,event.clientX,event.clientY,event.currentTarget);}}}
              onKeyDown={event=>{
                if(mode==="browse"&&(event.key==="ContextMenu"||(event.shiftKey&&event.key==="F10"))){event.preventDefault();event.stopPropagation();const r=event.currentTarget.getBoundingClientRect();showEntryMenu(e,pane,r.left,r.bottom,event.currentTarget);return;}
                if(event.ctrlKey||event.metaKey||event.altKey)return;
                // A keyboard-focused row is the intended target, even when a
                // different row was last selected by mouse. Never use stale selection.
                if(event.key==="Enter"){event.preventDefault();event.stopPropagation();if(!event.repeat){if(mode==="browse"){setSelected([e.path]);selectionAnchor.current=e.path;}activateEntry(e,pane);}return;}
                if(event.key===" "){event.stopPropagation();if(mode==="browse"&&!e.isDir){event.preventDefault();if(!event.repeat){setSelected([e.path]);selectionAnchor.current=e.path;if(archiveSupported(e.name,fullFormats))setArchiveBrowser(e.path);else setQuickLook({row:e,pane});}}}
              }}
              onClick={event=>selectEntry(event,e,pane)} onDoubleClick={event=>{if(event.button===0&&mode==="browse")activateEntry(e,pane);}}>
              <span className="native-name" title={e.name}><DesktopFileGlyph name={glyph.name} kind={glyph.kind} size={grid?78:24}/><span>{e.name}</span></span>
              {!grid&&<><span className="native-date">{e.modified?new Date(e.modified).toLocaleDateString("sv-SE"):"—"}</span><span className="native-type-col">{e.isDir?(sv?"Mapp":"Folder"):getType(e)}</span><span className="native-size-col">{e.isDir?"—":formatBytes(e.sizeBytes)}</span></>}
            </button>
            {mode==="compress"&&<label className="native-pick-check"><input type="checkbox" checked={checked} onChange={()=>toggle(e.path)} aria-label={(sv?"Markera ":"Select ")+e.name}/></label>}
            {mode==="browse"&&active===pane&&context===e.path&&<div className="native-context" role="menu" onKeyDown={contextKey} style={{left:contextPoint.x,top:contextPoint.y,maxHeight:`calc(100dvh - ${contextPoint.y+6}px)`}} onClickCapture={event=>{if(event.button!==0){event.preventDefault();event.stopPropagation();}}}>
              <button type="button" role="menuitem" tabIndex={-1} onClick={()=>{setContext(null);activateEntry(e,pane);}}>{sv?"Öppna":"Open"}</button>{!e.isDir&&!archive&&<button type="button" role="menuitem" tabIndex={-1} onClick={()=>{setContext(null);setQuickLook({row:e,pane});}}>{sv?"Förhandsvisa":"Quick Look"}</button>}
              {isTauri()&&<>
                {!e.isDir&&/\.zip$/i.test(e.name)&&<button type="button" role="menuitem" tabIndex={-1} onClick={()=>{setContext(null);pendingMount.current=e.path;setArchiveBrowser(e.path);}}>{sv?"Montera ZIP i FluxFiles":"Mount ZIP in FluxFiles"}</button>}
                {!e.isDir&&/\.iso$/i.test(e.name)&&<>
                  {/Windows|Macintosh|Mac OS X/i.test(navigator.userAgent)&&<button type="button" role="menuitem" tabIndex={-1} onClick={()=>void isoAction(e.path,"mount",pane)}>{sv?"Montera ISO…":"Mount ISO…"}</button>}
                  <button type="button" role="menuitem" tabIndex={-1} onClick={()=>void isoAction(e.path,"boot",pane)}>{sv?"Starta i QEMU…":"Boot in QEMU…"}</button>
                </>}
                {!/iPhone|iPad|iPod/i.test(navigator.userAgent)&&!android&&(selectedHere.some(r=>r.path===e.path)?selectedHere:[e]).every(canResizeImage)&&<button type="button" role="menuitem" tabIndex={-1} onClick={()=>{setContext(null);setImageResize(selectedHere.some(r=>r.path===e.path)?selectedHere:[e]);}}>{sv?"Ändra bildstorlek…":"Resize images…"}</button>}
                <button type="button" role="menuitem" tabIndex={-1} onClick={()=>void chooseDestination("copy",menuSelection(e,selectedHere),pane)}>{sv?"Kopiera till…":"Copy to…"}</button>
                <button type="button" role="menuitem" tabIndex={-1} onClick={()=>void chooseDestination("move",menuSelection(e,selectedHere),pane)}>{sv?"Flytta till…":"Move to…"}</button>
                <button type="button" role="menuitem" tabIndex={-1} onClick={()=>void quickArchive(e,menuSelection(e,selectedHere),pane,false)}>{sv?"Skapa ZIP här":"Create ZIP here"}</button>
                {archive&&selectedHere.length<=1&&<button type="button" role="menuitem" tabIndex={-1} onClick={()=>void quickArchive(e,[e.path],pane,true)}>{sv?"Packa upp i egen mapp":"Extract to new folder"}</button>}
              </>}
              <button type="button" role="menuitem" tabIndex={-1} onClick={()=>{setContext(null);add(menuSelection(e,selectedHere));}}>{sv?"Komprimera…":"Compress…"}</button>
              {archive&&<button type="button" role="menuitem" tabIndex={-1} onClick={()=>{setContext(null);(extract??open)(e.path);}}>{sv?"Packa upp…":"Extract…"}</button>}
              {isTauri()&&<><button type="button" role="menuitem" tabIndex={-1} onClick={()=>{setClipboard({paths:menuSelection(e,selectedHere),moving:false});dismissContext();}}>{sv?"Kopiera":"Copy"}</button><button type="button" role="menuitem" tabIndex={-1} onClick={()=>{setClipboard({paths:menuSelection(e,selectedHere),moving:true});dismissContext();}}>{sv?"Klipp ut":"Cut"}</button><button type="button" role="menuitem" tabIndex={-1} onClick={()=>{setContext(null);if(selectedHere.length>1)setBatch(selectedHere);else setManage({kind:"rename",path:e.path,name:e.name});}}>{selectedHere.length>1?(sv?"Byt namn på flera":"Batch rename"):(sv?"Byt namn":"Rename")}</button><button type="button" role="menuitem" tabIndex={-1} className="danger" onClick={()=>{setContext(null);setManage({kind:"delete",path:e.path});}}>{selectedHere.length>1?(sv?"Ta bort detta objekt":"Delete this item"):(sv?"Ta bort":"Delete")}</button></>}
              <button type="button" role="menuitem" tabIndex={-1} onClick={dismissContext}>{sv?"Stäng":"Close"}</button>
            </div>}
          </div>;
        })}
      </div>}
    </section>;
  };
  const tool=(name:IconName,label:string,action:()=>void,disabled=false,pressed?:boolean)=><button type="button" className="native-tool" title={label} aria-label={label} disabled={disabled} aria-pressed={pressed} onClick={action}><Icon name={name} size={19}/></button>;
  return <dialog className={`file-dialog file-browser native-file-browser style-${appearance} ${dual?"dual":""}`} ref={dialog} onCancel={e=>{e.preventDefault();if(imageResize)return;if(batch)setBatch(null);else if(quickLook)setQuickLook(null);else if(archiveBrowser)setArchiveBrowser(null);else if(manage)setManage(null);else if(fileAction)setFileAction(null);else if(context)dismissContext();else close();}} aria-label={title}>
    {fileAction&&<ArchiveFileActionDialog sv={sv} action={fileAction} onClose={()=>setFileAction(null)} onDone={finishFileAction}/>}
    {manage&&<ManageFileDialog sv={sv} action={manage} onClose={()=>setManage(null)} onDone={()=>{setManage(null);setContext(null);setSelected([]);if(clipboard?.moving&&manage.kind==="move"&&manage.paths===clipboard.paths)setClipboard(null);void load(activeDir?.path??null,active);const other=active===0?1:0;if(dual&&dirs[other]?.path)void load(dirs[other]!.path,other);}}/>}
    {batch&&<BatchRenameDialog sv={sv} rows={batch} onClose={()=>setBatch(null)} onDone={()=>{setBatch(null);setSelected([]);setContext(null);void load(activeDir?.path??null,active);}}/>}
    {imageResize&&<BatchResizeDialog sv={sv} rows={imageResize} onClose={()=>{setImageResize(null);void load(activeDir?.path??null,active);const other=active===0?1:0;if(dual&&dirs[other]?.path)void load(dirs[other]!.path,other);}} onDone={()=>{setImageResize(null);setSelected([]);setContext(null);void load(activeDir?.path??null,active);const other=active===0?1:0;if(dual&&dirs[other]?.path)void load(dirs[other]!.path,other);}}/>}
    {archiveBrowser&&<ArchiveBrowser sv={sv} path={archiveBrowser} onIndexed={path=>{if(pendingMount.current===path)setMounted(prev=>prev.includes(path)?prev:[...prev,path]);pendingMount.current=null;}} onClose={()=>{pendingMount.current=null;setArchiveBrowser(null);}} onDetails={()=>{pendingMount.current=null;const path=archiveBrowser;setArchiveBrowser(null);open(path);}}/>}
    {quickLook&&<QuickLook sv={sv} path={quickLook.row.path} name={quickLook.row.name} onClose={()=>setQuickLook(null)} onNavigate={direction=>{const files=rows(quickLook.pane).filter(e=>!e.isDir);const index=files.findIndex(e=>e.path===quickLook.row.path);const next=files[index+direction];if(next)setQuickLook({row:next,pane:quickLook.pane});}}/>}
    <div className="native-toolbar">
      <div className="native-navigation">
        <button className="native-tool" title={sv?"Bakåt":"Back"} aria-label={sv?"Bakåt":"Back"} disabled={historyPos.current[active]<=0} onClick={()=>void goHistory(-1)}><ChevronLeft size={20}/></button>
        <button className="native-tool" title={sv?"Framåt":"Forward"} aria-label={sv?"Framåt":"Forward"} disabled={historyPos.current[active]+1>=history.current[active].length} onClick={()=>void goHistory(1)}><ChevronRight size={20}/></button>
        {tool("chevronUp",sv?"Upp en nivå":"Up",()=>void load(activeDir?.parent??null,active),!activeDir?.parent)}
        {mode==="browse"&&isTauri()&&<button type="button" className="native-tool" title={sv?"Uppdatera mapp":"Refresh folder"} aria-label={sv?"Uppdatera mapp":"Refresh folder"} disabled={!activeDir?.access||loading[active]} onClick={()=>{if(activeDir?.access)void load(activeDir.path,active);}}><RefreshCw size={18} aria-hidden="true" focusable="false"/></button>}
        {quickAccess}
        <div className="native-address" title={activeDir?.path}>
          {!desktopPath&&activeAliases.length>0&&<span className="quick-location-aliases" title={activeDir?.path}>{activeAliases.join(" / ")}</span>}
          {desktopPath?<form onSubmit={e=>{e.preventDefault();if(pathEntry.trim()){void load(pathEntry.trim(),active);setDesktopPath(false);}}}><input autoFocus value={pathEntry} onChange={e=>setPathEntry(e.target.value)} aria-label={sv?"Sökväg":"Path"}/></form>:<div className="native-breadcrumbs">{activeDir&&crumbParts(activeDir.path).map((part,i)=><span key={part.path}>{i>0&&<Icon name="chevronRight" size={12}/>}<button aria-current={i===crumbParts(activeDir.path).length-1?"location":undefined} onClick={()=>void load(part.path,active)}>{part.label}</button></span>)}</div>}
          {tool("edit",sv?"Redigera sökväg":"Edit path",()=>{setPathEntry(activeDir?.path??"");setDesktopPath(!desktopPath);})}
        </div>
      </div>
      <div className="native-actions">
        {tool("file",mode==="open"?(sv?"Systemväljare":"System picker"):(sv?"Välj filer":"Select files"),()=>mode==="open"?open():system(false))}
        {mode!=="open"&&tool("folder",sv?"Välj mapp":"Select folder",()=>system(true))}
        {mode==="browse"&&tool("archive",sv?"Öppna arkiv":"Open archive",()=>open())}
        {mode==="browse"&&isTauri()&&!android&&/Linux|X11/i.test(navigator.userAgent)&&<ImagePdfAction sv={sv}/> }
        <span className="native-divider"/>
        {mode==="browse"&&isTauri()&&activeDir?.access&&<><button className="native-tool" title={sv?"Ny mapp":"New folder"} aria-label={sv?"Ny mapp":"New folder"} onClick={()=>setManage({kind:"create_folder",path:activeDir.path})}><FolderPlus size={19}/></button><button className="native-tool" title={sv?"Ny fil":"New file"} aria-label={sv?"Ny fil":"New file"} onClick={()=>setManage({kind:"create_file",path:activeDir.path})}><FilePlus size={19}/></button>{clipboard&&<button className="native-tool" title={sv?"Klistra in":"Paste"} aria-label={sv?"Klistra in":"Paste"} onClick={()=>setManage({kind:clipboard.moving?"move":"copy",path:clipboard.paths[0],paths:clipboard.paths,destination:activeDir.path})}><Icon name="download" size={19}/></button>}</>}
      </div>
      <div className="native-right">
        {tool("search",sv?"Sök":"Search",()=>setDesktopSearch(!desktopSearch),false,desktopSearch)}
        <Icon name="sort" size={17}/><select aria-label={sv?"Sortera":"Sort"} value={sort} onChange={e=>setSort(e.target.value as Sort)}><option value="name">{sv?"Namn":"Name"}</option><option value="modified">{sv?"Ändrad":"Modified"}</option><option value="size">{sv?"Storlek":"Size"}</option><option value="type">{sv?"Typ":"Type"}</option></select>
        {tool("chevronDown",sv?"Vänd sortering":"Reverse sort",()=>setReverse(!reverse),false,reverse)}
        {tool(grid?"list":"grid",grid?(sv?"Lista":"List"):(sv?"Rutnät":"Grid"),()=>setGrid(!grid))}
        {mode==="browse"&&tool("plus",sv?"Ny flik":"New tab",()=>createTab(active),tabs[active].length>=MAX_LAYOUT_TABS)}
        {mode==="browse"&&<button className="native-tool" title={sv?"Dubbelpanel":"Split view"} aria-label={sv?"Dubbelpanel":"Split view"} aria-pressed={dual} onClick={setDualMode}><PanelLeftClose size={19}/></button>}
        {tool("x",sv?"Stäng":"Close",close)}
      </div>
    </div>
    {job&&<dialog className="native-job" aria-label={sv?"Arkivjobb":"Archive job"} ref={node=>{if(node&&!node.open)node.showModal();}} onCancel={event=>{event.preventDefault();event.stopPropagation();}}>
      <strong>{job.target}</strong><progress value={job.percent} max={100}/>
      <button onClick={()=>void cancelOperation()}>{sv?"Avbryt":"Cancel"}</button>
    </dialog>}
    {mode==="browse"&&isTauri()&&!android&&<CopyQueuePanel sv={sv}/>}
    {mode==="browse"&&isTauri()&&!android&&linux&&downloadReviewAvailable&&<DownloadReviewPanel sv={sv} webdavAvailable={webdavReviewAvailable}/>}
    {mode==="browse"&&isTauri()&&!android&&linux&&<DiskImageInspectorLauncher sv={sv}/>}
    <div className={`desktop-browser-frame native-frame ${mode==="browse"?"native-resizable-frame":""}`} ref={sidebarRegion} style={mode==="browse"?{"--flux-sidebar":`${visibleSidebar.width}px`} as CSSProperties:undefined}>
      <nav className="desktop-places native-places" aria-label={sv?"Enheter och utseende":"Devices and appearance"}>
        {mode==="browse"&&isTauri()&&!android&&/Linux|X11/i.test(navigator.userAgent)&&<VirtualFolderAccess sv={sv}/>}
        {isTauri()&&activeDir?.access&&activeDir.path&&<button className="native-place" onClick={()=>{
          const path=activeDir.path;
          const next=pinned.includes(path)?pinned.filter(p=>p!==path):[...pinned,path];
          try{localStorage.setItem("fluxzip-pinned",JSON.stringify(next));setPinned(next);}catch(error){setAt(setErrors,active,errorText(error));}
        }}>{pinned.includes(activeDir.path)?(sv?"Lossa mapp":"Unpin folder"):(sv?"Fäst mapp":"Pin folder")}</button>}
        {mode==="browse"&&startPreference&&onStartPreferenceChange&&<StartPreferenceSelect sv={sv} value={startPreference} onChange={onStartPreferenceChange}/>}
        <label className="native-style-picker">{sv?"Utseende":"Appearance"}
          <select value={appearance} onChange={event=>{
            const value=event.target.value==="windows"?"windows":event.target.value==="macos"?"macos":"auto";setAppearance(value);
            try{localStorage.setItem("fluxzip-file-style",value);}catch{}
          }}>
            <option value="auto">{sv?"Automatiskt":"Automatic"}</option>
            <option value="windows">Windows</option><option value="macos">macOS</option>
          </select>
        </label>
        <small className="places-label">{sv?"Enheter":"Devices"}</small>
        {mounted.map(path=><div key={path} style={{display:"flex",alignItems:"center"}}>
          <button className="native-place" style={{minWidth:0,flex:1}} title={path} onClick={()=>setArchiveBrowser(path)}><Icon name="archive" size={18}/><span>{path.split(/[\\/]/).pop()}</span></button>
          <button className="native-tool" title={sv?"Mata ut":"Eject"} aria-label={(sv?"Mata ut ":"Eject ")+path} onClick={()=>setMounted(old=>old.filter(item=>item!==path))}><Icon name="chevronUp" size={16}/></button>
        </div>)}
        {isTauri()&&<button type="button" className="native-place" disabled={choosingLocation} onClick={()=>void openSystemLocation()} title={sv?"Välj en redan ansluten enhet eller mapp i systemväljaren":"Select an already connected device or folder in the system picker"}><Icon name="drive" size={19}/><span>{sv?"Öppna enhet…":"Open device…"}</span></button>}
      </nav>
      {mode==="browse"&&resizeHandle("sidebar")}
      <div className={`desktop-browser-content native-content ${dual&&mode==="browse"?"native-split-content":""}`} style={{"--flux-pane-left":`${geometry.split}fr`,"--flux-pane-right":`${100-geometry.split}fr`} as CSSProperties}>
        {dual&&mode==="browse"&&<div className="native-pane-swap-bar"><button type="button" className="native-tool native-pane-swap" title={sv?"Byt plats på filpanelerna":"Swap file panes"} aria-label={sv?"Byt plats på filpanelerna":"Swap file panes"} onClick={()=>{setContext(null);contextTrigger.current=null;setGeometry(old=>({...old,swapped:!old.swapped}));}}><ArrowLeftRight size={17} aria-hidden="true"/></button></div>}
        <div className="browser-panes" ref={paneRegion}>{dual&&mode==="browse"?[renderPane(orderedPanes[0]),resizeHandle("split"),renderPane(orderedPanes[1])]:orderedPanes.map(renderPane)}</div>
      </div>
    </div>
    <footer className="native-footer"><span>{activeDir?.entries.length??0} {sv?"objekt":"items"}{selected.length>0&&` · ${selected.length} ${sv?"markerade":"selected"}`}</span>{mode==="browse"&&selected.length>0&&activeDir?.entries.some(row=>selected.includes(row.path))&&<button type="button" className="native-tool" title={sv?"Åtgärder för markerade filer":"Actions for selected files"} aria-label={sv?"Åtgärder för markerade filer":"Actions for selected files"} aria-haspopup="menu" aria-expanded={context!==null} onClick={event=>{const row=activeDir.entries.find(row=>selected.includes(row.path));if(!row)return;const rect=event.currentTarget.getBoundingClientRect();if(context===row.path){dismissContext();return;}contextTrigger.current=event.currentTarget;setContextPoint({x:Math.max(4,Math.min(rect.right-208,window.innerWidth-220)),y:Math.max(4,rect.top-330)});setContext(row.path);}}><Icon name="more" size={19}/></button>}{mode!=="open"&&<button className="native-footer-action" disabled={!selected.length&&(!activeDir?.access||!activeDir.path)} onClick={()=>add(selected.length?selected:[activeDir!.path])}><Icon name="archive" size={17}/>{selected.length?(mode==="browse"?(sv?"Komprimera":"Compress"):(sv?"Lägg till":"Add")):(sv?"Komprimera mapp":"Compress folder")}</button>}</footer>
  </dialog>;
}
