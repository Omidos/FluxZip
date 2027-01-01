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
type Layout={dual:boolean;grid:boolean;activePane:PaneId;places:[(Place|null)[],(Place|null)[]];selected:[number,number]};
export function readLayout(raw:string|null,defaultGrid:boolean):Layout{
 const fallback:Layout={dual:false,grid:defaultGrid,activePane:0,places:[[null],[null]],selected:[0,0]};
 if(!raw)return fallback;
 try{
  const x:unknown=JSON.parse(raw);
  if(!x||typeof x!=="object")return fallback;
  const r=x as Partial<Layout>;
  const list=(pane:PaneId)=>(Array.isArray(r.places?.[pane])&&r.places![pane].length?r.places![pane].slice(0,MAX_LAYOUT_TABS):[null]).map(v=>isPlaceAlias(v)?v:null);
  const places:[(Place|null)[],(Place|null)[]]=[list(0),list(1)];
  const selected=(pane:PaneId)=>Number.isInteger(r.selected?.[pane])?Math.min(places[pane].length-1,Math.max(0,r.selected![pane])):0;
  const dual=r.dual===true;
  return {dual,grid:typeof r.grid==="boolean"?r.grid:defaultGrid,activePane:dual&&r.activePane===1?1:0,places,selected:[selected(0),selected(1)]};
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
export function snapshotLayout(dual:boolean,grid:boolean,activePane:PaneId,tabs:[BrowserTab[],BrowserTab[]],activeTabs:[number,number],locations:readonly {id:string;path:string}[]):Layout{
 const alias=(path:string|null):Place|null=>{
  if(isPlaceAlias(path))return path;
  const match=locations.find(x=>isPlaceAlias(x.id)&&x.path===path);
  return match&&isPlaceAlias(match.id)?match.id:null;
 };
 return {dual,grid,activePane:dual?activePane:0,places:[tabs[0].map(t=>alias(t.path)),tabs[1].map(t=>alias(t.path))],selected:[Math.max(0,tabs[0].findIndex(t=>t.id===activeTabs[0])),Math.max(0,tabs[1].findIndex(t=>t.id===activeTabs[1]))]};
}
