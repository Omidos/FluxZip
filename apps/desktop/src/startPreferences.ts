export const START_VIEW_KEY="fluxfiles-start-view";
export const FILE_LAYOUT_KEY="fluxfiles-file-layout-v1";
export type StartPreference="files"|"archive";
export type PaneId=0|1;
export type BrowserTab={id:number;path:string|null};
export const MAX_LAYOUT_TABS=24;
const ALIASES=["home","downloads","documents","desktop","pictures","music","videos"] as const;
type Place=typeof ALIASES[number];
export const isPlaceAlias=(v:unknown):v is Place=>typeof v==="string"&&(ALIASES as readonly string[]).includes(v);
export const readStartPreference=(v:unknown):StartPreference=>v==="archive"?"archive":"files";
export function resolveStartup(native:boolean,preference:StartPreference,associated:string|null){
 if(!native)return {kind:"preview"} as const;
 if(associated)return {kind:"archive-file",path:associated} as const;
 return {kind:preference} as const;
}
export function lookupStartupArchive(request:()=>Promise<string|null>,timeoutMs=5000):Promise<string|null>{
 return new Promise((resolve,reject)=>{
  const timer=setTimeout(()=>reject(new Error("Startup archive lookup timed out")),timeoutMs);
  Promise.resolve().then(request).then(resolve,reject).finally(()=>clearTimeout(timer));
 });
}
export const PANE_MIN=25, PANE_MAX=75, SIDEBAR_MIN=148, SIDEBAR_MAX=360;
export type PaneGeometry={swapped:boolean;split:number;sidebar:number|null};
const bounded=(value:unknown,min:number,max:number,fallback:number)=>typeof value==="number"&&Number.isFinite(value)?Math.min(max,Math.max(min,Math.round(value))):fallback;
export function readGeometry(value:unknown):PaneGeometry {
 const r=value&&typeof value==="object"?value as Partial<PaneGeometry>:{};
 return {swapped:r.swapped===true,split:bounded(r.split,PANE_MIN,PANE_MAX,50),sidebar:typeof r.sidebar==="number"&&Number.isFinite(r.sidebar)?bounded(r.sidebar,SIDEBAR_MIN,SIDEBAR_MAX,214):null};
}
// A saved wide-window preference may be larger than the current viewport.
// Derive the visible width once for CSS, keyboard and ARIA; use it on the next
// user adjustment. Merely resizing the window does not erase the preference.
export type FileAppearance="auto"|"windows"|"macos";
export type DesktopAppearance="linux"|"windows"|"macos";
export function sidebarLayout(viewportWidth:number,requested:number|null,appearance:FileAppearance,detected:DesktopAppearance){
 const viewport=Number.isFinite(viewportWidth)?Math.max(0,viewportWidth):1200;
 const max=Math.max(SIDEBAR_MIN,Math.min(SIDEBAR_MAX,Math.floor(viewport*0.35)));
 const style=appearance==="auto"?detected:appearance;
 const fallback=viewport<=850?165:style==="windows"?214:style==="macos"?190:238;
 return {min:SIDEBAR_MIN,max,width:bounded(requested,SIDEBAR_MIN,max,Math.min(fallback,max))};
}
// Deliberately reserve room for icon + filename. Measure the pane itself, not
// the outer window; the narrower side of a 25/75 split can be ~100 pixels.
export type PaneColumns="name"|"size"|"date"|"full";
export function paneColumns(width:number):PaneColumns{
 return !Number.isFinite(width)||width<236?"name":width<391?"size":width<561?"date":"full";
}
export function paneOrder(dual:boolean,swapped:boolean):PaneId[]{return dual?(swapped?[1,0]:[0,1]):[0];}
// Divider width is 10 CSS pixels. Pointer position represents its centre.
export function splitAt(pointer:number,left:number,width:number,previous:number):number {
 return width>10?bounded((pointer-left-5)/(width-10)*100,PANE_MIN,PANE_MAX,previous):previous;
}
type Layout={dual:boolean;grid:boolean;activePane:PaneId;places:[(Place|null)[],(Place|null)[]];selected:[number,number];geometry:PaneGeometry};
export function readLayout(raw:string|null,defaultGrid:boolean):Layout{
 const fallback:Layout={dual:false,grid:defaultGrid,activePane:0,places:[[null],[null]],selected:[0,0],geometry:readGeometry(null)};
 if(!raw)return fallback;
 try{
  const x:unknown=JSON.parse(raw);
  if(!x||typeof x!=="object")return fallback;
  const r=x as Partial<Layout>;
  const list=(pane:PaneId)=>(Array.isArray(r.places?.[pane])&&r.places![pane].length?r.places![pane].slice(0,MAX_LAYOUT_TABS):[null]).map(v=>isPlaceAlias(v)?v:null);
  const places:[(Place|null)[],(Place|null)[]]=[list(0),list(1)];
  const selected=(pane:PaneId)=>Number.isInteger(r.selected?.[pane])?Math.min(places[pane].length-1,Math.max(0,r.selected![pane])):0;
  const dual=r.dual===true;
  return {dual,grid:typeof r.grid==="boolean"?r.grid:defaultGrid,activePane:dual&&r.activePane===1?1:0,places,selected:[selected(0),selected(1)],geometry:readGeometry(r.geometry)};
 }catch{return fallback;}
}
export function initialTabs(layout:Layout,explicit?:string|null){
 let counter=0;
 const tabs:[BrowserTab[],BrowserTab[]]=[layout.places[0].map(path=>({id:++counter,path})),layout.places[1].map(path=>({id:++counter,path}))];
 const activeTabs:[number,number]=[tabs[0][layout.selected[0]].id,tabs[1][layout.selected[1]].id];
 if(explicit)tabs[0][layout.selected[0]].path=explicit;
 return {tabs,activeTabs,counter,activePane:explicit?0 as const:layout.activePane};
}
export function defaultPanePath(pane:PaneId,tab?:BrowserTab):string|null{
 return tab?.path??(pane===1?"home":null);
}
export function snapshotLayout(dual:boolean,grid:boolean,activePane:PaneId,tabs:[BrowserTab[],BrowserTab[]],activeTabs:[number,number],locations:readonly {id:string;path:string}[],geometry:PaneGeometry=readGeometry(null)):Layout{
 const alias=(path:string|null):Place|null=>{
  if(isPlaceAlias(path))return path;
  const match=locations.find(x=>isPlaceAlias(x.id)&&x.path===path);
  return match&&isPlaceAlias(match.id)?match.id:null;
 };
 return {dual,grid,activePane:dual?activePane:0,places:[tabs[0].map(t=>alias(t.path)),tabs[1].map(t=>alias(t.path))],selected:[Math.max(0,tabs[0].findIndex(t=>t.id===activeTabs[0])),Math.max(0,tabs[1].findIndex(t=>t.id===activeTabs[1]))],geometry:readGeometry(geometry)};
}
