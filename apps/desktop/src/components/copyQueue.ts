export type CopyKind = "file" | "folder";
export type CopyPhase = "queued" | "running" | "paused" | "verifying" | "committing" | "done" | "failed" | "cancelled";
export type CopySnapshot = {id:string;seq:number;phase:CopyPhase;bytes:number;total:number|null};
export type CopyRow = {number:number;kind:CopyKind;snapshot:CopySnapshot;pending:string|null;error:string|null;unknown:boolean};
export type CopyState = {rows:CopyRow[];selecting:boolean;error:string|null};
export type Transport = <T>(command:string,args:Record<string,unknown>)=>Promise<T>;
const terminal=(phase:CopyPhase)=>(["done","failed","cancelled"] as CopyPhase[]).includes(phase);
export const isTerminal=terminal;
const validPhases=new Set<CopyPhase>(["queued","running","paused","verifying","committing","done","failed","cancelled"]);
function snapshot(value:unknown,expected?:string):CopySnapshot {
  if(typeof value!=="object"||value===null)throw new Error("Invalid copy status");
  const s=value as CopySnapshot;
  if(typeof s.id!=="string"||!/^[a-f0-9]{32}$/.test(s.id)||(expected!==undefined&&s.id!==expected)
    ||!validPhases.has(s.phase)||!Number.isSafeInteger(s.seq)||s.seq<0
    ||!Number.isSafeInteger(s.bytes)||s.bytes<0
    ||(s.total!==null&&(!Number.isSafeInteger(s.total)||s.total<0||s.bytes>s.total)))
    throw new Error("Invalid copy status");
  return {id:s.id,seq:s.seq,phase:s.phase,bytes:s.bytes,total:s.total};
}
const message=(error:unknown)=>error&&typeof error==="object"&&"message" in error?String(error.message):String(error);
const MAX_VISIBLE=12;
// One controller per webview; state stays in memory across opening and closing
// Files. No storage, paths, replacement policy, or invented progress.
export class CopyQueue {
  private state:CopyState={rows:[],selecting:false,error:null};
  private listeners=new Set<()=>void>();
  private ordinal=0;
  private running=new Set<string>();
  private polling=false;
  private timer:ReturnType<typeof setTimeout>|null=null;
  constructor(private transport:Transport,private interval=900){}
  getState=()=>this.state;
  subscribe=(listener:()=>void)=>{this.listeners.add(listener);this.schedule();return()=>{this.listeners.delete(listener);if(!this.listeners.size&&this.timer){clearTimeout(this.timer);this.timer=null;}};};
  private publish(state:CopyState){this.state=state;for(const listener of this.listeners)listener();this.schedule();}
  private update(id:string,fn:(row:CopyRow)=>CopyRow){this.publish({...this.state,rows:this.state.rows.map(r=>r.snapshot.id===id?fn(r):r)});}
  private current(id:string){return this.state.rows.find(r=>r.snapshot.id===id);}
  private apply(id:string,value:unknown){const next=snapshot(value,id);this.update(id,row=>{
    // A delayed poll or old command response may not regress state.
    if(next.seq<row.snapshot.seq||(terminal(row.snapshot.phase)&&next.phase!==row.snapshot.phase))return row;
    return {...row,snapshot:next,unknown:false};
  });}
  private schedule(){if(this.timer||this.polling||!this.listeners.size||!this.state.rows.some(r=>!terminal(r.snapshot.phase)))return;
    this.timer=setTimeout(()=>{this.timer=null;void this.refresh();},this.interval);}
  async refresh(){
    if(this.polling)return;
    this.polling=true;
    try{
      const ids=this.state.rows.filter(r=>!terminal(r.snapshot.phase)).map(r=>r.snapshot.id);
      // Bound concurrent status IPCs to four; never overlap polling cycles.
      for(let i=0;i<ids.length;i+=4)await Promise.all(ids.slice(i,i+4).map(id=>this.refreshOne(id)));
    }finally{this.polling=false;this.schedule();}
  }
  private async refreshOne(id:string){
    try{this.apply(id,await this.transport<unknown>("snapshot_copy_job",{id}));}
    catch(e){this.update(id,r=>terminal(r.snapshot.phase)?r:{...r,unknown:true,error:message(e)});}
  }
  async pick(kind:CopyKind){
    if(this.state.selecting||this.state.rows.length>=MAX_VISIBLE)return;
    this.publish({...this.state,selecting:true,error:null});
    try{
      const value=await this.transport<unknown>("pick_copy_job",{kind});
      if(value===null)return;
      const next=snapshot(value);
      if(next.phase!=="queued"||this.current(next.id))throw new Error("Invalid new copy job");
      this.publish({...this.state,rows:[...this.state.rows,{number:++this.ordinal,kind,snapshot:next,pending:null,error:null,unknown:false}]});
      // User has already confirmed this specific non-overwriting copy in the native dialog.
      // If resources conflict, native returns busy; keep it queued for explicit retry.
      void this.start(next.id);
    }catch(e){this.publish({...this.state,error:message(e)});}
    finally{this.publish({...this.state,selecting:false});}
  }
  async start(id:string){
    const row=this.current(id);if(!row||row.unknown||row.pending||row.snapshot.phase!=="queued"||this.running.has(id))return;
    this.running.add(id);this.update(id,r=>({...r,error:null}));
    try{
      // Promise may remain unresolved during execution. Status always comes
      // from snapshots, not the mere existence of a promise.
      await this.transport<unknown>("run_copy_job",{id});
    }catch(e){this.update(id,r=>({...r,error:message(e)}));}
    finally{this.running.delete(id);await this.refreshOne(id);}
  }
  async action(id:string,action:"pause"|"resume"|"cancel"|"forget"){
    const row=this.current(id);
    if(!row||row.unknown||row.pending)return;
    const phase=row.snapshot.phase;
    if(action==="forget"&&!terminal(phase))return;
    if(action==="pause"&&phase!=="running"||action==="resume"&&phase!=="paused")return;
    if(action==="cancel"&&!(["queued","running","paused","verifying"] as CopyPhase[]).includes(phase))return;
    this.update(id,r=>({...r,pending:action,error:null}));
    try{
      if(action==="forget"){
        await this.transport<void>("forget_copy_job",{id});
        this.publish({...this.state,rows:this.state.rows.filter(r=>r.snapshot.id!==id)});
      }else{
        const command=action==="cancel"?"cancel_copy_job":"pause_copy_job";
        const args=action==="cancel"?{id}:{id,paused:action==="pause"};
        this.apply(id,await this.transport<unknown>(command,args));
      }
    }catch(e){this.update(id,r=>({...r,error:message(e)}));}
    finally{this.update(id,r=>({...r,pending:null}));}
  }
  isStarting(id:string){return this.running.has(id);}
}
