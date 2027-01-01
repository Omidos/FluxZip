import {isTerminal,snapshot,snapshotList,type CopySnapshot,type Transport} from "./copyQueue";
export type Receipt={bytes:number;sha256:string;directorySynced:boolean};
export type DownloadRow={number:number;snapshot:CopySnapshot;pending:"cancel"|"forget"|null;starting:boolean;unknown:boolean;absent?:boolean;problem:string|null;receipt:Receipt|null};
type State={rows:DownloadRow[];selecting:boolean;problem:string|null;recovery:"pending"|"ready"|"unavailable"};
const MAX_ROWS=12;
function code(error:unknown):string {const raw=error&&typeof error==="object"&&"code" in error?error.code:null;return typeof raw==="string"&&["busy","invalid_input","too_late","cancelled","error"].includes(raw)?raw:"error";}
function receipt(value:unknown):Receipt {
 if(!value||typeof value!=="object")throw Error("Invalid receipt");
 const r=value as Receipt;
 if(!Number.isSafeInteger(r.bytes)||r.bytes<0||typeof r.sha256!=="string"||!/^[a-f0-9]{64}$/.test(r.sha256)||typeof r.directorySynced!=="boolean")throw Error("Invalid receipt");
 return {bytes:r.bytes,sha256:r.sha256,directorySynced:r.directorySynced};
}
// One bounded volatile queue per webview; native shared registry is authoritative.
// No URL/path/credential persistence, automatic start, retry, or network in this controller.
export class DownloadQueue{
 private state:State={rows:[],selecting:false,problem:null,recovery:"pending"};
 private listeners=new Set<()=>void>();private ordinal=0;private polling=false;private membership=0;private timer:ReturnType<typeof setTimeout>|null=null;
 constructor(private transport:Transport,private interval=900){}
 getState=()=>this.state;
 subscribe=(listener:()=>void)=>{const wasEmpty=!this.listeners.size;this.listeners.add(listener);if(wasEmpty)void this.refresh();this.schedule();return()=>{this.listeners.delete(listener);if(!this.listeners.size&&this.timer){clearTimeout(this.timer);this.timer=null}}};
 private publish(value:State){const wasActive=this.state.rows.some(r=>!isTerminal(r.snapshot.phase));if(!wasActive&&value.rows.some(r=>!isTerminal(r.snapshot.phase))&&this.timer){clearTimeout(this.timer);this.timer=null;}this.state=value;for(const listener of this.listeners)listener();this.schedule()}
 private row(id:string){return this.state.rows.find(r=>r.snapshot.id===id)}
 private update(id:string,fn:(r:DownloadRow)=>DownloadRow){this.publish({...this.state,rows:this.state.rows.map(r=>r.snapshot.id===id?fn(r):r)})}
 private apply(id:string,value:unknown){const next=snapshot(value,id);this.update(id,r=>{
  if(next.seq<r.snapshot.seq||(isTerminal(r.snapshot.phase)&&next.phase!==r.snapshot.phase))return r;
  return {...r,snapshot:next,unknown:false,absent:false};
 })}
 private schedule(){if(this.timer||this.polling||!this.listeners.size)return;
  const active=this.state.rows.some(r=>!isTerminal(r.snapshot.phase));
  this.timer=setTimeout(()=>{this.timer=null;void this.refresh()},active?this.interval:Math.max(this.interval,5000));
 }
 private async refreshOne(id:string){try{this.apply(id,await this.transport("snapshot_download_job",{id}))}catch(e){this.update(id,r=>isTerminal(r.snapshot.phase)?r:{...r,unknown:true,problem:code(e)})}}
 async refresh(){if(this.polling)return;this.polling=true;const membership=this.membership;
  try{const incoming=snapshotList(await this.transport("list_download_jobs",{}));if(membership!==this.membership)return;
   const current=new Map(this.state.rows.map(r=>[r.snapshot.id,r]));const rows:DownloadRow[]=[];
   for(const next of incoming){const row=current.get(next.id);current.delete(next.id);
    if(!row){if(this.state.selecting)continue;rows.push({number:++this.ordinal,snapshot:next,pending:null,starting:false,unknown:false,problem:null,receipt:null});continue;}
    if(next.seq<row.snapshot.seq||(isTerminal(row.snapshot.phase)&&next.phase!==row.snapshot.phase)){rows.push({...row,absent:false});continue;}
    rows.push({...row,snapshot:next,unknown:false,absent:false});
   }
   for(const row of current.values()){if(!isTerminal(row.snapshot.phase))rows.push({...row,unknown:true,absent:true});}
   this.publish({...this.state,recovery:"ready",rows:rows.sort((a,b)=>a.number-b.number)});
  }catch(e){if(membership===this.membership)this.publish({...this.state,recovery:"unavailable",rows:this.state.rows.map(r=>isTerminal(r.snapshot.phase)?r:{...r,unknown:true})});}
  finally{this.polling=false;this.schedule()}}
 private async pickNative(command:"pick_download_job"|"pick_webdav_job",args:Record<string,unknown>):Promise<boolean>{
  if(this.state.selecting||this.state.rows.length>=MAX_ROWS)return false;
  this.publish({...this.state,selecting:true,problem:null});
  try{const value=await this.transport(command,args);if(value===null)return false;
   const next=snapshot(value);if(next.phase!=="queued"||this.row(next.id))throw Error("Invalid queued download");
   this.membership++;
   this.publish({...this.state,rows:[...this.state.rows,{number:++this.ordinal,snapshot:next,pending:null,starting:false,unknown:false,problem:null,receipt:null}]});
   // Separate manual Start after exact native confirmation.
   return true;
  }catch(e){this.publish({...this.state,problem:code(e)});return false;}finally{this.publish({...this.state,selecting:false})}
 }
 async pick(url:string){
  if(!url||url.length>2048){this.publish({...this.state,problem:"invalid_input"});return false;}
  return this.pickNative("pick_download_job",{url});
 }
 async pickWebdav(session:string,entry:string){
  if(!/^[a-f0-9]{32}$/.test(session)||!/^[a-f0-9]{32}$/.test(entry))return false;
  return this.pickNative("pick_webdav_job",{session,entry});
 }
 async start(id:string){
  const row=this.row(id);if(!row||row.unknown||row.pending||row.starting||row.snapshot.phase!=="queued")return;
  this.update(id,r=>({...r,starting:true,problem:null}));
  try{const received=receipt(await this.transport("run_download_job",{id}));this.update(id,r=>({...r,receipt:received}))}
  catch(e){this.update(id,r=>({...r,problem:code(e)}))}
  finally{this.update(id,r=>({...r,starting:false}));await this.refreshOne(id)}
 }
 async cancel(id:string){
  const row=this.row(id);if(!row||row.unknown||row.pending||!["queued","running","verifying"].includes(row.snapshot.phase))return;
  this.update(id,r=>({...r,pending:"cancel",problem:null}));
  try{this.apply(id,await this.transport("cancel_download_job",{id}))}catch(e){this.update(id,r=>({...r,problem:code(e)}))}
  finally{this.update(id,r=>({...r,pending:null}));await this.refreshOne(id)}
 }
 dismissAbsent(id:string){const row=this.row(id);if(this.state.recovery!=="ready"||!row?.absent||!row.unknown||row.pending)return;
  this.membership++;this.publish({...this.state,rows:this.state.rows.filter(r=>r.snapshot.id!==id)});
 }
 async forget(id:string){
  const row=this.row(id);if(!row||row.unknown||row.pending||!isTerminal(row.snapshot.phase)||row.starting)return;
  this.update(id,r=>({...r,pending:"forget",problem:null}));
  try{await this.transport("forget_download_job",{id});this.membership++;this.publish({...this.state,rows:this.state.rows.filter(r=>r.snapshot.id!==id)})}
  catch(e){this.update(id,r=>({...r,problem:code(e)}))}
  finally{this.update(id,r=>({...r,pending:null}))}
 }
}
