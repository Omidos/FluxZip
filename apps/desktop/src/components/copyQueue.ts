export type CopyKind = "file" | "folder";
export type CopyPhase = "queued" | "running" | "paused" | "verifying" | "committing" | "done" | "failed" | "cancelled";
export type CopySnapshot = {id:string;seq:number;phase:CopyPhase;bytes:number;total:number|null};
export type CopyRow = {number:number;kind:CopyKind|"recovered";snapshot:CopySnapshot;pending:string|null;error:string|null;unknown:boolean;absent?:boolean};
export type CopyState = {rows:CopyRow[];selecting:boolean;error:string|null;recovery:"pending"|"ready"|"unavailable"};
export type Transport = <T>(command:string,args:Record<string,unknown>)=>Promise<T>;
const terminal=(phase:CopyPhase)=>(["done","failed","cancelled"] as CopyPhase[]).includes(phase);
export const isTerminal=terminal;
const validPhases=new Set<CopyPhase>(["queued","running","paused","verifying","committing","done","failed","cancelled"]);
export function snapshot(value:unknown,expected?:string):CopySnapshot {
  if(typeof value!=="object"||value===null)throw new Error("Invalid copy status");
  const s=value as CopySnapshot;
  if(typeof s.id!=="string"||!/^[a-f0-9]{32}$/.test(s.id)||(expected!==undefined&&s.id!==expected)
    ||!validPhases.has(s.phase)||!Number.isSafeInteger(s.seq)||s.seq<0
    ||!Number.isSafeInteger(s.bytes)||s.bytes<0
    ||(s.total!==null&&(!Number.isSafeInteger(s.total)||s.total<0||s.bytes>s.total)))
    throw new Error("Invalid copy status");
  return {id:s.id,seq:s.seq,phase:s.phase,bytes:s.bytes,total:s.total};
}
// Native registry owns at most 255 visible jobs across queues. No arbitrary
// list data or duplicate capability accepted; only public snapshot fields.
export function snapshotList(value:unknown):CopySnapshot[] {
  if(!Array.isArray(value)||value.length>255)throw new Error("Invalid job list");
  const rows=value.map(item=>snapshot(item));
  if(new Set(rows.map(r=>r.id)).size!==rows.length)throw new Error("Duplicate job ID");
  return rows;
}
const message=(error:unknown)=>error&&typeof error==="object"&&"message" in error?String(error.message):String(error);
const MAX_VISIBLE=12;
// One controller per webview; state stays in memory across opening and closing
// Files. No storage, paths, replacement policy, or invented progress.
export class CopyQueue {
  private state:CopyState={rows:[],selecting:false,error:null,recovery:"pending"};
  private listeners=new Set<()=>void>();
  private ordinal=0;
  private running=new Set<string>();
  private polling=false;
  private membership=0;
  private timer:ReturnType<typeof setTimeout>|null=null;
  constructor(private transport:Transport,private interval=900){}
  getState=()=>this.state;
  subscribe=(listener:()=>void)=>{const wasEmpty=!this.listeners.size;this.listeners.add(listener);if(wasEmpty)void this.refresh();this.schedule();return()=>{this.listeners.delete(listener);if(!this.listeners.size&&this.timer){clearTimeout(this.timer);this.timer=null;}};};
  private publish(state:CopyState){const wasActive=this.state.rows.some(r=>!terminal(r.snapshot.phase));if(!wasActive&&state.rows.some(r=>!terminal(r.snapshot.phase))&&this.timer){clearTimeout(this.timer);this.timer=null;}this.state=state;for(const listener of this.listeners)listener();this.schedule();}
  private update(id:string,fn:(row:CopyRow)=>CopyRow){this.publish({...this.state,rows:this.state.rows.map(r=>r.snapshot.id===id?fn(r):r)});}
  private current(id:string){return this.state.rows.find(r=>r.snapshot.id===id);}
  private apply(id:string,value:unknown){const next=snapshot(value,id);this.update(id,row=>{
    // A delayed poll or old command response may not regress state.
    if(next.seq<row.snapshot.seq||(terminal(row.snapshot.phase)&&next.phase!==row.snapshot.phase))return row;
    return {...row,snapshot:next,unknown:false,absent:false};
  });}
  private schedule(){if(this.timer||this.polling||!this.listeners.size)return;
    // While visible, an idle list also finds a previously-open native picker
    // that finishes after reload. Only one local read-only IPC per cycle.
    const active=this.state.rows.some(r=>!terminal(r.snapshot.phase));
    this.timer=setTimeout(()=>{this.timer=null;void this.refresh();},active?this.interval:Math.max(this.interval,5000));}
  async refresh(){
    if(this.polling)return;
    this.polling=true;const membership=this.membership;
    try{
      const incoming=snapshotList(await this.transport<unknown>("list_copy_jobs",{}));
      // A local successful pick/forget raced this list; don't resurrect
      // forgotten jobs or overwrite a new row. Next cycle tries again.
      if(membership!==this.membership)return;
      const current=new Map(this.state.rows.map(r=>[r.snapshot.id,r]));
      const rows:CopyRow[]=[];
      for(const next of incoming){
        const row=current.get(next.id);current.delete(next.id);
        if(!row){if(this.state.selecting)continue;rows.push({number:++this.ordinal,kind:"recovered",snapshot:next,pending:null,error:null,unknown:false});continue;}
        if(next.seq<row.snapshot.seq||(terminal(row.snapshot.phase)&&next.phase!==row.snapshot.phase)){rows.push({...row,absent:false});continue;}
        rows.push({...row,snapshot:next,unknown:false,absent:false});
      }
      // An absent locally known row is not evidence of cancellation.
      for(const row of current.values()){
        // A terminal row already forgotten by another view is safe to remove.
        // A formerly active missing row is not evidence of cancellation.
        if(!terminal(row.snapshot.phase))rows.push({...row,unknown:true,absent:true});
      }
      this.publish({...this.state,recovery:"ready",rows:rows.sort((a,b)=>a.number-b.number)});
    }catch(e){if(membership===this.membership)this.publish({...this.state,recovery:"unavailable",rows:this.state.rows.map(r=>terminal(r.snapshot.phase)?r:{...r,unknown:true})});}
    finally{this.polling=false;this.schedule();}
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
      this.membership++;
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
        this.membership++;
        this.publish({...this.state,rows:this.state.rows.filter(r=>r.snapshot.id!==id)});
      }else{
        const command=action==="cancel"?"cancel_copy_job":"pause_copy_job";
        const args=action==="cancel"?{id}:{id,paused:action==="pause"};
        this.apply(id,await this.transport<unknown>(command,args));
      }
    }catch(e){this.update(id,r=>({...r,error:message(e)}));}
    finally{this.update(id,r=>({...r,pending:null}));}
  }
  dismissAbsent(id:string){const row=this.current(id);if(this.state.recovery!=="ready"||!row?.absent||!row.unknown||row.pending)return;
    this.membership++;this.publish({...this.state,rows:this.state.rows.filter(r=>r.snapshot.id!==id)});
  }
  isStarting(id:string){return this.running.has(id);}
}
